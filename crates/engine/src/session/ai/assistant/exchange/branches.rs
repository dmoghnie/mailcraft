//! A chat's versions. Editing something the person said, or asking again for an answer
//! (Regenerate), doesn't lose what was there: the chat from that turn on is kept as a version
//! ([`Fork`]), and the new one goes on in its place. ‹ 1/2 › switches between them; only the
//! version shown is sent to the model. A version holds its turns, the tools they ran, and its
//! own versions further on.

use super::*;
use crate::session::ai::assistant::{Fork, Tail};

/// The most versions from one turn.
const VERSIONS_MOST: usize = 20;

/// `chat` from turn `at` on taken out: its turns, the runs of the tools they called, and the
/// versions further on.
fn take_tail(chat: &mut Chat, at: usize) -> Tail {
    let turns = chat.turns.split_off(at.min(chat.turns.len()));
    let calls: HashSet<&str> = turns.iter().flat_map(|t| &t.turn.calls).map(|c| c.id.as_str()).collect();
    let theirs = |r: &ToolRun| calls.contains(r.call.as_str()) || r.part_of.as_deref().is_some_and(|p| calls.contains(p));
    let (runs, kept): (Vec<ToolRun>, Vec<ToolRun>) = std::mem::take(&mut chat.runs).into_iter().partition(|r| theirs(r));
    chat.runs = kept;
    let (forks, kept): (Vec<Fork>, Vec<Fork>) = std::mem::take(&mut chat.forks).into_iter().partition(|f| f.at > at);
    chat.forks = kept;
    // A plan one of its turns wrote is its own: another version shows its own, or none.
    let plan = if chat.plan.as_ref().is_some_and(|p| p.at >= at) { chat.plan.take() } else { None };
    Tail { turns, runs, forks, plan }
}

/// `tail` put back after `chat`'s turns: its plan, written after any before it, is the chat's.
fn put_tail(chat: &mut Chat, tail: Tail) {
    chat.turns.extend(tail.turns);
    chat.runs.extend(tail.runs);
    chat.forks.extend(tail.forks);
    if tail.plan.is_some() {
        chat.plan = tail.plan;
    }
}

/// A new version of `chat` from turn `at`, empty for now: what was there kept as a version.
fn branch_off(chat: &mut Chat, at: usize) -> Result<(), CmdError> {
    if chat.forks.iter().any(|f| f.at == at && f.versions.len() >= VERSIONS_MOST) {
        return Err(CmdError::Disabled(format!("there are {VERSIONS_MOST} versions of this already: go on from one of them")));
    }
    let tail = take_tail(chat, at);
    // A version of its own is compacted afresh when it needs it.
    chat.compacted.clear();
    match chat.forks.iter_mut().find(|f| f.at == at) {
        Some(f) => {
            if let Some(v) = f.versions.get_mut(f.shown) {
                *v = tail;
            }
            f.versions.push(Tail::default());
            f.shown = f.versions.len().saturating_sub(1);
        }
        None => chat.forks.push(Fork { at, versions: vec![tail, Tail::default()], shown: 1 }),
    }
    Ok(())
}

/// The version of `chat` from turn `at` made last taken back, the one shown before it shown
/// again: what couldn't be asked leaves the chat as it was.
fn branch_back(chat: &mut Chat, at: usize, before: usize) {
    let _ = take_tail(chat, at);
    let Some(i) = chat.forks.iter().position(|f| f.at == at) else { return };
    let Some(f) = chat.forks.get_mut(i) else { return };
    f.versions.pop();
    let back = f.versions.get_mut(before).map(std::mem::take).unwrap_or_default();
    f.shown = before;
    // One version left is no fork.
    if f.versions.len() < 2 {
        chat.forks.remove(i);
    }
    put_tail(chat, back);
}

/// An answer of `chat` stopped as it came (its last turn), set aside so the chat can be asked
/// again: where it was and the version shown there before, to put it back by
/// ([`put_stopped_back`]); none where the chat doesn't end with one.
pub(super) struct KeptStopped {
    at: usize,
    before: usize,
    /// Kept as a version to go back to; else (the chat has as many versions there as it may)
    /// held here alone, and gone once the new answer has come.
    held: Option<Tail>,
}

/// `chat`'s last turn, an answer stopped as it came, taken out of what its model is asked and
/// kept as a version of the chat from there (‹ 1/2 ›), the one that takes its place shown.
pub(super) fn keep_stopped(chat: &mut Chat) -> Option<KeptStopped> {
    let at = chat.turns.len().checked_sub(1).filter(|i| chat.turns.get(*i).is_some_and(|t| t.stopped))?;
    let before = chat.forks.iter().find(|f| f.at == at).map_or(0, |f| f.shown);
    match branch_off(chat, at) {
        Ok(()) => Some(KeptStopped { at, before, held: None }),
        // No room for another version there: it gives way, as it always did.
        Err(_) => Some(KeptStopped { at, before, held: Some(take_tail(chat, at)) }),
    }
}

