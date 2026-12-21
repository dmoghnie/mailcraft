//! What a notification of an automation's run may approve (owner decision 7): only what's low
//! risk. A change Undo puts back, of the kinds Always allow could cover (a move, never into
//! Deleted Items or Junk Email; read, flags, categories, follow-ups; a draft saved; a task), and
//! a loop's reply inside the conversation the person approved, to the people approved
//! (`mailcraft_model::loops::inside_approval`). The rest is looked at in MailCraft (Open only):
//! the first message of a conversation, any other message, new recipients, deleting, rules,
//! settings, folders, scripts and outside tools, events and contacts, and any run that proposed
//! more than [`NOTICE_APPROVE_MOST`] changes. Approving from the notification runs
//! `assistant.decide` for each, which checks every one again as it's made.

use mailcraft_model::loops::{LoopOutgoing, LoopState, SEND_IN_LOOP, inside_approval};
use mailcraft_model::{AiToolCall, Phrase};
use serde::Serialize;

use super::super::Chat;
use super::super::changes::{Change, NEVER_UNASKED, loop_card_line};
use crate::Session;

/// The most changes one run may propose and still be approved from its notification: a bigger
/// batch is looked at in MailCraft.
pub const NOTICE_APPROVE_MOST: usize = 5;

/// A change a run proposed, as its notification tells of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportProposal {
    /// The call that proposed it, which `assistant.decide` approves.
    pub call: String,
    /// What it does, in a line: a message's with every recipient in full.
    pub what: String,
    /// The same, for the window to say in its language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<Phrase>,
    /// Whether the notification may approve it (low risk), rather than only open MailCraft.
    pub here: bool,
}

impl Session {
    /// The changes chat `chat` proposed that wait for the person, each with whether a
    /// notification may approve it, as they stand now: none when the chat is gone.
    pub fn notice_proposals(&mut self, chat: &str) -> Vec<ReportProposal> {
        let Ok(c) = self.assistant_chat(chat).map(|c| c.clone()) else { return Vec::new() };
        self.proposals_noticed(&c)
    }

    /// [`Session::notice_proposals`] of `chat`.
    pub(super) fn proposals_noticed(&mut self, chat: &Chat) -> Vec<ReportProposal> {
        let open = chat.proposals();
        let few = open.len() <= NOTICE_APPROVE_MOST;
        // Several are approved together by its one button: only what may be (`together.rs`),
        // and stricter than that, as each alone is.
        let several = open.len() > 1;
        let planned = self.folders_proposed(chat);
        open.iter()
            .map(|call| {
                let (here, said) = self.notice_approves(chat, call);
                let here = here && (!several || self.review_item(chat, call, &planned, chat.updated).alone.is_none());
                let run = chat.run(&call.id);
                let (what, line) = match said {
                    Some(p) => (p.text(), p.worded()),
                    None => (run.map(|r| r.what.clone()).unwrap_or_default(), run.and_then(|r| r.line.clone())),
                };
                ReportProposal { call: call.id.clone(), what, line, here: few && here }
            })
            .collect()
    }

    /// Whether a notification may approve `call` of `chat` alone; for a loop's message, its line
    /// with the recipients it goes to (the agent may have named none: the conversation's).
    fn notice_approves(&mut self, chat: &Chat, call: &AiToolCall) -> (bool, Option<Phrase>) {
        if NEVER_UNASKED.contains(&call.name.as_str()) {
            return (false, None);
        }
        let planned = self.folders_proposed(chat);
        match self.change_to_make(chat, &call.name, &call.input, &planned) {
            Ok(Change::LoopSend(out)) if call.name == SEND_IN_LOOP => self.loop_reply_noticed(chat, &call.id, &out),
            // A message other than a loop's reply is never approved from a notification.
            Ok(Change::LoopSend(_)) | Err(_) => (false, None),
            Ok(change) => (self.allowable(&change).is_ok(), None),
        }
    }

    /// Whether `out`, proposed in `chat` as `call`, answers inside its loop's approved
    /// conversation, to the people approved, its loop still waiting on that proposal; its line,
    /// with whom it goes to.
    fn loop_reply_noticed(&mut self, chat: &Chat, call: &str, out: &LoopOutgoing) -> (bool, Option<Phrase>) {
        let Ok(item) = self.loop_item(&out.loop_id) else { return (false, None) };
        let waits_on_it = matches!(&item.state, LoopState::AwaitingApproval { chat: c, call: k } if *c == chat.id && k == call);
        let receipts = item.approval.as_ref().is_some_and(|a| a.receipts);
        let Ok(prepared) = self.loop_prepare(&item, out, receipts) else { return (false, None) };
        let run = self.loop_run_of(chat, &item);
        let goes = &prepared.outgoing;
        let line = loop_card_line(&LoopOutgoing { to: goes.to.clone(), cc: goes.cc.clone(), ..out.clone() });
        (waits_on_it && inside_approval(&item, goes, run, &prepared.checks, self.clock.now), Some(line))
    }
}
