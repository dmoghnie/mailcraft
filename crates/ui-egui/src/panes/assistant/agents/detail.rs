//! The details of the agent picked, in place of the list (on the board, its box expanded): what
//! it acts as (a session of the agents' store), its model, the tasks it holds, its channels, its
//! storage use and its recent activity, as far as each is known for its kind; and what can be
//! done to it. Open shows its chat, or its session's page in File › Info; Pause and Resume turn
//! an automation off and on; End session… ends a session of the store, asked first in red (it
//! can't be undone, issue 137's way); Try again runs a failed automation again, or asks a failed
//! chat's model again where it can be.

use egui::{RichText, Ui};
use mailcraft_engine::Session;
use mailcraft_engine::model::dates;
use serde_json::json;

use super::store::{Detail, Part, StoreSession};
use super::{Key, Row, State};
use crate::sizes::{BODY, CAPTION, GAP_M, GAP_S, SUBTITLE};
use crate::theme::{self, Tokens};
use crate::{Action, UiState, backstage, widgets};

/// The most of a chat's tools, or an automation's runs, its recent activity shows.
const ACTIVITY_SHOWN: usize = 5;

/// The rows of facts (label, value) for an agent, and its recent activity, newest first: what it
/// was and when (none: no time to say).
type Said = (Vec<(&'static str, String)>, Part<Vec<(String, Option<i64>)>>);

pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, r: &Row, acts: &mut Vec<Action>) {
    let t = st.tokens;
    egui::ScrollArea::vertical().id_salt("assistant-agent-detail").auto_shrink(false).show(ui, |ui| {
        ui.add(egui::Label::new(RichText::new(&r.name).font(theme::semibold(SUBTITLE)).color(t.text)).wrap());
        ui.label(RichText::new(format!("{} · {}", r.kind.one(), r.state.label())).font(theme::regular(CAPTION)).color(t.dim));
        let (facts, activity) = said(s, st, r);
        // Said once: an idle automation's line is its schedule, a fact below.
        if !r.doing.is_empty() && !facts.iter().any(|(_, value)| *value == r.doing) {
            ui.add_space(GAP_S);
            let ink = if r.state == State::Failed { t.danger } else { t.text };
            ui.add(egui::Label::new(RichText::new(&r.doing).font(theme::regular(BODY)).color(ink)).wrap());
        }
        ui.add_space(GAP_M);
        actions(s, st, ui, r, acts);
        ui.add_space(GAP_M);
        widgets::Grid::new("assistant-agent-facts").num_columns(2).spacing(egui::vec2(GAP_M, GAP_S)).show(ui, |g| {
            for (label, value) in facts {
                g.cell(|ui| ui.label(RichText::new(label).font(theme::regular(CAPTION)).color(t.dim)));
                g.cell(|ui| ui.add(egui::Label::new(RichText::new(value).font(theme::regular(BODY)).color(t.text)).wrap()));
                g.end_row();
            }
        });
        ui.add_space(GAP_M);
        ui.label(RichText::new(tl!("Recent activity")).font(theme::semibold(CAPTION)).color(t.dim));
        ui.add_space(GAP_S);
        recent(ui, &t, s, activity);
    });
}

/// What's known of something read from the agents' store, in words.
fn part_said<T>(part: &Part<T>, said: impl Fn(&T) -> String) -> String {
    match part {
        Part::Loading => "…".to_string(),
        Part::Ready(x) => said(x),
        Part::Failed => tl!("Not known").to_string(),
    }
}

/// Names one after another, or None.
fn listed(names: &[String]) -> String {
    if names.is_empty() { tl!("None").to_string() } else { names.join(", ") }
}

/// The model chat `id` asked last (its profile's name, and the model's own), or the one it asks.
fn model_of(s: &Session, id: &str) -> Option<String> {
    if let Some(trace) = s.latest_chat_trace(id).filter(|r| !r.profile.is_empty() || !r.model.is_empty()) {
        return Some(match (trace.profile.as_str(), trace.model.as_str()) {
            ("", model) => model.to_string(),
            (profile, "") => profile.to_string(),
            (profile, model) => format!("{profile} ({model})"),
        });
    }
    s.ai.assistant.chat(id).and_then(|c| s.assistant_model(c).ok()).map(|p| p.name)
}

fn said(s: &Session, st: &UiState, r: &Row) -> Said {
    let mut facts = Vec::new();
    match &r.key {
        Key::Chat(id) => {
            if let Some(model) = model_of(s, id) {
                facts.push((tl!("Model"), model));
            }
            let chat = s.ai.assistant.chat(id);
            if let Some(c) = chat {
                facts.push((tl!("Storage use"), widgets::human_size(c.size())));
            }
            let runs = chat
                .map(|c| c.runs.iter().rev().take(ACTIVITY_SHOWN).map(|run| (crate::panes::assistant::turns::step_line(run), None)).collect())
                .unwrap_or_default();
            (facts, Part::Ready(runs))
        }
        Key::Automation(name) => {
            let Some(a) = s.ai.assistant.automations().iter().find(|a| &a.name == name) else { return (facts, Part::Ready(Vec::new())) };
            facts.push((tl!("Schedule"), backstage::when_said(s, &a.when)));
            if let Some(model) = a.last.as_ref().and_then(|l| l.chat.as_deref()).and_then(|c| model_of(s, c)) {
                facts.push((tl!("Model"), model));
            }
            let runs = a.last.iter().chain(&a.history).take(ACTIVITY_SHOWN).map(|run| {
                let at = run.scheduled_for.unwrap_or(run.at);
                let when = crate::i18n::date(&dates::list_time(at, &s.clock));
                // A run that began can still fail: its chat's model.
                let failed = run.chat.as_deref().and_then(|c| super::rows::chat_failure(s, c));
                match (&run.error, failed) {
                    (Some(why), _) => (tf!("Couldn't run {when}: {why}", when = when, why = why), None),
                    (None, Some(why)) if why.is_empty() => (tl!("Failed").to_string(), Some(at)),
                    (None, Some(why)) => (tf!("Failed: {why}", why = why), Some(at)),
                    (None, None) => (tl!("Ran").to_string(), Some(at)),
                }
            });
            (facts, Part::Ready(runs.collect()))
        }
        Key::Session(id) => {
            if let Some(x) = store_session(st, *id) {
                facts.push((tl!("Acts as"), format!("{} ({})", crate::app::agent_who(x.id, &x.agent), tf!("Session {id}", id = x.id))));
            }
            // The agents' store keeps no model for a session: said, rather than left out.
            facts.push((tl!("Model"), tl!("Not known").to_string()));
            let Some(d) = st.assistant.agents.store.detail.as_ref().filter(|d| d.session == *id) else {
                return (facts, Part::Loading);
            };
            facts.push((tl!("Tasks held"), part_said(&d.tasks, |x| listed(x))));
            facts.push((tl!("Channels"), part_said(&d.channels, |x| listed(x))));
            facts.push((tl!("Storage use"), part_said(&d.storage, |&(used, most)| storage_said(used, most))));
            (facts, activity_of(d))
        }
    }
}

/// A session's events, as the store gave them.
fn activity_of(d: &Detail) -> Part<Vec<(String, Option<i64>)>> {
    match &d.activity {
        Part::Loading => Part::Loading,
        Part::Failed => Part::Failed,
        Part::Ready(events) => Part::Ready(events.iter().map(|(what, at)| (what.clone(), Some(*at))).collect()),
    }
}

/// Bytes used, of the most there may be.
fn storage_said(used: i64, most: i64) -> String {
    let size = |n: i64| widgets::human_bytes(u64::try_from(n).unwrap_or_default());
    if most > 0 { tf!("{used} of {most}", used = size(used), most = size(most)) } else { size(used) }
}

/// The session of the agents' store numbered `id`, as its list gave it.
fn store_session(st: &UiState, id: i64) -> Option<&StoreSession> {
    match &st.assistant.agents.store.sessions {
        Part::Ready(list) => list.iter().find(|x| x.id == id),
        Part::Loading | Part::Failed => None,
    }
}

/// The recent activity: a line each, newest first, with when.
fn recent(ui: &mut Ui, t: &Tokens, s: &Session, activity: Part<Vec<(String, Option<i64>)>>) {
    let lines = match activity {
        Part::Loading => {
            ui.spinner();
            return;
        }
        Part::Failed => {
            ui.label(RichText::new(tl!("Not known")).color(t.dim));
            return;
        }
        Part::Ready(lines) => lines,
    };
    if lines.is_empty() {
        ui.label(RichText::new(tl!("Nothing yet")).color(t.dim));
    }
    for (what, at) in lines {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(what).font(theme::regular(BODY)).color(t.text));
            if let Some(at) = at {
                let when = crate::i18n::date(&dates::list_time(at, &s.clock));
                ui.label(RichText::new(when).font(theme::regular(CAPTION)).color(t.dim));
            }
        });
    }
}

