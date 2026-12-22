//! The agent model (issue #236): **agents are the blueprints, chats are agents in operation.**
//!
//! An [`Agent`] is a named, standing definition: what it's for, what its model is told, the model
//! it asks, the accounts it may read, what it's granted and where it sits on channels. It does
//! nothing by itself: a chat is one instance of it at work, an automation is one of its
//! triggers, and each of those points at its agent by id, never the other way round. One is
//! built in, the Assistant ([`Agent::assistant`]), which every chat begun by hand belongs to.
//!
//! This is the record alone, and what's decided from it without a session: what a record read
//! back from its file may hold ([`Agent::sound`]: a file is hostile input), and which agents the
//! automations kept before there were agents are given ([`adopt`]). Keeping them
//! (`ai-agents.json`, sealed as the chats are), finding the agent of a chat, a loop or a
//! proposal, and what the Agents board reads of each are the session's
//! (`session/ai/assistant/kept/agents.rs`), which depends on this and never the reverse.
//!
//! An agent's instructions, model, tools and accounts are what each reply of its conversations
//! goes by, and its grants are checked at every use (`session/ai/assistant/kept/agents/`,
//! `applying.rs` and `granting.rs`). One made for an automation starts as wide as automations
//! always were ([`Only::All`]), so nothing behaves differently until the person edits it; one
//! the person makes starts with nothing granted ([`Agent::made`]).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod migrating;
#[cfg(test)]
mod tests;

pub use migrating::{Adopted, Trigger, adopt};

/// The agents' file in the data folder.
pub const AGENTS_DOC: &str = "ai-agents.json";
/// The built-in agent's id: it's never in the file, and always answers.
pub const ASSISTANT_ID: &str = "assistant";
/// What the built-in agent is called (the window says it in its language).
pub const ASSISTANT_NAME: &str = "Assistant";
/// The most agents kept, beside the built-in one.
pub const AGENTS_MOST: usize = 60;
/// The longest name, in characters: an automation's, which an agent made for one takes.
pub const NAME_MOST: usize = 60;
/// The longest line of what an agent is for, in characters: a skill's.
pub const ABOUT_MOST: usize = 300;
/// The longest instructions, in characters: a skill's.
pub const INSTRUCTIONS_MOST: usize = 8000;
/// The most names one grant lists (accounts, folders, secrets, servers, sites, recipients).
pub const NAMES_MOST: usize = 64;
/// The longest name a grant lists, and the longest id kept, in bytes.
const NAME_BYTES_MOST: usize = 256;
/// The most channels an agent sits on, and send grants it holds.
pub const SEATS_MOST: usize = 32;
pub const SEND_GRANTS_MOST: usize = 32;
/// The most digits after the `a` of an agent's id.
const ID_DIGITS_MOST: usize = 9;

/// "Whatever the settings allow", or only the ones named. Read back with nothing said, it names
/// none: the narrow side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "of", rename_all = "camelCase")]
pub enum Only<T: Ord> {
    All,
    These(BTreeSet<T>),
}

impl<T: Ord> Default for Only<T> {
    fn default() -> Self {
        Only::These(BTreeSet::new())
    }
}

impl<T: Ord> Only<T> {
    /// Whether `one` is among them.
    pub fn has(&self, one: &T) -> bool {
        match self {
            Only::All => true,
            Only::These(named) => named.contains(one),
        }
    }
}

impl Only<String> {
    /// It with `name` among them (whatever the settings allow stays so).
    pub fn with(&self, name: &str) -> Only<String> {
        match self {
            Only::All => Only::All,
            Only::These(named) => Only::These(named.iter().cloned().chain([name.to_string()]).collect()),
        }
    }

    /// It without `name`. Whatever the settings allow becomes every one of `all` but it: what
    /// the settings hold now, so one added later isn't among them.
    pub fn without(&self, name: &str, all: impl IntoIterator<Item = String>) -> Only<String> {
        let named: BTreeSet<String> = match self {
            Only::All => all.into_iter().collect(),
            Only::These(named) => named.clone(),
        };
        Only::These(named.into_iter().filter(|n| n != name).collect())
    }

    /// The names cut to their caps, the first [`NAMES_MOST`] kept.
    fn sound(self) -> Only<String> {
        match self {
            Only::All => Only::All,
            Only::These(named) => Only::These(names(named)),
        }
    }
}

/// `named`, each trimmed, none empty or past [`NAME_BYTES_MOST`], the first [`NAMES_MOST`].
fn names(named: impl IntoIterator<Item = String>) -> BTreeSet<String> {
    named.into_iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty() && n.len() <= NAME_BYTES_MOST).take(NAMES_MOST).collect()
}

