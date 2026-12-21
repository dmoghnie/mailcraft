//! What a box on the board says of its agent beyond its row, from what the window already
//! holds: when a schedule runs it next, the last step of its chat's trail where its row says
//! nothing of what it's doing, how many decisions wait for the person (the review inbox's, or a
//! session's asks), the model it asks and where, what its replies cost today, the channels a
//! session of the agents' store is in (where they were read), and its helpers. Nothing here asks
//! anything.

use std::collections::HashMap;

use mailcraft_engine::Session;
use mailcraft_engine::model::dates;

use super::super::{Key, Row, State};
use crate::UiState;
use crate::panes::assistant::{turns, where_it_is};

/// A box's facts.
pub(super) struct Facts<'a> {
    /// Its kind and state, and when its schedule runs it next.
    pub state: String,
    /// What it's doing now (empty: nothing to say).
    pub doing: String,
    /// The decisions waiting for the person.
    pub waiting: usize,
    /// The model it asks, and where that runs.
    pub model: Option<String>,
    /// What its replies cost today, in millionths, where its model's prices are known.
    pub cost: Option<u64>,
    /// The channels it's in, where that's known.
    pub channels: Vec<String>,
    /// The helpers its chats started.
    pub helpers: Vec<&'a Row>,
}

/// The chats agent `r` works in: a chat's own, an automation's runs' (its last first).
pub(super) fn chats_of(s: &Session, r: &Row) -> Vec<String> {
    match &r.key {
        Key::Chat(id) => vec![id.clone()],
        Key::Automation(name) => {
            s.ai.assistant
                .automations()
                .iter()
                .find(|a| &a.name == name)
                .map(|a| a.last.iter().chain(&a.history).filter_map(|run| run.chat.clone()).collect())
                .unwrap_or_default()
        }
        Key::Session(_) => Vec::new(),
    }
}

/// The helpers of `rows` that have a box to be in: each one's parent chat's box, by the key of
/// its row (a chat's own, else the automation that ran it).
pub(super) fn homes(s: &Session, rows: &[Row]) -> HashMap<Key, Key> {
    let mut chat_of: HashMap<String, Key> = HashMap::new();
    for r in rows.iter().filter(|r| r.parent.is_none()) {
        for chat in chats_of(s, r) {
            chat_of.entry(chat).or_insert_with(|| r.key.clone());
        }
    }
    rows.iter().filter_map(|r| Some((r.key.clone(), chat_of.get(r.parent.as_deref()?)?.clone()))).collect()
}

pub(super) fn of<'a>(s: &Session, st: &UiState, r: &Row, rows: &'a [Row], homes: &HashMap<Key, Key>, costs: &HashMap<&str, u64>) -> Facts<'a> {
    let chats = chats_of(s, r);
    let helpers: Vec<&Row> = rows.iter().filter(|h| homes.get(&h.key) == Some(&r.key)).collect();
    let main = chats.first().map(String::as_str);
    let doing = if r.doing.is_empty() { main.and_then(|c| last_step(s, c)).unwrap_or_default() } else { r.doing.clone() };
    let helper_chats = helpers.iter().filter_map(|h| match &h.key {
        Key::Chat(id) => Some(id.as_str()),
        _ => None,
    });
    let priced: Vec<u64> = chats.iter().map(String::as_str).chain(helper_chats).filter_map(|c| costs.get(c).copied()).collect();
    let cost = (!priced.is_empty()).then(|| priced.iter().fold(0u64, |sum, c| sum.saturating_add(*c)));
    Facts {
        state: state_said(s, r),
        doing,
        waiting: waiting(s, st, r, &chats),
        model: main.and_then(|c| model_of(s, c)),
        cost,
        channels: channels(st, r),
        helpers,
    }
}

/// Its kind and state; and when an automation not at work now runs next.
fn state_said(s: &Session, r: &Row) -> String {
    let said = format!("{} · {}", r.kind.one(), r.state.label());
    let Key::Automation(name) = &r.key else { return said };
    let next = s.ai.assistant.automations().iter().find(|a| &a.name == name).and_then(|a| s.automation_next_run(a));
    match next {
        Some(at) if !matches!(r.state, State::NeedsYou | State::Running) => {
            let when = crate::i18n::date(&dates::when_text(at, &s.clock));
            format!("{said} · {}", tf!("Next run {when}", when = when))
        }
        _ => said,
    }
}

/// The last step of chat `chat`'s trail: its last tool's line, read or as its record says it.
fn last_step(s: &Session, chat: &str) -> Option<String> {
    if let Some(run) = s.ai.assistant.chat(chat).and_then(|c| c.runs.last()) {
        let line = turns::run_line(run);
        return Some(if line.trim().is_empty() { turns::tool_title(&run.tool).to_string() } else { line });
    }
    s.latest_chat_trace(chat)?.tools.last().map(|t| turns::tool_title(&t.tool).to_string())
}

/// The decisions waiting for the person: the changes the review inbox lists from its chats (an
/// automation's: from any of its runs), one not read yet counted as it says, or a session's
/// commands waiting in the asking window.
fn waiting(s: &Session, st: &UiState, r: &Row, chats: &[String]) -> usize {
    let items = &st.assistant.review.items;
    match &r.key {
        Key::Session(id) => st.agents.asks.iter().filter(|a| a.params["session"].as_i64() == Some(*id)).count(),
        Key::Automation(name) => items.iter().filter(|i| i.automation.as_deref() == Some(name.as_str()) || chats.contains(&i.chat)).count(),
        Key::Chat(id) => {
            let listed = items.iter().filter(|i| &i.chat == id).count();
            let read = s.ai.assistant.chat(id).map_or(0, |c| c.runs.iter().filter(|run| run.state == mailcraft_engine::RunState::Proposed).count());
            listed.max(read)
        }
    }
}

/// The model chat `chat` asked last (its profile, and where that runs), or the one it asks.
fn model_of(s: &Session, chat: &str) -> Option<String> {
    let said = |p: &mailcraft_engine::AiProfile| format!("{} · {}", p.name, where_it_is(p));
    if let Some(trace) = s.latest_chat_trace(chat).filter(|t| !t.profile.is_empty() || !t.model.is_empty()) {
        return Some(match s.prefs.ai.profiles.iter().find(|p| p.name == trace.profile) {
            Some(p) => said(p),
            None if trace.profile.is_empty() => trace.model.clone(),
            None => trace.profile.clone(),
        });
    }
    s.ai.assistant.chat(chat).and_then(|c| s.assistant_model(c).ok()).map(|p| said(&p))
}

/// The channels a session of the agents' store is in, where its details read them (the rest
/// aren't in channels yet: issues #218, #219).
fn channels(st: &UiState, r: &Row) -> Vec<String> {
    let Key::Session(id) = r.key else { return Vec::new() };
    st.assistant.agents.board.channels.get(&id).cloned().unwrap_or_default()
}