/// Ending session `id`, asked first: what it does, then Cancel and End session in red, in the
/// system's order.
fn ask_to_end(st: &mut UiState, ui: &mut Ui, id: i64) {
    let t = st.tokens;
    ui.add(
        egui::Label::new(
            RichText::new(tl!("This session will end: the tasks it holds are given back, those it offered that no one claimed are withdrawn, it leaves its conversations and channels, and its agent can't use it any more.")).color(t.text),
        )
        .wrap(),
    );
    ui.add_space(GAP_S);
    let (mut cancel, mut end) = (false, false);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = GAP_S;
        // The system's order: on Windows the main button first, elsewhere Cancel first.
        let mut red = |ui: &mut Ui| end = widgets::dialog_button(ui, widgets::ButtonKind::Danger, "End session", &t, true).clicked();
        if crate::dialogs::MAIN_FIRST {
            red(ui);
        }
        cancel = widgets::secondary_button(ui, "Cancel", &t, true).clicked();
        if !crate::dialogs::MAIN_FIRST {
            red(ui);
        }
    });
    if cancel || end {
        st.assistant.agents.ending = None;
    }
    if end {
        st.assistant.agents.store.end(id);
    }
}

/// What can be done to agent `r`: Open, and Pause or Resume, Try again and End session… where
/// each can be done today. Ending a session asks first.
fn actions(s: &Session, st: &mut UiState, ui: &mut Ui, r: &Row, acts: &mut Vec<Action>) {
    let t = st.tokens;
    if let Key::Session(id) = r.key
        && st.assistant.agents.ending == Some(id)
    {
        ask_to_end(st, ui, id);
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(GAP_S, GAP_S);
        // A locked chat doesn't open: its row says why.
        if !r.locked && widgets::primary_button(ui, "Open", &t, true).clicked() {
            open(s, st, r, acts);
        }
        match &r.key {
            Key::Automation(name) => {
                let off = s.ai.assistant.automations().iter().any(|a| &a.name == name && a.off);
                let turn = widgets::secondary_button(ui, if off { "Resume" } else { "Pause" }, &t, true);
                if turn.clicked() {
                    acts.push(Action::Run("automation.turn", json!({"name": name, "on": off})));
                }
                if r.state == State::Failed && widgets::secondary_button(ui, "Try again", &t, true).clicked() {
                    acts.push(Action::Run("automation.run", json!({"name": name})));
                }
            }
            Key::Chat(id) => {
                let again = s.ai.assistant.chat(id).is_some_and(|c| c.can_ask_again());
                if r.state == State::Failed && again && widgets::secondary_button(ui, "Try again", &t, true).clicked() {
                    acts.push(Action::Run("assistant.retry", json!({"chat": id})));
                }
            }
            Key::Session(id) => {
                let ended = store_session(st, *id).is_none_or(|x| x.ended.is_some());
                if !ended && widgets::secondary_button(ui, "End session…", &t, true).clicked() {
                    st.assistant.agents.ending = Some(*id);
                }
            }
        }
    });
    if let Key::Session(id) = r.key
        && st.assistant.agents.store.end_failed == Some(id)
    {
        ui.add_space(GAP_S);
        ui.label(RichText::new(tl!("The session couldn't be ended")).font(theme::regular(CAPTION)).color(t.danger));
    }
}

