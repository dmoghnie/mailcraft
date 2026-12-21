//! What the Agents view lists: every chat with MailCraft's AI, each automation, and the agents'
//! store's sessions (a kept script's, or an agent's connected over MCP), each with its name, what
//! it's doing now, its kind, its state and when it last did something. A chat's state is the
//! conversations' switcher's reading of it (`switcher::Standing`), not one of its own. Made again
//! each frame from what the window holds; nothing here asks anything.

use std::collections::HashSet;

use mailcraft_engine::{Automation, AutomationOrigin, ChatHead, Session};

use super::super::switcher::{self, Standing};
use super::store::StoreSession;

/// The agent name a kept script's session goes by in the agents' store (its run: the script's
/// name), as the desktop app makes it.
const SCRIPT_AGENT: &str = "script";
/// How long after its last activity a session of the store still counts as running, in seconds.
const RUNNING_FOR: i64 = 120;

/// What an agent is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Chat,
    Automation,
    /// A chat an open loop woke the agent in.
    Loop,
    /// A helper the assistant asked (`delegate`): on the board, under the chat that started it.
    Helper,
    /// A kept script acting in the agents' store.
    Script,
    /// An agent connected over MCP, acting in the agents' store.
    Connected,
}

impl Kind {
    /// One of them, in words.
    pub(crate) fn one(self) -> &'static str {
        match self {
            Kind::Chat => tl!("Chat"),
            Kind::Automation => tl!("Automation"),
            Kind::Loop => tl!("Open loop"),
            Kind::Helper => tl!("Helper"),
            Kind::Script => tl!("Kept script"),
            Kind::Connected => tl!("Connected agent"),
        }
    }
}

/// Where an agent is, in the order the list puts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum State {
    /// A change waits for the person's approval, or a page for them to finish on.
    NeedsYou,
    Running,
    Failed,
    Idle,
    Done,
}

impl State {
    /// The filters over the list, in order.
    pub(crate) const ALL: [State; 5] = [State::NeedsYou, State::Running, State::Idle, State::Done, State::Failed];

    pub(crate) fn label(self) -> &'static str {
        match self {
            State::NeedsYou => tl!("Needs you"),
            State::Running => tl!("Running"),
            State::Idle => tl!("Idle"),
            State::Done => tl!("Done"),
            State::Failed => tl!("Failed"),
        }
    }

    /// A chat's state, from how the switcher says it stands.
    fn of(standing: Standing) -> State {
        match standing {
            Standing::Approval | Standing::Handoff => State::NeedsYou,
            Standing::Running => State::Running,
            Standing::Failed => State::Failed,
            Standing::Completed => State::Done,
            Standing::Stopped | Standing::NotFinished | Standing::Quiet => State::Idle,
        }
    }
}

/// Which agent a row is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Chat(String),
    Automation(String),
    Session(i64),
}

/// An agent as listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub key: Key,
    pub name: String,
    /// What it's doing now, in a line (empty: nothing to say).
    pub doing: String,
    pub kind: Kind,
    pub state: State,
    /// When it last did something (Unix seconds).
    pub when: i64,
    /// A chat sealed with a key this computer's keychain hasn't (gap 41): its name and dates
    /// can't be read here, and it doesn't open.
    pub locked: bool,
    /// A helper's: the chat that started it, by id.
    pub parent: Option<String>,
}

/// Every agent, those needing the person first, then those running, the newest first in each.
/// `store`: the agents' store's sessions, where there's one; `asking`: the sessions whose
/// requests wait in the asking window.
pub(crate) fn gather(s: &Session, store: &[StoreSession], asking: &[i64]) -> Vec<Row> {
    let handoffs: HashSet<&str> = s.browser_handoff_chats().collect();
    let automations = s.ai.assistant.automations();
    // An automation's last run is its own row's: its chat isn't listed again.
    let last_runs: HashSet<&str> = automations.iter().filter_map(|a| a.last.as_ref()?.chat.as_deref()).collect();
    let chats = s.ai.assistant.heads().filter(|h| !last_runs.contains(h.id.as_str())).map(|h| chat_row(s, h, &handoffs));
    let autos = automations.iter().map(|a| automation_row(s, a, &handoffs));
    let sessions = store.iter().map(|x| session_row(s, x, asking));
    let mut rows: Vec<Row> = chats.chain(autos).chain(sessions).collect();
    rows.sort_by(|a, b| a.state.cmp(&b.state).then(b.when.cmp(&a.when)));
    rows
}

/// How chat `head` stands, as the switcher says it.
fn standing(s: &Session, head: &ChatHead, handoffs: &HashSet<&str>) -> Standing {
    Standing::of(s, head, handoffs.contains(head.id.as_str()))
}

