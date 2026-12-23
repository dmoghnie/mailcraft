//! Which decisions waiting for the person may be taken together (fork issue 184): worked out
//! here, once, for every surface that offers several at a time (a chat's Approve all and Decline
//! all, the review inbox's ticks, a notification's Approve). A surface may be stricter than
//! this, never looser.
//!
//! What is approved on its own, on its card: a loop's message and a proposed loop (new standing
//! authority: what may go after it without asking), an agent proposed to be made (new standing
//! authority too: it stays, and works on what comes after), anything that deletes or moves to Junk
//! Email, a site's first use in Chrome (the chat uses it unasked from then on), a form submitted
//! there, files saved into a folder set to ask, another copy of a document filed before, and
//! whatever Undo can't put back from a run arriving mail started (a message written among them).
//! Each says why ([`DecidedAlone`]). Declining is the same set but for the loops' two and a
//! proposed agent: a loop's message, a proposed loop and an agent to be made are declined with
//! the others (owner decision 1: declining sends nothing, grants nothing and makes nothing), and
//! the count of what Decline all takes includes them
//! ([`ReviewItem::together`]).
//!
//! A set decided together is named call by call ([`Session::decide_together`]): what no longer
//! waits, or may no longer go with others, is skipped and said, and a proposal that came after
//! the set was shown isn't in it.

use serde::Serialize;
use serde_json::{Value, json};

use super::*;

/// Why a proposal is decided on its own, never with others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DecidedAlone {
    /// A loop's message, sent once approved.
    LoopSend,
    /// A loop proposed: approved, its follow-ups go without asking.
    LoopStart,
    /// An agent proposed (`propose_agent`): approved, it's made, and stays.
    NewAgent,
    /// It deletes, or moves to Junk Email.
    Deletes,
    /// A site's first use in Chrome: approved, the chat uses the site unasked.
    Site,
    /// A form submitted in Chrome.
    Form,
    /// Files saved into a folder set to ask each time.
    Folder,
    /// Another copy of a document filed before.
    FiledAgain,
    /// From a run arriving mail started, and Undo can't put it back.
    MailStarted,
}

impl DecidedAlone {
    /// As `review.list` and `review.decide` say it.
    pub fn code(self) -> &'static str {
        match self {
            DecidedAlone::LoopSend => "loopSend",
            DecidedAlone::LoopStart => "loopStart",
            DecidedAlone::NewAgent => "newAgent",
            DecidedAlone::Deletes => "deletes",
            DecidedAlone::Site => "site",
            DecidedAlone::Form => "form",
            DecidedAlone::Folder => "folder",
            DecidedAlone::FiledAgain => "filedAgain",
            DecidedAlone::MailStarted => "mailStarted",
        }
    }

    /// Whether it's declined with others, though approved only on its own: a loop's message, a
    /// proposed loop (owner decision 1) and an agent proposed to be made.
    pub fn declined_with_others(self) -> bool {
        matches!(self, DecidedAlone::LoopSend | DecidedAlone::LoopStart | DecidedAlone::NewAgent)
    }

    /// Why, in English, for an agent and the log (the window says it in its language).
    pub fn said(self) -> &'static str {
        match self {
            DecidedAlone::LoopSend => "it sends a message: approved on its own card",
            DecidedAlone::LoopStart => "it starts an open loop that may send more without asking: approved on its own card",
            DecidedAlone::NewAgent => "it makes an agent, which stays and works on what comes after: approved on its own card",
            DecidedAlone::Deletes => "it deletes or moves to Junk Email: decided on its own",
            DecidedAlone::Site => "it approves a site in Chrome for the chat: decided on its own",
            DecidedAlone::Form => "it submits a form in Chrome: decided on its own",
            DecidedAlone::Folder => "it saves into a folder set to ask each time: decided on its own",
            DecidedAlone::FiledAgain => "it files another copy of a document filed before: decided on its own",
            DecidedAlone::MailStarted => "arriving mail started its run and Undo can't put it back: decided on its own",
        }
    }
}

