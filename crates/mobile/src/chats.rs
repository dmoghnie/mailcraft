//! Phone navigation through the assistant's local history uses the desktop engine's cursors.
use super::*;
use serde::Serialize;

#[derive(Default)]
pub(crate) struct History {
    pub previous: Option<Place>,
    query: String,
    cursor: Option<Value>,
    pub before: Vec<Option<Value>>,
    pub next: Option<Value>,
    pub rows: Vec<Value>,
    pub scripts: Vec<Value>,
    pub selected: Option<String>,
    pub turn_end: Option<usize>,
}

pub(crate) fn open(model: &mut Model, query: String) {
    let previous = model.chats.previous.take().unwrap_or_else(|| model.place.clone());
    model.chats = History { previous: Some(previous), query, ..Default::default() };
    model.place.screen = Screen::Chats;
    assistant::refresh_scripts(model);
    refresh(model);
}

pub(crate) fn refresh(model: &mut Model) {
    let params = json!({"query":model.chats.query,"cursor":model.chats.cursor,"limit":20});
    if let Some(page) = run(model, "assistant.chats", params) {
        model.chats.rows = page["chats"].as_array().cloned().unwrap_or_default();
        model.chats.next = page.get("nextCursor").filter(|v| !v.is_null()).cloned();
    }
}

pub(crate) fn page(model: &mut Model, forward: bool) {
    if model.place.screen == Screen::Chat {
        let Some(chat) = model.chats.selected.as_deref().and_then(|id| model.session.as_ref()?.ai.assistant.chat(id)) else { return };
        let total = chat.turns.len();
        let end = model.chats.turn_end.unwrap_or(total).min(total);
        if forward {
            let next = end.saturating_add(TURNS);
            model.chats.turn_end = (next < total).then_some(next);
        } else if end > TURNS {
            model.chats.turn_end = Some(end - TURNS);
        }
        return;
    }
    if model.place.screen != Screen::Chats {
        return;
    }
    if forward {
        let Some(next) = model.chats.next.take() else { return };
        model.chats.before.push(model.chats.cursor.replace(next));
    } else {
        let Some(cursor) = model.chats.before.pop() else { return };
        model.chats.cursor = cursor;
    }
    refresh(model);
}

pub(crate) fn transcript(model: &mut Model, id: String) {
    if model.place.screen != Screen::Chats {
        return;
    }
    if model.session.as_deref_mut().and_then(|s| s.assistant_shown(&id)).is_some() {
        model.chats.selected = Some(id);
        model.chats.turn_end = None;
        model.place.screen = Screen::Chat;
    } else {
        model.problem = Some("This chat is unavailable".into());
    }
}

/// Only the conversation text crosses the UI bridge. Tool payloads can contain whole messages.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Transcript {
    pub id: String,
    pub browsers: Vec<BrowserLink>,
    pub older: bool,
    pub newer: bool,
    pub title: String,
    pub turns: Vec<Turn>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BrowserLink {
    pub run: u64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Turn {
    pub user: bool,
    pub text: String,
}

const TURNS: usize = 20;

impl Transcript {
    pub(super) fn of(session: &Session, chat: &mailcraft_engine::Chat, end: Option<usize>) -> Self {
        let end = end.unwrap_or(chat.turns.len()).min(chat.turns.len());
        let start = end.saturating_sub(TURNS);
        let turns = chat
            .turns
            .get(start..end)
            .unwrap_or_default()
            .iter()
            .filter(|t| !t.turn.text.is_empty())
            .map(|t| Turn { user: t.turn.role == mailcraft_engine::model::AiRole::User, text: t.turn.text.clone() })
            .collect();
        let browsers = session.chat_browser_runs(&chat.id).into_iter().map(|(run, name)| BrowserLink { run, name }).collect();
        Self { id: chat.id.clone(), browsers, title: chat.title.clone(), turns, older: start > 0, newer: end < chat.turns.len() }
    }
}
