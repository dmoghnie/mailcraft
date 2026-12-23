//! A message the model wrote, as a card: who it's to (and copied to), its subject, its text and
//! the files it carries. Proposed, Open draft approves it (it opens to be checked and sent; nothing is sent) and
//! Change it… asks in the box what to change, after what's typed there; opened, Open draft
//! brings it back while it's still being written. A draft written again says what changed from
//! the one before (`changed`), and a proposed one where each of its values is found
//! (`turns/why.rs`).

use egui::{Margin, RichText, Ui};
use mailcraft_engine::{Chat, RunState, Session, ToolRun};
use serde_json::{Value, json};

use super::AssistantUi;

mod changed;
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, widgets};

/// The most of its text the card shows, in characters.
const BODY_SHOWN: usize = 600;

/// The card for `run`, a message written with `input` (the model's call, or its script's).
#[allow(clippy::too_many_arguments)]
pub(super) fn show(ui: &mut Ui, s: &Session, t: &Tokens, a: &mut AssistantUi, chat: &Chat, run: &ToolRun, input: &Value, acts: &mut Vec<Action>) {
    let field = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
    let (to, cc, subject, body) = (field("to"), field("cc"), field("subject"), field("body"));
    let proposed = run.state == RunState::Proposed;
    let (state, color) = match (proposed, run.by_always, run.undone) {
        // In the text's colour: the accent is the card's main button's alone.
        (true, ..) => (tl!("Needs your approval"), t.text),
        // Saved to Drafts under Always allow, never opened.
        (false, true, false) => (tl!("Done by Always allow"), t.ok),
        (false, true, true) => (tl!("Undone"), t.faint),
        (false, false, _) => (tl!("Opened"), t.ok),
    };
    ui.add_space(4.0);
    let (fill, line) = t.card();
    let frame = egui::Frame::new().fill(fill).stroke(line).corner_radius(crate::sizes::SURFACE_RADIUS).inner_margin(Margin::symmetric(10, 8));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::NewMail, t.text);
            ui.label(RichText::new(tl!("Draft")).small().strong().color(t.text));
            ui.label(RichText::new(state).small().color(color));
        });
        // To whom: as written, or (a reply) what it answers.
        let whom = if to.is_empty() { super::turns::run_line(run) } else { format!("{} {to}", tl!("To:")) };
        ui.add(egui::Label::new(RichText::new(whom).small().color(t.dim)).wrap());
        if !cc.is_empty() {
            ui.add(egui::Label::new(RichText::new(format!("{} {cc}", tl!("Cc:"))).small().color(t.dim)).wrap());
        }
        if !subject.is_empty() {
            ui.add(egui::Label::new(RichText::new(&subject).strong().color(t.text)).wrap());
        }
        let shown: String = body.chars().take(BODY_SHOWN).collect();
        let more = if body.chars().count() > BODY_SHOWN { "…" } else { "" };
        ui.add(egui::Label::new(RichText::new(format!("{shown}{more}")).color(t.text)).wrap().selectable(true));
        files(ui, t, chat, input, acts);
        // Written again after one before it: what's different.
        changed::show(ui, t, chat, run, input);
        ui.add_space(4.0);
        super::turns::always::asked_why(ui, t, chat, run, a.review.item(&chat.id, &run.call));
        if proposed {
            super::turns::why::show(ui, s, t, chat, run, acts);
        }
        ui.horizontal_wrapped(|ui| buttons(ui, s, t, a, chat, run, (&subject, &body), acts));
    });
}

/// The files it carries: those made in the chat, each with Open and Save as, and those of
/// messages it forwards, by name.
fn files(ui: &mut Ui, t: &Tokens, chat: &Chat, input: &Value, acts: &mut Vec<Action>) {
    let ids = input.get("files").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    for f in ids.iter().filter_map(Value::as_str).filter_map(|id| chat.files.iter().find(|f| f.id == id.trim())) {
        ui.add_space(4.0);
        super::turns::made::chip(ui, t, chat, f, acts);
    }
    let forwarded: Vec<&str> = input
        .get("forward_files")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(|f| f.get("name").and_then(Value::as_str)).collect())
        .unwrap_or_default();
    if !forwarded.is_empty() {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::Attach, t.dim);
            ui.add(egui::Label::new(RichText::new(forwarded.join(", ")).small().color(t.dim)).wrap());
        });
    }
}

/// Open draft, (proposed) Decline, and Change it…: the main button, then Decline, then the
/// others, in the order every proposal's card has them.
#[allow(clippy::too_many_arguments)]
fn buttons(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    a: &mut AssistantUi,
    chat: &Chat,
    run: &ToolRun,
    (subject, body): (&str, &str),
    acts: &mut Vec<Action>,
) {
    let decide = |approve: bool| Action::Run("assistant.decide", json!({"chat": chat.id, "call": run.call, "approve": approve}));
    if run.state == RunState::Proposed {
        if widgets::pane_button(ui, widgets::ButtonKind::Primary, tl!("Open draft"), t, true).clicked() {
            acts.push(decide(true));
        }
    } else {
        let open = writing(s, subject, body);
        let button = ui.add_enabled(open.is_some(), egui::Button::new(tl!("Open draft")));
        let button = button.on_disabled_hover_text(tl!("It's no longer being written: look in Drafts"));
        if button.clicked()
            && let Some(id) = open
        {
            acts.push(Action::Run("compose.activate", json!({"id": id})));
        }
    }
    if run.state == RunState::Proposed && widgets::pane_button(ui, widgets::ButtonKind::Secondary, tl!("Decline"), t, true).clicked() {
        acts.push(decide(false));
    }
    if ui.button(tl!("Change it…")).clicked() {
        a.draft = change_asked(&a.draft);
        a.focus = true;
    }
    // Saved to Drafts, not opened: Always allow may cover it.
    super::turns::always::offer_button(ui, s, chat, run, a.review.item(&chat.id, &run.call), acts);
    super::turns::always::made_unasked(ui, chat, run, acts);
}

/// The box asking what to change in the draft: what was typed in it kept, after the ask.
fn change_asked(typed: &str) -> String {
    let ask = tl!("Change the draft:");
    let typed = typed.trim_start();
    if typed.starts_with(ask) {
        typed.to_string()
    } else if typed.is_empty() {
        format!("{ask} ")
    } else {
        format!("{ask} {typed}")
    }
}

/// The message being written that this draft opened as, while it is: its text begins with the
/// draft's (it's put before the signature), or, changed since, it has the draft's subject.
fn writing(s: &Session, subject: &str, body: &str) -> Option<u64> {
    let body = body.trim_end();
    let by_text = s.all_composes().find(|c| !body.is_empty() && c.body.starts_with(body));
    let by_subject = || s.all_composes().find(|c| !subject.is_empty() && c.subject.trim() == subject);
    by_text.or_else(by_subject).map(|c| c.id)
}