/// What [`keep_stopped`] set aside put back as `chat`'s last turn: its model couldn't be asked.
pub(super) fn put_stopped_back(chat: &mut Chat, kept: KeptStopped) {
    match kept.held {
        Some(tail) => put_tail(chat, tail),
        None => branch_back(chat, kept.at, kept.before),
    }
}

impl Session {
    /// What the person said at turn `turn` of chat `id`, said again as `text`: the chat from there
    /// on is kept as a version, and the model answers the new one.
    pub(crate) fn assistant_edit(&mut self, id: &str, turn: usize, text: &str) -> Result<(), CmdError> {
        self.unbusy(id)?;
        let chat = self.assistant_chat(id)?;
        let said = chat.turns.get(turn).filter(|t| t.turn.role == AiRole::User && !t.turn.text.trim().is_empty());
        let Some(said) = said else { return Err(CmdError::Params("no message of yours is there".into())) };
        let context = said.context.clone();
        let before = chat.forks.iter().find(|f| f.at == turn).map_or(0, |f| f.shown);
        branch_off(chat, turn)?;
        self.assistant_changed(id);
        let sent = self.assistant_send(Some(id), text, &context, None, None, Default::default());
        if sent.is_err()
            && let Ok(chat) = self.assistant_chat(id)
        {
            branch_back(chat, turn, before);
            self.assistant_changed(id);
        }
        sent.map(|_| ())
    }

    /// The model's last answer in chat `id` asked for again: the answer kept as a version.
    pub(crate) fn assistant_regenerate(&mut self, id: &str) -> Result<(), CmdError> {
        self.unbusy(id)?;
        let chat = self.assistant_chat(id)?;
        let said = chat.turns.iter().rposition(|t| t.turn.role == AiRole::User && (!t.turn.text.trim().is_empty() || !t.context.is_empty()));
        let at = said.map_or(0, |i| i.saturating_add(1));
        if said.is_none() || at >= chat.turns.len() {
            return Err(CmdError::Disabled("there's no answer to ask for again".into()));
        }
        let before = chat.forks.iter().find(|f| f.at == at).map_or(0, |f| f.shown);
        branch_off(chat, at)?;
        chat.error = None;
        self.ai.assistant.steps_anew(id);
        let now = self.clock.now;
        if let Some(c) = self.ai.assistant.chats.get(id) {
            self.ai.assistant.traces.begin(c, now);
        }
        self.agent_rev_noted(id);
        self.assistant_changed(id);
        let asked = self.assistant_ask(id);
        if asked.is_err()
            && let Ok(chat) = self.assistant_chat(id)
        {
            branch_back(chat, at, before);
            self.assistant_changed(id);
        }
        asked
    }

    /// Chat `id` shown from turn `at` on as its version `version` (from 0, in the order made).
    pub(crate) fn assistant_branch(&mut self, id: &str, at: usize, version: usize) -> Result<(), CmdError> {
        self.unbusy(id)?;
        let chat = self.assistant_chat(id)?;
        let Some(f) = chat.forks.iter().find(|f| f.at == at) else {
            return Err(CmdError::Params("there's only one version there".into()));
        };
        if version >= f.versions.len() {
            return Err(CmdError::Params(format!("there are {} versions there", f.versions.len())));
        }
        if version == f.shown {
            return Ok(());
        }
        let tail = take_tail(chat, at);
        let Some(f) = chat.forks.iter_mut().find(|f| f.at == at) else { return Ok(()) };
        if let Some(v) = f.versions.get_mut(f.shown) {
            *v = tail;
        }
        let shown = f.versions.get_mut(version).map(std::mem::take).unwrap_or_default();
        f.shown = version;
        put_tail(chat, shown);
        chat.error = None;
        chat.counted = None;
        chat.compacted.clear();
        self.ai.assistant.steps_anew(id);
        self.assistant_changed(id);
        Ok(())
    }

    /// Why chat `id` can't be changed now: it answers.
    fn unbusy(&mut self, id: &str) -> Result<(), CmdError> {
        self.assistant_chat(id)?;
        if self.assistant_busy(id) {
            return Err(CmdError::Disabled("MailCraft's AI is still answering in this chat: wait for it, or stop it".into()));
        }
        Ok(())
    }
}
