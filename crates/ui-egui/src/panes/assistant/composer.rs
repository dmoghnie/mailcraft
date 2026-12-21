//! The box to say something in. While the model answers, a status line over it says so, with
//! Steer now (what's typed, or the first thing queued, goes in before its next step) and Stop.
//! Then what waits to be said (each to change, say now or take off), the tokens the chat takes up
//! and where its model is, what's pointed at (each taken off with its ×), the text (Enter sends,
//! Shift+Enter starts a new line), its chips (the selected messages attached, the model, the
//! browser, the skill), and Send, which reads Queue while the model answers: said then, it waits
//! for the answer (Alt+Enter steers instead).

use egui::{Key, Modifiers, RichText, Ui};
use mailcraft_engine::{Chat, ContextItem, Pending, Session};
use serde_json::json;

use super::pickers;
use super::turns::chip;
use crate::icons::{self, Icon};
use crate::menus::Choices as _;
use crate::theme;
use crate::{Action, UiState, widgets};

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
        if busy {
            status(ui, st, c, can_send, acts);
        }
        pending(ui, &t, &c.id, &c.pending, busy, acts);
    }
    usage(s, st, ui, chat);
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
    // Enter does what the main button does, before the box takes it as a new line; with Shift it
    // is one. While it answers, Alt+Enter steers.
    let has_focus = ui.memory(|m| m.has_focus(id));
    let enter = has_focus && can_send && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    let steer_key = busy && has_focus && can_send && ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::Enter));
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
    chips(s, st, ui, chat, acts);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let main = widgets::primary_button(ui, if busy { tl!("Queue") } else { tl!("Send") }, &t, can_send).clicked();
            if main || enter {
                let text = st.assistant.draft.trim().to_string();
                let context = st.assistant.context.clone();
                acts.push(match &editing {
                    Some((c, turn)) if !busy => Action::Run("assistant.edit", json!({"chat": c, "turn": turn, "text": text})),
                    _ => said(st, &text, &context, busy),
                });
            } else if steer_key {
                let text = st.assistant.draft.trim().to_string();
                let context = st.assistant.context.clone();
                acts.push(said(st, &text, &context, false));
            }
            let hint = if busy { tl!("Enter: after its answer · Alt+Enter: at its next step") } else { tl!("Shift+Enter for a new line") };
            ui.label(RichText::new(hint).small().color(t.faint));
        });
    });
}

/// The tokens the chat's latest question took of its model's window, and where its model is, in
/// a line over the box (cut short to fit, whole on hover: a long model's name, Ollama's
/// `owner/Name:tag`, stretched the pane past its width).
fn usage(s: &Session, st: &UiState, ui: &mut Ui, chat: Option<&Chat>) {
    let t = st.tokens;
    let (used, full) = chat.and_then(|c| tokens(s, c)).map_or((None, false), |(line, full)| (Some(line), full));
    let line = used.into_iter().chain(pickers::model_at(s, &st.assistant, chat)).collect::<Vec<_>>().join(" · ");
    if line.is_empty() {
        return;
    }
    ui.add(egui::Label::new(RichText::new(&line).small().color(if full { t.warn } else { t.dim })).truncate()).on_hover_text(&line);
}

/// While the model answers: that it's working, how much is queued, Steer now (what's typed goes
/// in at its next step, or else the first thing queued does) and Stop.
fn status(ui: &mut Ui, st: &UiState, chat: &Chat, typed: bool, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let queued = chat.pending.iter().filter(|p| p.queued).count();
    let first_queued = chat.pending.iter().position(|p| p.queued);
    ui.horizontal_wrapped(|ui| {
        ui.spinner();
        let mut line = tl!("Working on it").to_string();
        if queued > 0 {
            line = format!("{line} · {}", tf!("Queued: {n}", n = queued));
        }
        let shown = ui.label(RichText::new(&line).small().color(t.dim));
        ui.ctx().accesskit_node_builder(shown.id, |node| {
            node.set_role(egui::accesskit::Role::Status);
            node.set_live(egui::accesskit::Live::Polite);
            node.set_label(line.as_str());
        });
        let steer = ui.add_enabled(typed || first_queued.is_some(), egui::Button::new(tl!("Steer now")));
        if steer.on_hover_text(tl!("It reads this before its next step")).clicked() {
            if typed {
                let text = st.assistant.draft.trim().to_string();
                acts.push(said(st, &text, &st.assistant.context, false));
            } else if let Some(index) = first_queued {
                acts.push(Action::Run("assistant.sendNow", json!({"chat": chat.id, "index": index})));
            }
        }
        if ui.button(tl!("Stop")).clicked() {
            acts.push(Action::Run("assistant.stop", json!({"chat": chat.id})));
        }
    });
    ui.add_space(4.0);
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
        let attach = widgets::pill_button_named(ui, Icon::Plus, tl!("Attach"), tl!("Add the selected messages"), &t);
        if attach.clicked() && !s.selection.is_empty() {
            st.assistant.point_at(s.selection.iter().map(|k| ContextItem::Message { id: k.to_id() }).collect());
        }
        pickers::model_chip(s, st, ui, chat, acts);
        pickers::browser_chip(s, st, ui, chat, acts);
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

/// The tokens the chat's latest question took of its model's window, whether that's nearly all
/// of it (said so, first), and how many earlier turns its compaction left out. A server that
/// reuses what it read before (Ollama) counts only what's new, so a count below the estimate
/// gives way to the estimate.
fn tokens(s: &Session, chat: &Chat) -> Option<(String, bool)> {
    let context = s.latest_chat_trace(&chat.id).and_then(|r| r.context.as_ref())?;
    let counted = context.reported_input.filter(|n| *n >= context.estimated_input);
    let used = counted.unwrap_or(context.estimated_input);
    let capacity = u64::from(context.window.saturating_sub(context.output_reserve));
    let used_text = if counted.is_some() { crate::i18n::number(used) } else { format!("≈{}", crate::i18n::number(used)) };
    let mut line = tf!("Latest input: {used} / {capacity} tokens", used = used_text, capacity = crate::i18n::number(capacity));
    if context.turns_omitted > 0 {
        line = format!("{line} · {}", tf!("Earlier turns summarized: {n}", n = context.turns_omitted));
    }
    if used.saturating_mul(10) >= capacity.saturating_mul(9) {
        Some((format!("{} · {line}", tl!("Context nearly full")), true))
    } else {
        Some((line, false))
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
