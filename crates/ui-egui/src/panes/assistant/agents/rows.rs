//! What the Agents view lists: MailCraft's own agents (issue #236), each a blueprint with the
//! chats that are it in operation inside it, the Assistant first; then the outside agents
//! connected over MCP, one for each client's name, with that client's sessions of the agents'
//! store inside it. A chat is never listed as an agent, and neither is a kept script's session
//! of the store (a script's storage, not an agent: File › Info lists those).
//!
//! An agent's state and counts are the engine's reading (`Session::agent_boxes`); what one of
//! its chats is doing is the conversations' switcher's (`switcher::Standing`). Made again each
//! frame from what the window holds; nothing here asks anything.

use std::collections::HashSet;

use mailcraft_engine::{AgentBox, AgentState, ChatHead, InstanceStanding, Session};

use super::super::switcher::{self, Standing};
use super::store::StoreSession;

/// The agent name a kept script's session goes by in the agents' store (its run: the script's
/// name), as the desktop app makes it.
const SCRIPT_AGENT: &str = "script";
/// How long after its last activity a session of the store still counts as running, in seconds.
const RUNNING_FOR: i64 = 120;

/// Where an agent is, in the order the list puts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum State {
    /// A change waits for the person's approval, or a page for them to finish on.
    NeedsYou,
    Working,
    Failed,
    Idle,
    Paused,
}

impl State {
    /// The filters over the list, in order.
    pub(crate) const ALL: [State; 5] = [State::NeedsYou, State::Working, State::Idle, State::Paused, State::Failed];

    pub(crate) fn label(self) -> &'static str {
        match self {
            State::NeedsYou => tl!("Needs you"),
            State::Working => tl!("Working"),
            State::Idle => tl!("Idle"),
            State::Paused => tl!("Paused"),
            State::Failed => tl!("Failed"),
        }
    }

    /// An agent's state, as the engine reads it.
    fn of(state: AgentState) -> State {
        match state {
            AgentState::NeedsYou => State::NeedsYou,
            AgentState::Working => State::Working,
            AgentState::Failed => State::Failed,
            AgentState::Idle => State::Idle,
            AgentState::Paused => State::Paused,
        }
    }
}

/// Which agent a row is: one of MailCraft's own, by id, or an outside client, by the name it
/// gave.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Agent(String),
    Client(String),
}

/// What a row holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// One of MailCraft's own agents, as the engine reads it.
    Agent(Box<AgentBox>),
    /// An outside client's sessions of the agents' store, the newest first.
    Client(Vec<StoreSession>),
}

/// An agent as listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub key: Key,
    pub name: String,
    /// What it's doing now, what it asks or why it failed, in a line (empty: nothing to say).
    pub doing: String,
    pub state: State,
    /// When it last did something (Unix seconds).
    pub when: i64,
    pub what: What,
}

impl Row {
    /// One of MailCraft's own agents: what the engine reads of it.
    pub(crate) fn agent(&self) -> Option<&AgentBox> {
        match &self.what {
            What::Agent(b) => Some(b),
            What::Client(_) => None,
        }
    }

    /// An outside client's sessions.
    pub(crate) fn sessions(&self) -> &[StoreSession] {
        match &self.what {
            What::Client(sessions) => sessions,
            What::Agent(_) => &[],
        }
    }

    /// Its instances, in a line: an agent's conversations by how each stands, a client's
    /// sessions at work and ended.
    pub(crate) fn counts(&self) -> String {
        let n = |n: usize| crate::i18n::number(u64::try_from(n).unwrap_or(u64::MAX));
        match &self.what {
            What::Agent(b) => {
                tf!("{running} running · {waiting} waiting · {done} done", running = n(b.running), waiting = n(b.waiting), done = n(b.done))
            }
            What::Client(sessions) => {
                let ended = sessions.iter().filter(|x| x.ended.is_some()).count();
                tf!("Sessions: {n} at work · {m} ended", n = n(sessions.len() - ended), m = n(ended))
            }
        }
    }
}

/// What the Assistant is called in the window's language; another agent, as the person named it.
pub(crate) fn agent_name(b: &AgentBox) -> String {
    if b.agent.built_in() { tl!("Assistant").to_string() } else { b.agent.name.clone() }
}

/// Every agent: the Assistant, then MailCraft's other agents as the engine orders them (those
/// needing the person first, then those at work), then the outside clients, the same way.
/// `store`: the agents' store's sessions, where there's one; `asking`: the sessions whose
/// requests wait in the asking window.
pub(crate) fn gather(s: &Session, boxes: Vec<AgentBox>, store: &[StoreSession], asking: &[i64]) -> Vec<Row> {
    let handoffs: HashSet<&str> = s.browser_handoff_chats().collect();
    let agents = boxes.into_iter().map(|b| agent_row(s, b, &handoffs));
    let mut clients = client_rows(s, store, asking);
    clients.sort_by(|a, b| a.state.cmp(&b.state).then(b.when.cmp(&a.when)));
    agents.chain(clients).collect()
}

