//! The box to say something in: what waits to be said above it (each to change, say now or
//! take off), then what's pointed at (each taken off with its ×), the text (Enter sends,
//! Shift+Enter starts a new line), the selected messages added with +, and Send, with Stop while
//! the model answers. Said while it answers, it goes in before its next step; with Alt+Enter, or
//! Queue, once it has answered.

use egui::{Key, Modifiers, RichText, Ui};
use mailcraft_engine::{ContextItem, Pending, Session};
use serde_json::json;

use super::turns::chip;
use crate::icons::Icon;
use crate::theme;
use crate::{Action, UiState, widgets};

/// The box's rows, at first.
const ROWS: usize = 3;
/// The most of what waits to be said a chip shows, in characters.
const PENDING_SHOWN: usize = 80;

pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let chat = st.assistant.chat.clone();
    let busy = chat.as_deref().is_some_and(|c| s.assistant_busy(c));
    if let Some(c) = chat.as_deref().and_then(|c| s.ai.assistant.chat(c)) {
        if let Some(context) = s.latest_chat_trace(&c.id).and_then(|r| r.context.as_ref()) {
            let used = context.reported_input.unwrap_or(context.estimated_input);
            let capacity = u64::from(context.window.saturating_sub(context.output_reserve));
            let used_text = if context.reported_input.is_some() { used.to_string() } else { format!("≈{used}") };
            let line = tf!("Latest input: {used} / {capacity} tokens", used = used_text, capacity = capacity);
            let near_limit = used.saturating_mul(10) >= capacity.saturating_mul(9);
            if near_limit {
                ui.label(RichText::new(format!("{} · {line}", tl!("Context nearly full"))).small().color(t.warn));
            } else {
                ui.label(RichText::new(line).small().color(t.dim));
            }
        }
        pending(ui, &t, &c.id, &c.pending, busy, acts);
    }
    // Changing what was said: so it says, with Cancel.
    let editing = st.assistant.editing.clone().filter(|(c, _)| chat.as_deref() == Some(c.as_str()));
    if editing.is_some() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tl!("Editing your message: the chat goes on from it again")).small().color(t.faint));
            if ui.small_button(tl!("Cancel")).clicked() {
                st.assistant.editing = None;
                st.assistant.draft.clear();
            }
        });
    }
    if !st.assistant.context.is_empty() {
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
    let id = ui.make_persistent_id(("assistant-draft", &chat));
    // Enter sends, before the box takes it as a new line; with Shift it is one.
    let has_focus = ui.memory(|m| m.has_focus(id));
    let can_send = !st.assistant.draft.trim().is_empty();
    let enter = has_focus && can_send && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    // While it answers, Alt+Enter keeps it for after the answer.
    let queue_key = busy && has_focus && can_send && ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::Enter));
    let typed = ui.add(
        crate::widgets::text_area(&mut st.assistant.draft)
            .id(id)
            .hint_text(tl!("Ask about your mail…"))
            .desired_rows(ROWS)
            .desired_width(f32::INFINITY)
            .font(theme::regular(crate::sizes::BODY)),
    );
    if std::mem::take(&mut st.assistant.focus) {
        typed.request_focus();
    }
    ui.horizontal(|ui| {
        let add = widgets::tiny_icon_button(ui, Icon::Plus, "Add the selected messages", &t);
        if add.clicked() && !s.selection.is_empty() {
            st.assistant.point_at(s.selection.iter().map(|k| ContextItem::Message { id: k.to_id() }).collect());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // While it answers, Stop is the main button, rightmost; Send steers beside it.
            if busy
                && widgets::primary_button(ui, tl!("Stop"), &t, true).clicked()
                && let Some(c) = &chat
            {
                acts.push(Action::Run("assistant.stop", json!({"chat": c})));
            }
            let send_button = if busy {
                ui.add_enabled(can_send, egui::Button::new(tl!("Send"))).clicked()
            } else {
                widgets::primary_button(ui, tl!("Send"), &t, can_send).clicked()
            };
            let sending = send_button || enter;
            let queued = busy && (ui.add_enabled(can_send, egui::Button::new(tl!("Queue"))).clicked() || queue_key);
            if sending || queued {
                let text = st.assistant.draft.trim().to_string();
                let context = st.assistant.context.clone();
                acts.push(match &editing {
                    Some((c, turn)) if !busy => Action::Run("assistant.edit", json!({"chat": c, "turn": turn, "text": text})),
                    _ => said(st, &text, &context, queued),
                });
            }
            if busy {
                ui.label(RichText::new(tl!("Enter: at its next step · Alt+Enter: after its answer")).small().color(t.faint));
            } else {
                ui.label(RichText::new(tl!("Shift+Enter for a new line")).small().color(t.faint));
            }
        });
    });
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
/// the model picked for it.
pub(super) fn send(st: &UiState, text: &str, context: &[ContextItem]) -> Action {
    let a = &st.assistant;
    let mut v = match (&a.chat, &a.profile) {
        (Some(c), _) => json!({"chat": c, "text": text, "context": context}),
        (None, Some(p)) => json!({"profile": p, "text": text, "context": context}),
        (None, None) => json!({"text": text, "context": context}),
    };
    if st.assistant.new_chat_alternate_browser && v.get("chat").is_none() {
        if let Some(route) = &st.assistant.new_browser_route {
            v["browserRoute"] = json!(route);
        } else {
            v["alternateBrowser"] = json!(true);
        }
    }
    Action::Run("assistant.send", v)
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
    Action::Run("assistant.send", v)
}
