//! Always allow on a chat's cards (design C): a change Undo puts back offers "Always allow this"
//! beside Approve, its tooltip naming what it would allow from then on (never for a message sent,
//! a loop's message, a delete, Junk Email, rules or settings, nor in a run arriving mail started,
//! whose cards say each change is asked, nor while Always allow is paused). A change made under a
//! rule says so, with Undo; and under a reply, what it changed is counted, with Undo all. The
//! words naming a rule are shared with AI settings › Always allowed.

use std::collections::BTreeSet;

use egui::{RichText, Ui};
use mailcraft_engine::allowing::{AllowSource, Allowable, Offer};
use mailcraft_engine::{Chat, ReviewItem, RunState, Session, ToolRun};
use serde_json::json;

use crate::theme::Tokens;
use crate::{Action, widgets};

/// A kind of change, as a rule names it.
pub(crate) fn action_said(s: &Session, action: &Allowable) -> String {
    match action {
        Allowable::MoveMessages => tl!("Moving messages").to_string(),
        Allowable::MarkRead => tl!("Marking read or unread").to_string(),
        Allowable::Flag => tl!("Flagging").to_string(),
        Allowable::Categorize => tl!("Categorizing").to_string(),
        Allowable::FollowUp => tl!("Follow-up flags and reminders").to_string(),
        Allowable::Draft => tl!("Saving drafts").to_string(),
        Allowable::FileDocuments => tl!("Filing documents as messages").to_string(),
        Allowable::AddTask => tl!("Adding tasks").to_string(),
        Allowable::ChangeTask => tl!("Changing tasks").to_string(),
        Allowable::Command { id } => {
            let name = s.registry().get(id).map_or_else(|| id.clone(), |c| crate::i18n::t(c.label).to_string());
            tf!("Running “{command}”", command = name)
        }
    }
}

/// Where a rule applies, as it ends its line: in chats, in one automation, in every conversation
/// of one of MailCraft's own agents (by its name; its id where it's gone), or for AI agents
/// outside MailCraft.
pub(crate) fn source_said(s: &Session, source: &AllowSource) -> String {
    match source {
        AllowSource::Chats => tl!("in chats").to_string(),
        AllowSource::Automation { name } => tf!("in automation “{name}”", name = name),
        AllowSource::OutsideAgents => tl!("for outside AI agents").to_string(),
        AllowSource::Agent { id } => tf!("in agent “{name}”", name = s.agent(id).map_or_else(|| id.clone(), |a| a.name)),
    }
}

/// An account as a rule names it: its address, else its name, else its id.
fn account_said(s: &Session, id: &str) -> String {
    match s.account(id) {
        Some(a) if !a.config.email.is_empty() => a.config.email.clone(),
        Some(a) if !a.config.name.is_empty() => a.config.name.clone(),
        _ => id.to_string(),
    }
}

/// The accounts a rule covers, by their addresses.
pub(crate) fn accounts_said(s: &Session, accounts: &BTreeSet<String>) -> String {
    accounts.iter().map(|a| account_said(s, a)).collect::<Vec<_>>().join(", ")
}

/// What "Always allow this" would allow from then on: "Moving messages in me@studio.example, in
/// chats".
pub(crate) fn offer_said(s: &Session, offer: &Offer) -> String {
    tf!(
        "{change} in {accounts}, {where}",
        change = action_said(s, &offer.action),
        accounts = accounts_said(s, &offer.accounts),
        where = source_said(s, &offer.source)
    )
}

/// "Always allow this", beside a proposal's Approve where its change may be: approved, and that
/// kind of change made without asking from then on, as its tooltip says. Not while Always allow
/// is paused: every change is asked then, and a rule added would make nothing unasked.
pub(in crate::panes::assistant) fn offer_button(
    ui: &mut Ui,
    s: &Session,
    chat: &Chat,
    run: &ToolRun,
    item: Option<&ReviewItem>,
    acts: &mut Vec<Action>,
) {
    let offered = run.state == RunState::Proposed && !chat.started_by_mail && !s.prefs.ai.always_paused;
    let Some(offer) = item.and_then(|i| i.offer.as_ref()).filter(|_| offered) else { return };
    let scope = offer_said(s, offer);
    let r = ui.button(tl!("Always allow this")).on_hover_text(&scope);
    ui.ctx().accesskit_node_builder(r.id, |node| node.set_description(scope.as_str()));
    if r.clicked() {
        acts.push(Action::Run("assistant.decide", json!({"chat": chat.id, "call": run.call, "approve": true, "always": true})));
    }
}

/// What a proposal's card says of where it came from: in a run arriving mail started, that each
/// change is asked, and a message to people not on that mail.
pub(in crate::panes::assistant) fn asked_why(ui: &mut Ui, t: &Tokens, chat: &Chat, run: &ToolRun, item: Option<&ReviewItem>) {
    if run.state != RunState::Proposed || !chat.started_by_mail {
        return;
    }
    let caption = tl!("Started by an arriving message: each change is asked");
    ui.add(egui::Label::new(RichText::new(caption).small().color(t.dim)).wrap());
    if item.and_then(|i| i.to_outsiders) == Some(true) {
        ui.add(egui::Label::new(RichText::new(tl!("To people not on the arriving message")).small().color(t.warn)).wrap());
    }
}

/// A change made under the person's Always allow (its card says so): Undo, while it's not
/// undone.
pub(in crate::panes::assistant) fn made_unasked(ui: &mut Ui, chat: &Chat, run: &ToolRun, acts: &mut Vec<Action>) {
    if !run.by_always || run.state != RunState::Done || run.undone {
        return;
    }
    let r = ui.button(tl!("Undo"));
    widgets::named(ui, &r, &tf!("Undo: {change}", change = super::run_line(run)), true, None);
    if r.clicked() {
        acts.push(Action::Run("assistant.undoMade", json!({"chat": chat.id, "call": run.call})));
    }
}

/// Under a reply begun by the person's turn `said`: how many changes it made that Undo can still
/// put back (a draft opened to be checked leaves nothing to undo), with Undo all.
pub(in crate::panes::assistant) fn undo_all(ui: &mut Ui, t: &Tokens, chat: &Chat, said: Option<usize>, acts: &mut Vec<Action>) {
    let Some(turn) = said else { return };
    let Some(set) = chat.changesets.iter().rev().find(|c| c.turn == turn) else { return };
    let n = set.made.iter().filter(|m| !m.undone && !m.undo.is_empty()).count();
    if n == 0 {
        return;
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let made = if n == 1 { tl!("1 change made").to_string() } else { tf!("{n} changes made", n = n) };
        ui.label(RichText::new(made).small().color(t.dim));
        ui.label(RichText::new("·").small().color(t.faint));
        if ui.link(RichText::new(tl!("Undo all")).small()).clicked() {
            acts.push(Action::Run("assistant.undoRun", json!({"chat": chat.id, "turn": turn})));
        }
    });
}
