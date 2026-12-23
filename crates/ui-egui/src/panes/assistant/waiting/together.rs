//! Decisions taken together (fork issue 184), as the window shows them. Which may go together is
//! the engine's to say, once (`Session::decisions_waiting`): a chat's Approve all and Decline
//! all, and the review inbox's ticks, read the same list ([`set_of`]), and each says why a
//! decision is left out ([`alone_said`]). Declining takes a loop's message with the rest;
//! approving never does (owner decision 1). The set shown is the set sent, call by call
//! (`ToDecision::Together`), so a proposal that comes after it was shown never joins it.
//! What came of a set is said where it was decided ([`Batch`], [`summary`]): how many were
//! approved or declined, skipped (each with why) and still wait, with Undo for what Undo puts
//! back.

use egui::{RichText, Ui};
use mailcraft_engine::{DecidedAlone, ReviewItem, Session};
use serde_json::Value;

use super::selection::Picked;
use crate::theme::Tokens;
use crate::{Action, widgets};

/// Why a decision is taken on its own, in the window's language.
pub(crate) fn alone_said(why: DecidedAlone) -> &'static str {
    match why {
        DecidedAlone::LoopSend => tl!("Sends a message: approved on its own"),
        DecidedAlone::LoopStart => tl!("Starts an open loop: approved on its own"),
        DecidedAlone::NewAgent => tl!("Makes an agent: approved on its own"),
        DecidedAlone::Deletes => tl!("Deletes: decided on its own"),
        DecidedAlone::Site => tl!("Approves a site in Chrome: decided on its own"),
        DecidedAlone::Form => tl!("Submits a form: decided on its own"),
        DecidedAlone::Folder => tl!("Saves into a folder that asks: decided on its own"),
        DecidedAlone::FiledAgain => tl!("Files another copy: decided on its own"),
        DecidedAlone::MailStarted => tl!("Undo can't put it back: decided on its own"),
    }
}

/// Why a decision named in a set was skipped, by the code `review.decide` gives.
fn skipped_said(code: &str) -> &'static str {
    match code {
        "loopSend" => alone_said(DecidedAlone::LoopSend),
        "loopStart" => alone_said(DecidedAlone::LoopStart),
        "newAgent" => alone_said(DecidedAlone::NewAgent),
        "deletes" => alone_said(DecidedAlone::Deletes),
        "site" => alone_said(DecidedAlone::Site),
        "form" => alone_said(DecidedAlone::Form),
        "folder" => alone_said(DecidedAlone::Folder),
        "filedAgain" => alone_said(DecidedAlone::FiledAgain),
        "mailStarted" => alone_said(DecidedAlone::MailStarted),
        _ => tl!("No longer waiting"),
    }
}

/// The decisions of `items` that may be approved (`approve`) or declined together, chat `chat`'s
/// alone when given: the set a surface shows, and sends.
pub(crate) fn set_of<'a>(items: &'a [ReviewItem], chat: Option<&'a str>, approve: bool) -> impl Iterator<Item = &'a ReviewItem> {
    items.iter().filter(move |i| i.together(approve) && chat.is_none_or(|c| c == i.chat))
}

/// Those of chat `chat` never approved with others, each with why.
pub(crate) fn left_out<'a>(items: &'a [ReviewItem], chat: &'a str) -> impl Iterator<Item = (&'a ReviewItem, DecidedAlone)> {
    items.iter().filter(move |i| i.chat == chat).filter_map(|i| i.alone.map(|why| (i, why)))
}

/// What came of a set decided together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Batch {
    /// The chat whose Approve all or Decline all it was; none: the review inbox's.
    pub(crate) chat: Option<String>,
    pub(crate) approve: bool,
    /// The set as it was sent, by chat and call: what was shown.
    pub(crate) sent: Vec<(String, String)>,
    /// Decided, by chat and call.
    pub(crate) applied: Vec<(String, String)>,
    /// Left as they were: what each does, and why.
    pub(crate) skipped: Vec<(String, &'static str)>,
    /// Approved, and couldn't be made.
    pub(crate) failed: usize,
    /// Still waiting, in the chats the set named.
    pub(crate) pending: usize,
}

impl Batch {
    /// `review.decide`'s answer `v` to the set `sent`, decided from chat `chat` (none: the review
    /// inbox); `what`, a decision's line as it was listed.
    pub(crate) fn of(chat: Option<String>, approve: bool, sent: Vec<(String, String)>, v: &Value, what: &dyn Fn(&str, &str) -> String) -> Batch {
        let pair = |i: &Value| Some((i.get("chat")?.as_str()?.to_string(), i.get("call")?.as_str()?.to_string()));
        let list = |key: &str| v.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let skipped = list("skipped")
            .iter()
            .filter_map(|i| {
                let (chat, call) = pair(i)?;
                Some((what(&chat, &call), skipped_said(i.get("code").and_then(Value::as_str).unwrap_or_default())))
            })
            .collect();
        Batch {
            chat,
            approve,
            sent,
            applied: list("applied").iter().filter_map(pair).collect(),
            skipped,
            failed: list("failed").len(),
            pending: v.get("pending").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or_default(),
        }
    }

    /// How it went, in a line: "Approved: 2 · Skipped: 1 · Still waiting: 2".
    pub(crate) fn said(&self) -> String {
        let n = |n: usize| crate::i18n::number(u64::try_from(n).unwrap_or(u64::MAX));
        let done = self.applied.len();
        let mut parts = vec![if self.approve { tf!("Approved: {n}", n = n(done)) } else { tf!("Declined: {n}", n = n(done)) }];
        if !self.skipped.is_empty() {
            parts.push(tf!("Skipped: {n}", n = n(self.skipped.len())));
        }
        if self.failed > 0 {
            parts.push(tf!("Couldn't be done: {n}", n = n(self.failed)));
        }
        parts.push(tf!("Still waiting: {n}", n = n(self.pending)));
        parts.join(" · ")
    }
}

/// What came of the last set decided from `chat` (none: the review inbox), where it was decided:
/// its counts, each one skipped with why, and, in a chat, Undo for what of it Undo still puts
/// back (the review inbox lists what was approved under it, each with its Undo, and Undo all).
/// Said to a screen reader once, as it comes.
pub(crate) fn summary(ui: &mut Ui, s: &Session, t: &Tokens, picked: &mut Picked, chat: Option<&str>, acts: &mut Vec<Action>) {
    let Some(batch) = picked.batch.as_ref().filter(|b| b.chat.as_deref() == chat) else { return };
    let said = batch.said();
    ui.add_space(crate::sizes::GAP_S);
    let line = ui.add(egui::Label::new(RichText::new(&said).small().color(t.text)).wrap());
    ui.ctx().accesskit_node_builder(line.id, |node| node.set_live(egui::accesskit::Live::Polite));
    for (what, why) in &batch.skipped {
        ui.add(egui::Label::new(RichText::new(format!("{what} · {why}")).small().color(t.dim)).wrap());
    }
    let undo = if chat.is_some() { picked.undoable_of(s, &batch.applied) } else { Vec::new() };
    ui.horizontal_wrapped(|ui| {
        if !undo.is_empty() {
            let r = ui.small_button(tl!("Undo"));
            widgets::named(ui, &r, &tf!("Undo: {change}", change = said), true, None);
            if r.clicked() {
                acts.extend(undo.iter().map(|(chat, call)| Action::Run("assistant.undoMade", serde_json::json!({"chat": chat, "call": call}))));
            }
        }
        if ui.small_button(tl!("Dismiss")).clicked() {
            picked.batch = None;
        }
    });
}
