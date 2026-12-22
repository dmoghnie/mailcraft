//! An outside client picked, in place of the list (on the board, its box expanded): its
//! sessions of the agents' store, and of the one shown (its newest at work, until another is
//! picked) what it acts as, the tasks it holds, its channels, its storage use and its recent
//! activity; and what can be done to it. Open shows its session's page in File › Info; End
//! session… ends it, asked first in red (it can't be undone, issue 137's way).

use egui::{RichText, Ui};
use mailcraft_engine::Session;
use mailcraft_engine::model::dates;

use super::Row;
use super::rows::session_state;
use super::store::{Detail, Part, StoreSession};
use crate::sizes::{BODY, CAPTION, GAP_M, GAP_S, SUBTITLE};
use crate::theme::{self, Tokens};
use crate::{Action, UiState, backstage, widgets};

/// The rows of facts (label, value) for a session, and its recent activity, newest first: what
/// it was and when.
type Said = (Vec<(&'static str, String)>, Part<Vec<(String, Option<i64>)>>);

/// The session of client `r` whose details are shown: the one the person picked among its
/// sessions, else its newest at work.
fn shown_of<'a>(st: &UiState, r: &'a Row) -> Option<&'a StoreSession> {
    let sessions = r.sessions();
    st.assistant.agents.session.and_then(|id| sessions.iter().find(|x| x.id == id)).or_else(|| sessions.first())
}

/// How session `x` stands, in words: ended, or as its client's box would say it.
fn state_said(s: &Session, st: &UiState, x: &StoreSession) -> &'static str {
    if x.ended.is_some() {
        return tl!("Ended");
    }
    let asking: Vec<i64> = st.agents.asks.iter().filter_map(|a| a.params["session"].as_i64()).collect();
    session_state(s, x, &asking).label()
}

pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, r: &Row, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let Some(x) = shown_of(st, r).cloned() else { return };
    egui::ScrollArea::vertical().id_salt("assistant-agent-detail").auto_shrink(false).show(ui, |ui| {
        ui.add(egui::Label::new(RichText::new(&r.name).font(theme::semibold(SUBTITLE)).color(t.text)).wrap());
        ui.label(RichText::new(format!("{} · {}", tl!("Connected agent"), r.state.label())).font(theme::regular(CAPTION)).color(t.dim));
        ui.label(RichText::new(r.counts()).font(theme::regular(CAPTION)).color(t.dim));
        // Its sessions, where it has several: the one picked is the one shown under them.
        if r.sessions().len() > 1 {
            ui.add_space(GAP_S);
            for other in r.sessions() {
                let run = other.run.trim();
                let label = [tf!("Session {id}", id = other.id), run.to_string(), state_said(s, st, other).to_string()];
                let label = label.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
                let row =
                    ui.push_id(("assistant-agent-session", other.id), |ui| ui.add(egui::Button::selectable(other.id == x.id, label).truncate()));
                if row.inner.clicked() {
                    st.assistant.agents.session = Some(other.id);
                    st.assistant.agents.ending = None;
                }
            }
        }
        let (facts, activity) = said(st, &x);
        let run = x.run.trim();
        if !run.is_empty() {
            ui.add_space(GAP_S);
            ui.add(egui::Label::new(RichText::new(run).font(theme::regular(BODY)).color(t.text)).wrap());
        }
        ui.add_space(GAP_M);
        actions(st, ui, &x, acts);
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

fn said(st: &UiState, x: &StoreSession) -> Said {
    let mut facts = vec![(tl!("Acts as"), format!("{} ({})", crate::app::agent_who(x.id, &x.agent), tf!("Session {id}", id = x.id)))];
    // The agents' store keeps no model for a session: said, rather than left out.
    facts.push((tl!("Model"), tl!("Not known").to_string()));
    let Some(d) = st.assistant.agents.store.detail.as_ref().filter(|d| d.session == x.id) else {
        return (facts, Part::Loading);
    };
    facts.push((tl!("Tasks held"), part_said(&d.tasks, |x| listed(x))));
    facts.push((tl!("Channels"), part_said(&d.channels, |x| listed(x))));
    facts.push((tl!("Storage use"), part_said(&d.storage, |&(used, most)| storage_said(used, most))));
    (facts, activity_of(d))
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

/// What can be done to session `x`: Open, and End session… while it's at work.
/// Ending it asks first.
fn actions(st: &mut UiState, ui: &mut Ui, x: &StoreSession, acts: &mut Vec<Action>) {
    let t = st.tokens;
    if st.assistant.agents.ending == Some(x.id) {
        ask_to_end(st, ui, x.id);
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(GAP_S, GAP_S);
        if widgets::primary_button(ui, "Open", &t, true).clicked() {
            open(st, x, acts);
        }
        if x.ended.is_none() && widgets::secondary_button(ui, "End session…", &t, true).clicked() {
            st.assistant.agents.ending = Some(x.id);
        }
    });
    if st.assistant.agents.store.end_failed == Some(x.id) {
        ui.add_space(GAP_S);
        ui.label(RichText::new(tl!("The session couldn't be ended")).font(theme::regular(CAPTION)).color(t.danger));
    }
}

/// Open session `x`: its page in File › Info.
fn open(st: &mut UiState, x: &StoreSession, acts: &mut Vec<Action>) {
    let title = format!("#{} {} {}", x.id, x.agent, x.run).trim().to_string();
    super::session_page(st, (x.id, title, x.ended.is_some()));
    acts.push(Action::Backstage(backstage::Page::Info));
}