/// `text` on one line (control characters taken out), at most `most` characters.
fn line(text: &str, most: usize) -> String {
    text.trim().chars().filter(|c| !c.is_control()).take(most).collect()
}

/// Which of the assistant's tools an agent's conversations may use: a skill's choice
/// (`SkillTools`), written the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentTools {
    /// Every tool: those that read, and those that propose changes.
    #[default]
    All,
    /// Only those that read: nothing is proposed.
    Reads,
}

/// Whether an agent's memory is the person's shared one, or facts of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentMemory {
    #[default]
    Shared,
    Own,
}

/// Where an agent came from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AgentOrigin {
    /// The Assistant.
    BuiltIn,
    /// The person made it.
    #[default]
    Person,
    /// The person approved a card the assistant proposed in this chat.
    Card { chat: String },
    /// Made for an automation of this name, kept before there were agents (or saved since from
    /// the automations' settings): the name follows the automation's.
    Migrated { automation: String },
    /// Made for a plugin's automation of this name: the plugin's permissions stay a ceiling
    /// under its grants.
    Plugin { id: String, automation: String },
}

impl AgentOrigin {
    /// The automation it was made for, by name.
    pub fn automation(&self) -> Option<&str> {
        match self {
            AgentOrigin::Migrated { automation } | AgentOrigin::Plugin { automation, .. } => Some(automation),
            AgentOrigin::BuiltIn | AgentOrigin::Person | AgentOrigin::Card { .. } => None,
        }
    }

    /// `automation`'s name changed to `name`.
    pub fn renamed(self, name: &str) -> AgentOrigin {
        match self {
            AgentOrigin::Migrated { .. } => AgentOrigin::Migrated { automation: name.to_string() },
            AgentOrigin::Plugin { id, .. } => AgentOrigin::Plugin { id, automation: name.to_string() },
            other => other,
        }
    }

    fn sound(self) -> AgentOrigin {
        let short = |text: String| line(&text, NAME_BYTES_MOST);
        match self {
            // The built-in one is never read from a file.
            AgentOrigin::BuiltIn | AgentOrigin::Person => AgentOrigin::Person,
            AgentOrigin::Card { chat } => AgentOrigin::Card { chat: short(chat) },
            AgentOrigin::Migrated { automation } => AgentOrigin::Migrated { automation: short(automation) },
            AgentOrigin::Plugin { id, automation } => AgentOrigin::Plugin { id: short(id), automation: short(automation) },
        }
    }
}

/// A channel of the agents' store an agent is on, and what it does there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChannelSeat {
    pub name: String,
    pub subscribe: bool,
    pub publish: bool,
}

/// Whether an agent's conversations may hold Chrome, and the sites approved for it for good.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChromeGrant {
    pub may_use: bool,
    pub sites: Vec<String>,
}

/// A standing grant to send without asking: from whom, to whom, how many and until when
/// (issue #221). Kept and shown here; the gate that sends under one comes with its slice.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SendGrant {
    /// `g` and digits.
    pub id: String,
    pub account: String,
    /// The address it writes as, in lower case.
    pub from: String,
    /// To and Cc allowed, in lower case.
    pub recipients: BTreeSet<String>,
    /// A conversation's Message-IDs; empty: any conversation with these recipients.
    pub thread_ids: BTreeSet<String>,
    pub sends_left: u16,
    pub granted_at: i64,
    pub expires_at: i64,
}

impl SendGrant {
    fn sound(self) -> SendGrant {
        SendGrant {
            id: line(&self.id, NAME_BYTES_MOST),
            account: line(&self.account, NAME_BYTES_MOST),
            from: line(&self.from, NAME_BYTES_MOST).to_lowercase(),
            recipients: names(self.recipients.into_iter().map(|r| r.to_lowercase())),
            thread_ids: names(self.thread_ids),
            ..self
        }
    }
}

/// One kind of what an agent was granted, as it was before something of it was taken away
/// (`agent.revoke`): what Undo puts back, whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "part", content = "was", rename_all = "camelCase")]
pub enum GrantPart {
    Folders(Only<String>),
    Secrets(Only<String>),
    Mcp(Only<String>),
    Web(bool),
    /// A rule of what it's always allowed, forgotten.
    Always(Box<crate::allowing::AllowRule>),
}

/// What the person lets an agent use or do without asking each time. Settings say what exists
/// and how it works; these say which of it this agent may use, and never widen a setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Grants {
    /// The folders it may save files into, by their ids.
    pub folders: Only<String>,
    /// The secrets its scripts may use, by name.
    pub secrets: Only<String>,
    /// The MCP servers it may call, by name.
    pub mcp: Only<String>,
    /// Search and fetch, where AI settings have them on.
    pub web: bool,
    pub chrome: ChromeGrant,
    pub send: Vec<SendGrant>,
}

