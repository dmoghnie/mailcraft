//! A model per kind of work in a chat (issue #230): scripts and the browser go to the model
//! the person chose for them (AI settings › Tasks). A cheap model does well on mail and
//! stumbles on scripts and pages, where a stronger one succeeds. From the first step of a reply
//! that writes, checks or runs a script, or drives Chrome, that model takes the reply's next
//! steps: the step's own calls are made for it, and their first card says so, naming it and
//! its provider.
//!
//! It lasts until the reply ends. The model answers without calling a tool, and what the
//! person says next is asked of the chat's own model; and whatever begins a reply (the person
//! saying something, Try again, Regenerate, another version) begins it on the chat's own.
//!
//! The model is held to what any model is. It's asked only while it's within its budget and
//! the mail the chat reads may go to it, else the first of its fallbacks that is; none of them,
//! and the chat's own model goes on. The chat reads the same accounts whichever model has it:
//! the model takes over only where every account the chat's own model may read may go to it
//! too (a chat on a local model, its accounts kept local, never loses its mail to a cloud
//! model that may not read it), and it reads no account the chat's own may not (so the chat
//! can always go back to its own). A script hands over only to a model the person let run
//! scripts. A helper keeps the model it began with. None chosen for the task, nothing changes.

use std::collections::BTreeSet;

use mailcraft_model::AiToolCall;

use super::*;
use crate::session::ai::ai_server;

/// The kind of work a call is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Script,
    Browser,
}

impl Session {
    /// The kind of work a call to `tool` is: a script written, checked, kept or run (a kept
    /// one by its own name, which is how `browser()` is reached too), or Chrome driven. None:
    /// neither.
    fn work_of(&self, tool: &str) -> Option<Work> {
        if super::tools::is_chrome_tool(tool) {
            Some(Work::Browser)
        } else if matches!(tool, script::RUN_SCRIPT | script::KEEP_SCRIPT | script::CHECK_SCRIPT) || self.kept_on(tool).is_some() {
            Some(Work::Script)
        } else {
            None
        }
    }

    /// The model for scripts and the browser as `chat` may ask it now, in place of `own`, the
    /// chat's own: the one chosen, or the first along its fallbacks, that is within its budget
    /// and that every account `own` may read, and every one whose mail is in the chat, may go
    /// to. None: none is chosen, it's the chat's own, none of them may be asked, or the chat is
    /// a helper's.
    fn scripting_model(&self, chat: &Chat, own: &AiProfile) -> Option<AiProfile> {
        if chat.helper.is_some() {
            return None;
        }
        let ai = &self.prefs.ai;
        let chosen = ai.uses.get(&AiTask::Scripting).and_then(|id| ai.profile(id))?;
        let readable: BTreeSet<String> = self.accounts.iter().map(|a| a.config.id.clone()).filter(|id| ai.allows(own, Some(id))).collect();
        // Every account the chat reads now it reads still: none is lost to the model.
        let needed: Vec<String> = readable.iter().chain(&chat.accounts).cloned().collect();
        let next = ai.allowed_for_all(chosen, &needed, &self.ai_spent()).filter(|p| p.id != own.id)?;
        // And none beyond: what it reads stays in the chat, which its own model is asked about
        // again once the reply ends.
        Some(AiProfile { only_accounts: Some(readable), ..next.clone() })
    }

    /// The model `chat` asks in place of `own`, its own, where its reply went on to scripts or
    /// the browser. None: its own.
    pub(super) fn switched_profile(&self, chat: &Chat, own: &AiProfile) -> Option<AiProfile> {
        self.ai.assistant.scripting.contains(&chat.id).then(|| self.scripting_model(chat, own)).flatten()
    }

    /// `calls` are about to be made in `chat`: where one is scripting or browser work and the
    /// model for it may take over, the reply's steps are its from here on. The call whose card
    /// says so, and the model. None: the chat's model goes on, or the reply was handed over
    /// already.
    pub(super) fn scripting_begins(&mut self, chat: &Chat, calls: &[AiToolCall]) -> Option<(String, NextModel)> {
        if self.ai.assistant.scripting.contains(&chat.id) {
            return None;
        }
        let works: Vec<(&AiToolCall, Work)> = calls.iter().filter_map(|c| self.work_of(&c.name).map(|w| (c, w))).collect();
        let (first, _) = works.first()?;
        let own = self.own_profile(chat).ok()?;
        let next = self.scripting_model(chat, &own)?;
        // A script is run only by a model the person let run scripts.
        if works.iter().any(|(_, w)| *w == Work::Script) && !next.scripts {
            return None;
        }
        self.ai.assistant.scripting.insert(chat.id.clone());
        Some((first.id.clone(), NextModel { name: next.name.clone(), provider: ai_server(&next.endpoint.url) }))
    }

    /// The model `chat` would ask first, were it within its budget and allowed the chat's mail:
    /// a helper's own, the one the chat names, its agent's, or the one chat work goes to.
    fn first_choice(&self, chat: &Chat) -> Option<&AiProfile> {
        let ai = &self.prefs.ai;
        if let Some(h) = &chat.helper {
            return ai.profile(&h.profile);
        }
        if let Some(id) = &chat.profile {
            return ai.profile(id);
        }
        let agents = self.agent_told(chat).profile;
        let first = agents.as_deref().and_then(|id| ai.profile(id));
        first.or_else(|| ai.uses.get(&AiTask::Chat).and_then(|id| ai.profile(id))).or_else(|| ai.profiles.first())
    }

    /// Chat `id` asks `asked` in place of the model it would ask first: that model, by its
    /// name, and why it was passed over (it has used its budget, or the chat holds mail that
    /// may not go to it). None: `asked` is the first, or the model for scripts and the browser
    /// took the reply over (no fallback: the person chose it for that work).
    pub(super) fn passed_over(&self, id: &str, asked: &AiProfile) -> Option<(String, FallbackCause)> {
        let chat = self.ai.assistant.chats.get(id)?;
        if self.ai.assistant.scripting.contains(id) {
            return None;
        }
        let first = self.first_choice(chat).filter(|p| p.id != asked.id)?;
        let cause = if self.ai_budget_used(first).is_some() { FallbackCause::OverBudget } else { FallbackCause::MailNotAllowed };
        Some((first.name.clone(), cause))
    }

    /// Chat `id`'s reply ended: what's said next is asked of its own model.
    pub(super) fn scripting_ends(&mut self, id: &str) {
        self.ai.assistant.scripting.remove(id);
    }
}