/// Why a decision named in a set wasn't taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionSkipped {
    /// Nothing waits for it any more: decided, withdrawn or stopped since the set was shown.
    NotWaiting,
    /// It may no longer go with others.
    Alone(DecidedAlone),
}

impl DecisionSkipped {
    pub fn code(self) -> &'static str {
        match self {
            DecisionSkipped::NotWaiting => "notWaiting",
            DecisionSkipped::Alone(why) => why.code(),
        }
    }

    pub fn said(self) -> &'static str {
        match self {
            DecisionSkipped::NotWaiting => "it no longer waits: decided or changed since",
            DecisionSkipped::Alone(why) => why.said(),
        }
    }
}

/// What came of a set decided together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DecidedTogether {
    /// Decided, by chat and call: approved and made (or under way), or declined.
    pub applied: Vec<(String, String)>,
    /// Left as they were, with why.
    pub skipped: Vec<(String, String, DecisionSkipped)>,
    /// Approved, and couldn't be made, or couldn't be decided: with why, in English.
    pub failed: Vec<(String, String, String)>,
    /// How many proposals still wait in the chats the set named.
    pub pending: usize,
}

impl DecidedTogether {
    /// As `review.decide` answers: `decided`, how many were taken (made or not).
    pub(super) fn json(&self) -> Value {
        let skipped: Vec<Value> =
            self.skipped.iter().map(|(chat, call, why)| json!({"chat": chat, "call": call, "code": why.code(), "why": why.said()})).collect();
        let failed: Vec<Value> = self.failed.iter().map(|(chat, call, why)| json!({"chat": chat, "call": call, "why": why})).collect();
        let applied: Vec<Value> = self.applied.iter().map(|(chat, call)| json!({"chat": chat, "call": call})).collect();
        json!({"decided": self.applied.len(), "applied": applied, "skipped": skipped, "failed": failed, "pending": self.pending})
    }
}

impl ReviewItem {
    /// Whether it may be approved (`approve`) or declined with others: the one answer every
    /// surface that takes several at once goes by.
    pub fn together(&self, approve: bool) -> bool {
        match self.alone {
            None => true,
            Some(why) => !approve && why.declined_with_others(),
        }
    }
}

impl Session {
    /// The decisions waiting for the person, chat `scope`'s or (none) every chat's, automation's
    /// and open loop's, newest first: each with whether it may be taken with others
    /// ([`ReviewItem::together`]; [`ReviewItem::alone`] says why not). The one place that's
    /// worked out: a chat's Approve all and Decline all, the review inbox's ticks and a
    /// notification's Approve read it.
    pub fn decisions_waiting(&mut self, scope: Option<&str>) -> Vec<ReviewItem> {
        self.review_items(scope)
    }

    /// Why proposal `call` of `chat` is decided on its own; none when it may go with others.
    /// `change`: what it would make, where that's one of the mailbox's; `deletes` and
    /// `reversible`, as the list says them.
    pub(super) fn taken_alone(
        &self,
        chat: &Chat,
        call: &AiToolCall,
        change: Option<&changes::Change>,
        deletes: bool,
        reversible: bool,
    ) -> Option<DecidedAlone> {
        let tool = call.name.as_str();
        if tool == mailcraft_model::loops::SEND_IN_LOOP {
            return Some(DecidedAlone::LoopSend);
        }
        if mailcraft_model::loops::APPROVED_ALONE.contains(&tool) {
            return Some(DecidedAlone::LoopStart);
        }
        if tool == changes::PROPOSE_AGENT {
            return Some(DecidedAlone::NewAgent);
        }
        if deletes {
            return Some(DecidedAlone::Deletes);
        }
        if tools::is_chrome_tool(tool) {
            return Some(if self.chrome_asks_form(&chat.id, &call.id) { DecidedAlone::Form } else { DecidedAlone::Site });
        }
        if tool == tools::SAVE_TO_FOLDER {
            return Some(DecidedAlone::Folder);
        }
        if change.is_some_and(changes::Change::files_again) {
            return Some(DecidedAlone::FiledAgain);
        }
        (!reversible && chat.started_by_mail).then_some(DecidedAlone::MailStarted)
    }

