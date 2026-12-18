//! What the person says while the chat's model answers. It is held with the chat ([`Pending`]):
//! what steers goes in before the answer's next step, with what its tools gave back, so the
//! model changes course without being stopped; what's queued is said once it has answered, one
//! at a time. What steers and hasn't gone in when the answer ends is said first. Neither goes
//! after a stop or an error: it stays, for the person to send or take back.

use super::*;
use crate::session::ai::assistant::{ContextItem, Pending};

/// The most held at once in a chat.
const PENDING_MOST: usize = 20;
/// What joins what steers, said more than once in a step.
const BETWEEN: &str = "\n\n";

impl Session {
    /// Whether chat `id`'s model is answering: asked, or its tools' results not all back (a
    /// change waiting on the person isn't: what they say then goes on from it).
    pub fn assistant_busy(&self, id: &str) -> bool {
        if self.ai.assistant.asking(id).is_some() || self.ai.assistant.summarising(id).is_some() {
            return true;
        }
        self.ai.assistant.chats.get(id).is_some_and(|c| !c.open_calls().is_empty() && !c.waits_on_person() && c.error.is_none())
    }

    /// What `context` says, for the model, put in `chat`: the accounts its items are of are in
    /// the chat once they're sent, so its model must be allowed them too.
    pub(super) fn context_in(&mut self, chat: &mut Chat, context: &[ContextItem]) -> Result<String, CmdError> {
        let mut with: Chat = Chat {
            plugin_scope: chat.plugin_scope.clone(),
            skill: chat.skill.clone(),
            accounts: chat.accounts.clone(),
            profile: chat.profile.clone(),
            // A helper's model, and what it may read.
            helper: chat.helper.clone(),
            ..Chat::default()
        };
        for item in context {
            if let Some(a) = item.account() {
                with.holds(&a);
            }
        }
        let p = self.assistant_profile(&with)?;
        let fence = chat.fence_nonce();
        let (text, accounts) = self.context_text(context, &p, &fence)?;
        for a in accounts {
            chat.holds(&a);
        }
        // What memory keeps of the people it's about, but in a loop's run arriving mail woke,
        // which is told nothing beyond its conversation (owner decision 5).
        let text = if chat.loop_id.is_some() && chat.started_by_mail { text } else { self.people_noted(chat, context, &p, text) };
        // What a chat arriving mail started points at first is that mail: who sent it is kept.
        if chat.started_by_mail && chat.arrived.is_none() && !context.is_empty() {
            chat.arrived = Some(self.arrival_of(context));
        }
        Ok(text)
    }

    /// `text` said in chat `id` while it answers, held: queued for after, or to steer it. What
    /// it points at is checked now, so it can't fail once it goes.
    pub(super) fn assistant_hold(&mut self, id: &str, text: &str, context: &[ContextItem], queued: bool) -> Result<(), CmdError> {
        let mut chat = self.take_chat(id)?;
        let held = if chat.pending.len() >= PENDING_MOST {
            Err(CmdError::Disabled(format!("at most {PENDING_MOST} things wait to be said: wait for it to answer")))
        } else {
            let mut tried = chat.clone();
            self.context_in(&mut tried, context).map(|_| ())
        };
        if held.is_ok() {
            chat.pending.push(Pending { text: text.to_string(), context: context.to_vec(), queued });
        }
        self.put_chat(chat);
        held
    }

    /// What steers `chat`, taken to go in now: what was said, joined, what it points at, and
    /// that said for the model. None when nothing steers, or what it points at may no longer go
    /// to the chat's model (it stays held, and the person sees it).
    pub(super) fn steer_take(&mut self, chat: &mut Chat) -> (String, Vec<ContextItem>, String) {
        let (steer, queued): (Vec<Pending>, Vec<Pending>) = chat.pending.iter().cloned().partition(|p| !p.queued);
        if steer.is_empty() {
            return Default::default();
        }
        let context: Vec<ContextItem> = steer.iter().flat_map(|p| p.context.iter().cloned()).collect();
        let Ok(context_text) = self.context_in(chat, &context) else { return Default::default() };
        let text = steer.iter().map(|p| p.text.as_str()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(BETWEEN);
        chat.pending = queued;
        (text, context, context_text)
    }

    /// Chat `id` has answered (without calling a tool, so never after a stop or an error): what
    /// was said meanwhile is said, what steers first (all of it at once), else the first queued. What can't be said is held
    /// again, first, with why.
    pub(super) fn pending_next(&mut self, id: &str) {
        let Some(chat) = self.ai.assistant.chats.get_mut(id) else { return };
        if chat.pending.is_empty() || chat.error.is_some() {
            return;
        }
        let steer: Vec<Pending> = chat.pending.iter().filter(|p| !p.queued).cloned().collect();
        let next = if steer.is_empty() {
            vec![chat.pending.remove(0)]
        } else {
            chat.pending.retain(|p| p.queued);
            steer
        };
        let text = next.iter().map(|p| p.text.as_str()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(BETWEEN);
        let context: Vec<ContextItem> = next.iter().flat_map(|p| p.context.iter().cloned()).collect();
        if let Err(e) = self.assistant_send(Some(id), &text, &context, None, None, Default::default()) {
            let a = &mut self.ai.assistant;
            if let Some(c) = a.chats.get_mut(id) {
                c.pending.insert(0, Pending { text, context, queued: true });
                c.error = Some(said(&e));
            }
        }
        self.assistant_changed(id);
    }

    /// What chat `id` holds at `index` taken back, to change or not say: what it was.
    pub(crate) fn assistant_unqueue(&mut self, id: &str, index: usize) -> Result<Pending, CmdError> {
        let chat = self.assistant_chat(id)?;
        if index >= chat.pending.len() {
            return Err(CmdError::Params("nothing waits to be said there".into()));
        }
        let taken = chat.pending.remove(index);
        self.assistant_changed(id);
        Ok(taken)
    }

    /// What chat `id` holds at `index` said now: to steer it while it answers, else at once.
    /// Whether it went at once.
    pub(crate) fn assistant_send_now(&mut self, id: &str, index: usize) -> Result<bool, CmdError> {
        if self.assistant_busy(id) {
            let chat = self.assistant_chat(id)?;
            let p = chat.pending.get_mut(index).ok_or_else(|| CmdError::Params("nothing waits to be said there".into()))?;
            p.queued = false;
            self.assistant_changed(id);
            return Ok(false);
        }
        let p = self.assistant_unqueue(id, index)?;
        let sent = self.assistant_send(Some(id), &p.text, &p.context, None, None, Default::default());
        if sent.is_err() {
            // Not lost: held again where it was.
            if let Ok(chat) = self.assistant_chat(id) {
                let at = index.min(chat.pending.len());
                chat.pending.insert(at, p);
            }
        }
        sent.map(|_| true)
    }
}