/// Open agent `r`: a chat in the assistant's Chat view (an automation's, its last run's; one
/// that never ran, or whose chat is locked, the automations' settings), a session of the store at
/// its page in File › Info. A locked chat doesn't open.
pub(super) fn open(s: &Session, st: &mut UiState, r: &Row, acts: &mut Vec<Action>) {
    let locked = |chat: &str| s.ai.assistant.heads().any(|h| h.id == chat && h.locked);
    match &r.key {
        Key::Chat(id) if !r.locked => acts.push(Action::OpenChat(id.clone())),
        Key::Chat(_) => {}
        Key::Automation(name) => {
            let chat =
                s.ai.assistant.automations().iter().find(|a| &a.name == name).and_then(|a| a.last.as_ref()?.chat.clone()).filter(|c| !locked(c));
            acts.push(match chat {
                Some(chat) => Action::OpenChat(chat),
                None => Action::Backstage(backstage::Page::Ai(mailcraft_engine::AiSection::Automations)),
            });
        }
        Key::Session(id) => {
            let page = store_session(st, *id).map(|x| (x.id, format!("#{} {} {}", x.id, x.agent, x.run).trim().to_string(), x.ended.is_some()));
            super::session_page(st, page.unwrap_or_else(|| (*id, format!("#{id}"), false)));
            acts.push(Action::Backstage(backstage::Page::Info));
        }
    }
}