impl Grants {
    /// Whatever the settings allow: the Assistant's, and an agent's made for an automation kept
    /// before there were agents.
    pub fn open() -> Grants {
        Grants {
            folders: Only::All,
            secrets: Only::All,
            mcp: Only::All,
            web: true,
            chrome: ChromeGrant { may_use: true, sites: Vec::new() },
            send: Vec::new(),
        }
    }

    fn sound(self) -> Grants {
        Grants {
            folders: self.folders.sound(),
            secrets: self.secrets.sound(),
            mcp: self.mcp.sound(),
            web: self.web,
            chrome: ChromeGrant { may_use: self.chrome.may_use, sites: names(self.chrome.sites).into_iter().collect() },
            send: self.send.into_iter().take(SEND_GRANTS_MOST).map(SendGrant::sound).collect(),
        }
    }
}

/// An agent: a blueprint its conversations are instances of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Agent {
    /// `assistant` for the built-in one; `a1`, `a2`… for the rest. Never reused, never renamed.
    pub id: String,
    /// Raised by one each time what a reply goes by is changed ([`Agent::same_definition`]):
    /// says which definition a reply used.
    pub rev: u32,
    /// What the person calls it: 1 to [`NAME_MOST`] characters, one line, each one's own.
    pub name: String,
    /// What it's for, in one line.
    pub about: String,
    /// What its model is told in every conversation.
    pub instructions: String,
    /// The model profile it asks, by id; none: the one chat work goes to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub tools: AgentTools,
    /// The accounts whose mail it may read.
    pub accounts: Only<String>,
    pub grants: Grants,
    /// The channels it's on, and what it does there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<ChannelSeat>,
    pub memory: AgentMemory,
    /// Its standing conversation, by chat id, once one exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing_chat: Option<String>,
    /// Its session in the agents' store, made the first time it uses a channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<i64>,
    pub origin: AgentOrigin,
    /// Paused: none of its triggers run. Its conversations still open and can be written in.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// When it was made, and when what a reply goes by last changed (Unix seconds).
    pub created: i64,
    pub updated: i64,
}

impl Agent {
    /// The built-in Assistant: made here each time, never kept. It reads what the settings
    /// allow and asks the model chat work goes to, as a chat begun by hand always did.
    pub fn assistant() -> Agent {
        Agent {
            id: ASSISTANT_ID.into(),
            rev: 1,
            name: ASSISTANT_NAME.into(),
            accounts: Only::All,
            grants: Grants::open(),
            origin: AgentOrigin::BuiltIn,
            ..Agent::default()
        }
    }

    /// Whether it's the built-in one: never deleted, paused or renamed.
    pub fn built_in(&self) -> bool {
        self.id == ASSISTANT_ID
    }

    /// An agent the person makes at `now`, called `name`: it reads no account and is granted
    /// nothing until they say so.
    pub fn made(id: String, name: String, now: i64) -> Agent {
        Agent { id, rev: 1, name, origin: AgentOrigin::Person, created: now, updated: now, ..Agent::default() }
    }

    /// Whether what a reply goes by is the same in `other`: its name, what it's for, its
    /// instructions, its model, its tools and the accounts it reads. Its grants aren't part of
    /// it: they're checked at every use, whichever reply is under way.
    pub fn same_definition(&self, other: &Agent) -> bool {
        (&self.name, &self.about, &self.instructions, &self.profile, self.tools, &self.accounts)
            == (&other.name, &other.about, &other.instructions, &other.profile, other.tools, &other.accounts)
    }

    /// An agent made for automation `name` at `now`, called `called`: as wide as automations
    /// always were when `open`, else with nothing granted (one made again after its record was
    /// lost, which the person may have narrowed).
    pub fn for_automation(id: String, called: String, name: &str, plugin: Option<&str>, open: bool, now: i64) -> Agent {
        let origin = match plugin {
            Some(id) => AgentOrigin::Plugin { id: id.to_string(), automation: name.to_string() },
            None => AgentOrigin::Migrated { automation: name.to_string() },
        };
        let (accounts, grants) = if open { (Only::All, Grants::open()) } else { (Only::default(), Grants::default()) };
        Agent { id, rev: 1, name: called, accounts, grants, origin, created: now, updated: now, ..Agent::default() }
    }