    /// Whether `call` of chat `chat` may be approved (`approve`) or declined with others as
    /// things are now: checked itself, not looked up in what the list gives (that stops at its
    /// most, and one past it would go with the others unchecked).
    fn together_now(&mut self, chat: &str, call: &str, approve: bool) -> Result<(), DecisionSkipped> {
        let chat = self.assistant_chat(chat).map_err(|_| DecisionSkipped::NotWaiting)?.clone();
        let proposed = chat.proposals().into_iter().find(|c| c.id == call).ok_or(DecisionSkipped::NotWaiting)?;
        let planned = self.folders_proposed(&chat);
        let item = self.review_item(&chat, &proposed, &planned, chat.updated);
        match item.alone {
            Some(why) if !item.together(approve) => Err(DecisionSkipped::Alone(why)),
            _ => Ok(()),
        }
    }

    /// The calls of chat `chat` that may be approved (`approve`) or declined together now: what
    /// deciding all of a chat decides.
    pub(super) fn together_in(&mut self, chat: &str, approve: bool) -> Vec<String> {
        self.review_items(Some(chat)).into_iter().filter(|i| i.together(approve)).map(|i| i.call).collect()
    }

    /// The set `wanted` (chat and call, each once) approved (`approve`) or declined together,
    /// chat by chat in the order given: each is checked as it stands now, and one that no longer
    /// waits, or may no longer go with others, is skipped and said. Nothing joins the set: a
    /// proposal made since it was shown stays waiting.
    pub(super) fn decide_together(&mut self, wanted: &[(String, String)], approve: bool) -> DecidedTogether {
        let mut out = DecidedTogether::default();
        let mut chats: Vec<&str> = Vec::new();
        for (chat, _) in wanted {
            if !chats.contains(&chat.as_str()) {
                chats.push(chat);
            }
        }
        for chat in chats {
            let mut calls: Vec<String> = Vec::new();
            for (_, call) in wanted.iter().filter(|(c, _)| c == chat) {
                match self.together_now(chat, call, approve) {
                    Ok(()) => calls.push(call.clone()),
                    Err(why) => out.skipped.push((chat.to_string(), call.clone(), why)),
                }
            }
            if !calls.is_empty() {
                self.decide_calls(chat, &calls, approve, &mut out);
            }
            out.pending = out.pending.saturating_add(self.ai.assistant.chat(chat).map_or(0, |c| c.proposals().len()));
        }
        out
    }

    /// `calls` of chat `chat` decided, and what came of each noted in `out`.
    fn decide_calls(&mut self, chat: &str, calls: &[String], approve: bool, out: &mut DecidedTogether) {
        match self.assistant_decide_calls(chat, Some(calls), approve, false) {
            Ok(_) => self.decided_noted(chat, calls, out),
            Err(e) => out.failed.extend(calls.iter().map(|call| (chat.to_string(), call.clone(), e.to_string()))),
        }
    }

    /// What came of `calls` of chat `chat`, just decided, noted in `out`: made (or under way) or
    /// declined; approved and couldn't be made; or still waiting, never reached.
    pub(super) fn decided_noted(&self, chat: &str, calls: &[String], out: &mut DecidedTogether) {
        for call in calls {
            let run = self.ai.assistant.chat(chat).and_then(|c| c.run(call));
            match run.map(|r| (r.state, r.result.clone())) {
                Some((RunState::Failed, why)) => out.failed.push((chat.to_string(), call.clone(), why)),
                Some((RunState::Proposed, _)) | None => out.skipped.push((chat.to_string(), call.clone(), DecisionSkipped::NotWaiting)),
                Some(_) => out.applied.push((chat.to_string(), call.clone())),
            }
        }
    }
}
