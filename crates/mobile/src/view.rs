//! What the shells draw: one [`ViewModel`] for the whole app, in JSON.
//!
//! The lists are the engine's own answers (`account.list`, `list.messages`, `message.read`), cut
//! to the fields a phone shows, so the shells read the same names the CLI prints.

use super::*;
use serde::Serialize;

/// The screen showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Screen {
    #[default]
    Folders,
    Messages,
    Message,
    Compose,
    AddAccount,
    Chats,
    Chat,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewModel {
    pub screen: Screen,
    pub chats: Vec<Value>,
    pub assistant: Option<Value>,
    pub previous_chats: bool,
    pub next_chats: bool,
    pub transcript: Option<super::chats::Transcript>,
    /// False until the cache has opened.
    pub ready: bool,
    /// The drawer: each account and its folders.
    pub accounts: Vec<drawer::AccountView>,
    /// The list's heading: the folder's name, or the search.
    pub title: String,
    pub messages: Vec<Value>,
    /// How many the folder has in all (more than `messages` when there's more to load).
    pub total: u64,
    /// The message open, as `message.read` answers (`from`, `to`, `subject`, `text`, …).
    pub message: Option<Value>,
    pub compose: Option<ComposeView>,
    pub searching: Option<String>,
    /// An add-account lookup or sign-in check under way.
    pub adding: bool,
    /// Which: `lookingUp` (the servers) or `checking` (the sign-in).
    pub adding_step: Option<String>,
    /// The servers refused the sign-in: Add anyway is offered.
    pub can_add_anyway: bool,
    /// What went wrong last, or what the engine said (a sync that failed, a message held).
    pub notice: Option<String>,
    /// The message last sent, on its way: sending, held for Undo, sent, in the Outbox, refused.
    pub outgoing: Option<sending::Outgoing>,
    /// Who a message can be sent as: each account's address and its others.
    pub senders: Vec<sending::Sender>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeView {
    /// Which message is being written: a shell keeps what's typed while it stays the same.
    pub id: u64,
    /// The account it goes from.
    pub account: String,
    /// The address it goes from: the account's own unless another of its addresses was chosen.
    pub address: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub body: String,
    pub sending: bool,
    pub error: Option<String>,
}

/// The fields of a row a phone shows; the rest of `list.messages`' answer stays behind.
const ROW: &[&str] = &["key", "from", "subject", "preview", "date", "unread", "flagged", "attachments"];

pub(crate) fn view(model: &Model) -> ViewModel {
    let Some(s) = model.session.as_deref() else { return ViewModel::default() };
    let accounts = drawer::accounts(model);
    let messages = model.list.get("messages").and_then(Value::as_array).map(|m| m.iter().map(row).collect()).unwrap_or_default();
    let compose = s.compose.as_ref().map(|c| ComposeView {
        id: c.id,
        account: c.account.clone(),
        address: if c.from.is_empty() { s.account(&c.account).map(|a| a.config.email.clone()).unwrap_or_default() } else { c.from.clone() },
        from: c.from.clone(),
        to: c.to.clone(),
        cc: c.cc.clone(),
        subject: c.subject.clone(),
        body: c.body.clone(),
        sending: c.sending,
        error: c.error.clone(),
    });
    // The engine's own last word, when it was an error and nothing of the app's is showing.
    let engine = s.notices.last().filter(|n| n.error && n.at >= s.clock.now.saturating_sub(60)).map(|n| n.text.clone());
    // A refused message is said by `outgoing` already (with the engine's reason): not twice.
    let engine = engine.filter(|_| !model.outgoing.as_ref().is_some_and(|o| o.stage == sending::Stage::Failed));
    ViewModel {
        screen: if model.place.screen == Screen::Compose && compose.is_none() { Screen::Folders } else { model.place.screen },
        chats: model.chats.rows.clone(),
        assistant: matches!(model.place.screen, Screen::Chats | Screen::Chat).then(|| assistant::options(model, s)),
        previous_chats: !model.chats.before.is_empty(),
        next_chats: model.chats.next.is_some(),
        transcript: model
            .chats
            .selected
            .as_deref()
            .and_then(|id| s.ai.assistant.chat(id))
            .map(|c| super::chats::Transcript::of(s, c, model.chats.turn_end)),
        ready: true,
        accounts,
        title: model.query.clone().map(|q| format!("Search: {q}")).unwrap_or_else(|| title(model)),
        messages,
        total: model.list.get("total").and_then(Value::as_u64).unwrap_or(0),
        message: model.reading.is_object().then(|| model.reading.clone()),
        compose,
        searching: model.query.clone(),
        adding: model.adding.step().is_some(),
        adding_step: model.adding.step().map(str::to_string),
        can_add_anyway: model.adding.refused(),
        notice: model.problem.clone().or(engine),
        outgoing: model.outgoing.clone(),
        senders: sending::senders(s),
    }
}

fn title(model: &Model) -> String {
    if let Some(v) = model.list.get("view").and_then(Value::as_str) {
        return v.to_string();
    }
    match &model.place.folder {
        Some((_, path)) => path.clone(),
        None => "Inbox".into(),
    }
}

fn row(m: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for k in ROW {
        if let Some(v) = m.get(*k) {
            out.insert((*k).to_string(), v.clone());
        }
    }
    let from = m.get("from").and_then(Value::as_str).unwrap_or_default();
    out.insert("avatar".into(), serde_json::to_value(avatar::of(from, "")).unwrap_or(Value::Null));
    Value::Object(out)
}
