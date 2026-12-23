//! The box to say something in. While the model answers, the reply's one status line is over it
//! (`status`: what it's doing, its steps, time and cost, Stop). Then what waits to be said (each
//! to change, say now or take off), what's pointed at (each taken off with its ×), the text
//! (Enter sends, Shift+Enter starts a new line), its chips (the selected messages attached, the
//! model, the browser, the skill), and a row with what the chat takes of its model's window
//! (`usage`) and Send. While the model answers, Send gives way to Steer (the main button: what's
//! typed goes in before its next step, as Alt+Enter does) and Queue (said once it has answered,
//! as Enter does), each saying its key.

use egui::{Align, Key, Modifiers, RichText, Ui};
use mailcraft_engine::{Chat, ContextItem, Pending, Session};
use serde_json::json;

use super::pickers;
use super::turns::chip;
use crate::icons::{self, Icon};
use crate::menus::Choices as _;
use crate::theme;
use crate::widgets::ButtonKind;
use crate::{Action, UiState, bidi, widgets};

pub(super) mod status;
mod usage;

#[cfg(test)]
pub(crate) use usage::short as short_tokens;

/// The box's rows, at first.
const ROWS: usize = 3;
/// The most of what waits to be said a chip shows, in characters.
const PENDING_SHOWN: usize = 80;

pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let chat_id = st.assistant.chat.clone();
    let chat = chat_id.as_deref().and_then(|c| s.ai.assistant.chat(c));
    let busy = chat_id.as_deref().is_some_and(|c| s.assistant_busy(c));
    let can_send = !st.assistant.draft.trim().is_empty();
    if let Some(c) = chat {
        status::said_as_it_ends(ui, s, &mut st.assistant.stood, c);
        status::show(ui, s, &t, c, true, acts);
        pending(ui, &t, &c.id, &c.pending, busy, acts);
    }
    // Changing what was said: so it says, with Cancel.
    let editing = st.assistant.editing.clone().filter(|(c, _)| chat_id.as_deref() == Some(c.as_str()));
    if editing.is_some() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tl!("Editing your message: the chat goes on from it again")).small().color(t.faint));
            if ui.small_button(tl!("Cancel")).clicked() {
                st.assistant.editing = None;
                st.assistant.draft.clear();
            }
        });
    }
    pointed_at(ui, st);
    let id = ui.make_persistent_id(("assistant-draft", &chat_id));
    // Enter sends, before the box takes it as a new line (with Shift it is one); while it
    // answers, Enter queues and Alt+Enter steers. What's pressed: whether it's queued. Alt+Enter
    // is asked first: Enter alone is matched with Alt held too, and Alt+Enter queued.
    let has_focus = ui.memory(|m| m.has_focus(id));
    let mut pressed = None;
    if busy && has_focus && can_send && ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::Enter)) {
        pressed = Some(false);
    } else if has_focus && can_send && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        pressed = Some(busy);
    }
    let hint = if busy { tl!("Enter: after its answer · Alt+Enter: at its next step") } else { tl!("Ask about your mail…") };
    let typed = ui.add(
        crate::widgets::text_area(&mut st.assistant.draft)
            .id(id)
            .hint_text(hint)
            .desired_rows(ROWS)
            .desired_width(f32::INFINITY)
            .font(theme::regular(crate::sizes::BODY)),
    );
    if std::mem::take(&mut st.assistant.focus) {
        typed.request_focus();
    }
    chips(s, st, ui, chat, acts);
    ui.add_space(crate::sizes::GAP_S / 2.0);
    let size = egui::vec2(ui.available_width(), crate::sizes::PANE_CONTROL_H);
    ui.allocate_ui_with_layout(size, bidi::row_from_end(Align::Center), |ui| {
        if let Some(queued) = send_buttons(ui, &t, busy, can_send) {
            pressed = Some(queued);
        }
        ui.with_layout(bidi::row_from_start(Align::Center), |ui| usage::show(s, st, ui, chat));
    });
    if let Some(queued) = pressed {
        let text = st.assistant.draft.trim().to_string();
        let context = st.assistant.context.clone();
        acts.push(match &editing {
            Some((c, turn)) if !busy => Action::Run("assistant.edit", json!({"chat": c, "turn": turn, "text": text})),
            _ => said(st, &text, &context, queued),
        });
    }
}