/// How chat `head` stands, as the switcher says it.
fn standing(s: &Session, head: &ChatHead, handoffs: &HashSet<&str>) -> Standing {
    Standing::of(s, head, handoffs.contains(head.id.as_str()))
}

/// What a chat standing as `standing` asks, is doing or failed of, in a line: the switcher's
/// words for it, else how it stands where that says something the state doesn't.
fn doing(s: &Session, head: &ChatHead, standing: Standing) -> String {
    let said = switcher::said_of(s, head, standing).map(|(said, _)| said);
    let waits_or_works = matches!(standing, Standing::Approval | Standing::Handoff | Standing::Running);
    let standing_said = || waits_or_works.then(|| standing.said()).flatten().map(str::to_string);
    said.or_else(standing_said).unwrap_or_default()
}

/// The chats whose model failed, an automation's last run's among them: their reason is in their
/// transcripts, which the window may not have read yet.
pub(super) fn failed_chats(s: &Session) -> Vec<String> {
    let handoffs: HashSet<&str> = s.browser_handoff_chats().collect();
    s.ai.assistant.heads().filter(|h| standing(s, h, &handoffs) == Standing::Failed).map(|h| h.id.clone()).collect()
}

/// What chat `chat` is doing, asks or failed of, in the chat's own words.
pub(super) fn chat_doing(s: &Session, chat: &str, handoffs: &HashSet<&str>) -> String {
    let Some(head) = s.ai.assistant.heads().find(|h| h.id == chat) else { return String::new() };
    // A locked one: why it can't be read, in place of what it's doing.
    if head.locked { switcher::locked_why().to_string() } else { doing(s, head, standing(s, head, handoffs)) }
}

/// What agent `b` is doing now: the conversation of it that needs the person (what it asks),
/// else the one at work (its step), else, failed, why its newest one failed or its run couldn't
/// begin.
fn agent_doing(s: &Session, b: &AgentBox, handoffs: &HashSet<&str>) -> String {
    let first = |standing: InstanceStanding| b.counted().find(|i| i.standing == standing).map(|i| chat_doing(s, &i.chat, handoffs));
    match b.state {
        AgentState::NeedsYou => first(InstanceStanding::Waiting).unwrap_or_default(),
        AgentState::Working => first(InstanceStanding::Running).unwrap_or_default(),
        AgentState::Failed => {
            let run = b.last.as_ref().filter(|run| !run.why.is_empty()).map(|run| run.why.clone());
            let newest = b.counted().next().filter(|i| i.standing == InstanceStanding::Failed).map(|i| chat_doing(s, &i.chat, handoffs));
            newest.filter(|why| !why.is_empty()).or(run).unwrap_or_default()
        }
        AgentState::Idle | AgentState::Paused => String::new(),
    }
}

fn agent_row(s: &Session, b: AgentBox, handoffs: &HashSet<&str>) -> Row {
    Row {
        key: Key::Agent(b.agent.id.clone()),
        name: agent_name(&b),
        doing: agent_doing(s, &b, handoffs),
        state: State::of(b.state),
        when: b.updated,
        what: What::Agent(Box::new(b)),
    }
}

/// How a session of the store stands: one whose request waits in the asking window needs the
/// person, one active lately is at work.
pub(super) fn session_state(s: &Session, x: &StoreSession, asking: &[i64]) -> State {
    if x.ended.is_some() {
        State::Idle
    } else if asking.contains(&x.id) {
        State::NeedsYou
    } else if s.clock.now.saturating_sub(x.at) < RUNNING_FOR {
        State::Working
    } else {
        State::Idle
    }
}

/// The outside clients: the store's sessions that aren't a kept script's, by the name each
/// one's client gave, the newest session first in each.
fn client_rows(s: &Session, store: &[StoreSession], asking: &[i64]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for x in store.iter().filter(|x| x.agent != SCRIPT_AGENT) {
        let name = crate::app::agent_who(x.id, &x.agent);
        let key = Key::Client(name.clone());
        let state = session_state(s, x, asking);
        let when = x.ended.unwrap_or(x.at);
        match rows.iter_mut().find(|r| r.key == key) {
            Some(r) => {
                r.state = r.state.min(state);
                r.when = r.when.max(when);
                if let What::Client(sessions) = &mut r.what {
                    sessions.push(x.clone());
                }
            }
            None => rows.push(Row { key, name, doing: String::new(), state, when, what: What::Client(vec![x.clone()]) }),
        }
    }
    for r in &mut rows {
        if let What::Client(sessions) = &mut r.what {
            sessions.sort_by_key(|x| (x.ended.is_some(), std::cmp::Reverse(x.ended.unwrap_or(x.at))));
        }
        // What its session at work says it's doing: its run's name.
        let at_work = r.sessions().iter().find(|x| x.ended.is_none());
        r.doing = match r.state {
            State::NeedsYou => tl!("Waiting for your approval").to_string(),
            _ => at_work.map(|x| x.run.trim().to_string()).unwrap_or_default(),
        };
    }
    rows
}