/// What a chat standing as `standing` asks, is doing or failed of, in a line: the switcher's
/// words for it, else how it stands where that says something the state doesn't.
fn doing(s: &Session, head: &ChatHead, standing: Standing) -> String {
    let said = switcher::said_of(s, head, standing).map(|(said, _)| said);
    let state = State::of(standing);
    let standing_said = || matches!(state, State::NeedsYou | State::Running).then(|| standing.said()).flatten().map(str::to_string);
    said.or_else(standing_said).unwrap_or_default()
}

/// Why chat `chat`'s model failed (empty: it didn't say), where it did.
pub(super) fn chat_failure(s: &Session, chat: &str) -> Option<String> {
    let head = s.ai.assistant.heads().find(|h| h.id == chat)?;
    let handoffs: HashSet<&str> = s.browser_handoff_chats().collect();
    let standing = standing(s, head, &handoffs);
    (standing == Standing::Failed).then(|| doing(s, head, standing))
}

/// The chats whose model failed, an automation's last run's among them: their reason is in their
/// transcripts, which the window may not have read yet.
pub(super) fn failed_chats(s: &Session) -> Vec<String> {
    let handoffs: HashSet<&str> = s.browser_handoff_chats().collect();
    s.ai.assistant.heads().filter(|h| standing(s, h, &handoffs) == Standing::Failed).map(|h| h.id.clone()).collect()
}

fn chat_row(s: &Session, head: &ChatHead, handoffs: &HashSet<&str>) -> Row {
    let standing = standing(s, head, handoffs);
    let name = switcher::chat_name(head);
    // A locked one: why it can't be read, in place of what it's doing.
    let doing = if head.locked { switcher::locked_why().to_string() } else { doing(s, head, standing) };
    let kind = match (&head.parent, head.automation_origin) {
        (Some(_), _) => Kind::Helper,
        (None, Some(AutomationOrigin::Loop)) => Kind::Loop,
        (None, _) => Kind::Chat,
    };
    let (key, state, when, locked, parent) = (Key::Chat(head.id.clone()), State::of(standing), head.updated, head.locked, head.parent.clone());
    Row { key, name, doing, kind, state, when, locked, parent }
}

/// The first line of `text`, as a row shows it.
fn first_line(text: &str) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().to_string()
}

fn automation_row(s: &Session, a: &Automation, handoffs: &HashSet<&str>) -> Row {
    let last = a.last.as_ref();
    let head = last.and_then(|r| r.chat.as_deref()).and_then(|c| s.ai.assistant.heads().find(|h| h.id == c));
    let standing = head.map(|h| standing(s, h, handoffs));
    let state = match (last, standing) {
        // Its run couldn't begin.
        (Some(r), None) if r.error.is_some() => State::Failed,
        // An automation that answered waits for its next time.
        (_, Some(x)) if State::of(x) == State::Done => State::Idle,
        (_, Some(x)) => State::of(x),
        _ => State::Idle,
    };
    let said = match (head, standing) {
        (Some(h), Some(x)) => doing(s, h, x),
        _ => String::new(),
    };
    let doing = match state {
        // Why it couldn't begin, or why its chat's model failed.
        State::Failed => last.and_then(|r| r.error.as_deref()).map(first_line).unwrap_or(said),
        State::NeedsYou | State::Running => said,
        State::Idle | State::Done if a.off => tl!("Paused").to_string(),
        State::Idle | State::Done => crate::backstage::when_said(s, &a.when),
    };
    let when = last.map_or(a.after, |r| r.at);
    Row { key: Key::Automation(a.name.clone()), name: a.name.clone(), doing, kind: Kind::Automation, state, when, locked: false, parent: None }
}

fn session_row(s: &Session, x: &StoreSession, asking: &[i64]) -> Row {
    let script = x.agent == SCRIPT_AGENT;
    let state = if x.ended.is_some() {
        State::Done
    } else if asking.contains(&x.id) {
        State::NeedsYou
    } else if s.clock.now.saturating_sub(x.at) < RUNNING_FOR {
        State::Running
    } else {
        State::Idle
    };
    let doing = match state {
        State::Done => tl!("Ended").to_string(),
        State::NeedsYou => tl!("Waiting for your approval").to_string(),
        State::Running if script => tl!("Working in agent storage").to_string(),
        // An idle script's name is its run's: nothing more to say of it.
        _ if script => String::new(),
        _ => x.run.trim().to_string(),
    };
    let (name, kind) = if script && !x.run.trim().is_empty() {
        (x.run.trim().to_string(), Kind::Script)
    } else {
        (crate::app::agent_who(x.id, &x.agent), if script { Kind::Script } else { Kind::Connected })
    };
    Row { key: Key::Session(x.id), name, doing, kind, state, when: x.ended.unwrap_or(x.at), locked: false, parent: None }
}