    /// The agent as read from its file, made sound: every text cut to its cap, every list to
    /// its length; `None` for one that can't be an agent (its id, no name).
    pub fn sound(self) -> Option<Agent> {
        let name = line(&self.name, NAME_MOST);
        if !id_ok(&self.id) || name.is_empty() {
            return None;
        }
        let seat = |s: ChannelSeat| ChannelSeat { name: line(&s.name, NAME_BYTES_MOST), ..s };
        Some(Agent {
            rev: self.rev.max(1),
            name,
            about: line(&self.about, ABOUT_MOST),
            instructions: self.instructions.trim().chars().take(INSTRUCTIONS_MOST).collect(),
            profile: self.profile.map(|p| line(&p, NAME_BYTES_MOST)).filter(|p| !p.is_empty()),
            accounts: self.accounts.sound(),
            grants: self.grants.sound(),
            channels: self.channels.into_iter().take(SEATS_MOST).map(seat).filter(|s| !s.name.is_empty()).collect(),
            standing_chat: self.standing_chat.map(|c| line(&c, NAME_BYTES_MOST)).filter(|c| !c.is_empty()),
            origin: self.origin.sound(),
            ..self
        })
    }
}

/// `text` as an agent's instructions are kept (none: it's told nothing of its own), or why they
/// can't be.
pub fn checked_instructions(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.chars().count() > INSTRUCTIONS_MOST {
        return Err(format!("an agent's instructions are at most {INSTRUCTIONS_MOST} characters"));
    }
    Ok(text.to_string())
}

/// `only` as a grant keeps it, or why it can't: at most [`NAMES_MOST`] names, none empty or
/// too long.
pub fn checked_names(only: Only<String>) -> Result<Only<String>, String> {
    let Only::These(given) = only else { return Ok(Only::All) };
    if given.len() > NAMES_MOST || given.iter().any(|n| n.trim().is_empty() || n.len() > NAME_BYTES_MOST) {
        return Err(format!("a grant names at most {NAMES_MOST} things, each by a name of at most {NAME_BYTES_MOST} bytes"));
    }
    Ok(Only::These(given))
}

/// Whether `id` is a kept agent's: `a` and one to nine digits, none leading zero.
pub fn id_ok(id: &str) -> bool {
    number_of(id).is_some()
}

/// The number after the `a` of a kept agent's id.
pub fn number_of(id: &str) -> Option<u32> {
    let digits = id.strip_prefix('a')?;
    if digits.is_empty() || digits.len() > ID_DIGITS_MOST || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The agents a file holds, each made sound; those that can't be one, and a second of one id,
/// left out; the first [`AGENTS_MOST`].
pub fn sound_agents(values: Vec<Value>) -> Vec<Agent> {
    let mut out: Vec<Agent> = Vec::new();
    for value in values {
        if out.len() >= AGENTS_MOST {
            break;
        }
        let Some(agent) = serde_json::from_value::<Agent>(value).ok().and_then(Agent::sound) else { continue };
        if !out.iter().any(|o| o.id == agent.id) {
            out.push(agent);
        }
    }
    out
}

/// The agents' file as it's read: each agent on its own, so one that isn't one leaves the rest.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub agents: Vec<Value>,
    /// The number the next agent made takes: past every one given so far, those since deleted
    /// too, so no id is given twice.
    pub next: u32,
}

/// The agents the bytes of a file (opened, where it was sealed) hold, each made sound, and the
/// number the next one takes; none where they aren't such a file.
pub fn from_bytes(data: &[u8]) -> Option<(Vec<Agent>, u32)> {
    let kept: Kept = serde_json::from_slice(data).ok()?;
    Some((sound_agents(kept.agents), kept.next))
}

/// Whether `name` is an agent's already (the Assistant's too), whatever its capitals; `but`:
/// not counting the agent of this id.
pub fn name_taken(agents: &[Agent], name: &str, but: Option<&str>) -> bool {
    let same = |other: &str| other.to_lowercase() == name.to_lowercase();
    same(ASSISTANT_NAME) || agents.iter().any(|a| Some(a.id.as_str()) != but && same(&a.name))
}

/// `name` and `about` as an agent keeps them, or why it can't.
pub fn checked(name: &str, about: &str) -> Result<(String, String), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > NAME_MOST || trimmed.chars().any(char::is_control) {
        return Err(format!("an agent's name is from 1 to {NAME_MOST} characters, on one line"));
    }
    let about = about.trim();
    if about.chars().count() > ABOUT_MOST || about.chars().any(char::is_control) {
        return Err(format!("say what it's for in one line of at most {ABOUT_MOST} characters"));
    }
    Ok((trimmed.to_string(), about.to_string()))
}