/// Send; while the model answers, Steer (the main button: before its next step) and Queue
/// (after its answer), each saying what it does and its key on hover and to a screen reader.
/// Which was pressed: whether what's typed is queued.
fn send_buttons(ui: &mut Ui, t: &theme::Tokens, busy: bool, can_send: bool) -> Option<bool> {
    if !busy {
        let send = widgets::pane_button(ui, ButtonKind::Primary, tl!("Send"), t, can_send);
        return send.on_hover_text(tl!("Shift+Enter for a new line")).clicked().then_some(false);
    }
    let mut button = |kind: ButtonKind, label: &str, what: &str, key: &str| {
        let r = widgets::pane_button(ui, kind, label, t, can_send);
        let said = format!("{what} · {key}");
        ui.ctx().accesskit_node_builder(r.id, |node| node.set_description(said.as_str()));
        r.on_hover_text(&said).on_disabled_hover_text(&said).clicked()
    };
    let steered = button(ButtonKind::Primary, tl!("Steer"), tl!("It reads this before its next step"), "Alt+Enter");
    let queued = button(ButtonKind::Secondary, tl!("Queue"), tl!("After its answer"), "Enter");
    if steered { Some(false) } else { queued.then_some(true) }
}

/// What's pointed at, each taken off with its ×.
fn pointed_at(ui: &mut Ui, st: &mut UiState) {
    if st.assistant.context.is_empty() {
        return;
    }
    let t = st.tokens;
    let mut off = None;
    ui.horizontal_wrapped(|ui| {
        for (i, item) in st.assistant.context.iter().enumerate() {
            ui.horizontal(|ui| {
                chip(ui, &t, &st.assistant, item);
                if widgets::tiny_icon_button(ui, Icon::Close, "Remove", &t).clicked() {
                    off = Some(i);
                }
            });
        }
    });
    if let Some(i) = off {
        st.assistant.context.remove(i);
    }
    ui.add_space(4.0);
}

/// The box's chips: the selected messages attached, the model, the browser and the skill.
fn chips(s: &Session, st: &mut UiState, ui: &mut Ui, chat: Option<&Chat>, acts: &mut Vec<Action>) {
    let t = st.tokens;
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let attach = widgets::pane_pill_named(ui, Icon::Plus, tl!("Attach"), tl!("Add the selected messages"), &t);
        if attach.clicked() && !s.selection.is_empty() {
            st.assistant.point_at(s.selection.iter().map(|k| ContextItem::Message { id: k.to_id() }).collect());
        }
        pickers::model_chip(s, st, ui, chat, acts);
        pickers::browser_chip(s, st, ui, chat, acts);
        pickers::memory_switch(s, st, ui, chat, acts);
        skill_chip(s, st, ui, chat);
    });
}

/// The skill the chat goes by: picked for a new one (from those on), named for one begun with it.
fn skill_chip(s: &Session, st: &mut UiState, ui: &mut Ui, chat: Option<&Chat>) {
    let t = st.tokens;
    if let Some(c) = chat {
        if let Some(k) = &c.skill {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                icons::paint(ui.painter(), r, Icon::Sparkle, t.dim);
                ui.label(RichText::new(crate::dialogs::skill_said(k)).small().color(t.dim)).on_hover_text(tl!("Skill"));
            });
        }
        return;
    }
    let on: Vec<_> = s.skills().iter().filter(|k| !k.off).collect();
    if on.is_empty() {
        return;
    }
    let current = st.assistant.skill.as_deref().map_or_else(|| tl!("No skill").to_string(), |k| crate::dialogs::skill_said(k).to_string());
    let chosen = st.assistant.skill.clone();
    let combo = egui::ComboBox::from_id_salt("assistant-skill").selected_text(current.clone()).show_choices(ui, |ui| {
        let mut picked = None;
        if ui.selectable_label(chosen.is_none(), tl!("No skill")).clicked() {
            picked = Some(None);
        }
        for k in &on {
            if ui.selectable_label(chosen.as_deref() == Some(k.name.as_str()), crate::dialogs::skill_said(&k.name)).clicked() {
                picked = Some(Some(k.name.clone()));
            }
        }
        picked
    });
    let response = combo.response.accessible_name(tl!("Skill"));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_value(current.as_str()));
    if let Some(Some(skill)) = combo.inner {
        st.assistant.skill = skill;
    }
}

/// What waits to be said in chat `chat`, a chip each: what it is (its start), when it goes, and
/// its buttons: Change takes it back into the box, Send now says it at once (or, while it
/// answers, at its next step), × takes it off.
fn pending(ui: &mut Ui, t: &theme::Tokens, chat: &str, held: &[Pending], busy: bool, acts: &mut Vec<Action>) {
    if held.is_empty() {
        return;
    }
    for (index, p) in held.iter().enumerate() {
        ui.horizontal(|ui| {
            let when = if p.queued { tl!("After its answer") } else { tl!("At its next step") };
            ui.label(RichText::new(when).small().color(t.faint));
            let shown: String = p.text.chars().take(PENDING_SHOWN).collect();
            let more = if p.text.chars().count() > PENDING_SHOWN { "…" } else { "" };
            ui.add(egui::Label::new(RichText::new(format!("{shown}{more}")).color(t.text)).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::tiny_icon_button(ui, Icon::Close, "Remove", t).clicked() {
                    acts.push(Action::Run("assistant.unqueue", json!({"chat": chat, "index": index})));
                }
                if (p.queued || !busy) && ui.small_button(tl!("Send now")).clicked() {
                    acts.push(Action::Run("assistant.sendNow", json!({"chat": chat, "index": index})));
                }
                if ui.small_button(tl!("Change")).clicked() {
                    acts.push(Action::ChangePending { chat: chat.to_string(), index });
                }
            });
        });
    }
    ui.add_space(4.0);
}

/// Say `text` in the chat shown, as [`send`] does; while it answers, `queued` keeps it for after
/// the answer.
fn said(st: &UiState, text: &str, context: &[ContextItem], queued: bool) -> Action {
    match send(st, text, context) {
        Action::Run(id, mut v) if queued => {
            v["queue"] = json!(true);
            Action::Run(id, v)
        }
        a => a,
    }
}

/// Say `text` in the chat shown (a new one when none is), pointing at `context`: a new chat asks
/// the model picked for it, with the skill picked for it.
pub(super) fn send(st: &UiState, text: &str, context: &[ContextItem]) -> Action {
    let a = &st.assistant;
    let mut v = match (&a.chat, &a.profile) {
        (Some(c), _) => json!({"chat": c, "text": text, "context": context}),
        (None, Some(p)) => json!({"profile": p, "text": text, "context": context}),
        (None, None) => json!({"text": text, "context": context}),
    };
    if a.chat.is_none()
        && let Some(skill) = &a.skill
    {
        v["skill"] = json!(skill);
    }
    if st.assistant.new_chat_alternate_browser && v.get("chat").is_none() {
        if let Some(route) = &st.assistant.new_browser_route {
            v["browserRoute"] = json!(route);
        } else {
            v["alternateBrowser"] = json!(true);
        }
    }
    without_memory(st, &mut v);
    of_agent(st, &mut v);
    Action::Run("assistant.send", v)
}

/// A new chat begun with the box's Memory switch off leaves memory out: `v`, what's said, says
/// so. One begun already is changed by the switch itself (`memory.leaveOut`).
fn without_memory(st: &UiState, v: &mut serde_json::Value) {
    if st.assistant.new_chat_memory_out && v.get("chat").is_none() {
        v["memory"] = json!(false);
    }
}

/// A new chat begun on the Agents tab, in the box of an agent picked there, is a conversation
/// of that agent: `v`, what's said, names it. The Assistant's names none.
fn of_agent(st: &UiState, v: &mut serde_json::Value) {
    if v.get("chat").is_none()
        && let Some(id) = st.assistant.new_chat_agent()
    {
        v["agent"] = json!(id);
    }
}

/// A new chat begun with skill `skill`, said as `said` (its name as the window shows it),
/// pointing at `context`: it asks the model picked for it, or else the skill's.
pub(super) fn begin(st: &UiState, skill: &str, said: &str, context: &[ContextItem]) -> Action {
    let mut v = json!({"skill": skill, "text": said, "context": context});
    if let Some(p) = &st.assistant.profile {
        v["profile"] = json!(p);
    }
    if st.assistant.new_chat_alternate_browser && v.get("chat").is_none() {
        if let Some(route) = &st.assistant.new_browser_route {
            v["browserRoute"] = json!(route);
        } else {
            v["alternateBrowser"] = json!(true);
        }
    }
    without_memory(st, &mut v);
    of_agent(st, &mut v);
    Action::Run("assistant.send", v)
}
