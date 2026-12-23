//! MailCraft's AI assistant: chats with a model that reads and searches the person's mail with
//! tools, and proposes changes they approve one by one.
//!
//! What it reads runs at once (finding, reading, listing folders); what it would change (moving,
//! deleting, marking, categorising or writing messages; adding, changing or deleting events,
//! contacts, tasks and notes) is a proposal, and nothing changes until the person approves it. A
//! message it writes is opened for the person to send: it never sends, nor invites or tells
//! anyone.
//! Mail goes only to a model each account's setting allows (AI settings), and a model
//! asked about a chat must be allowed every account whose mail is in it. Chats are kept on this
//! computer, in the data folder, never in the record of what went where nor the log.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::AiProfile;
use mailcraft_model::SharedSummary;
use std::fmt;

use mailcraft_model::{AiRole, AiToolCall, AiTurn, Part, Phrase, phrase};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod automations;
mod changes;
mod commands;
mod context;
mod exchange;
mod kept;
mod ledger;
mod links;
mod looking;
mod pim;
mod pim_changes;
mod script;
mod skills;
mod tools;
mod trace;
mod window;

pub use automations::{
    Automation, AutomationReport, AutomationRun, AutomationWhen, Automations, NOTICE_APPROVE_MOST, ReportProposal, ReportSaid, RunEnd, RunSkip,
    RunsIn,
};
pub use changes::AgentProposal;
pub use commands::QUOTE_MOST as CONTEXT_QUOTE_MOST;
pub(crate) use commands::commands as assistant_commands;
pub use context::ChatSummary;
pub use context::{
    COMPACT_AT_FIRST, COMPACT_AT_LEAST, COMPACT_AT_MOST, COMPACT_FALL, CONTEXT_AT_FIRST, CONTEXT_AUTO_MOST, ContextItem,
    ITEMS_MOST as CONTEXT_ITEMS_MOST, LeftOut,
};
pub(super) use context::{MESSAGE_CHARS, cut};
pub use exchange::{
    ChatStanding, DecidedAlone, DecidedTogether, DecisionSkipped, FieldFrom, FieldWhy, HelperOf, PLAN_ITEM_CHARS, PLAN_ITEMS_MOST, Plan, PlanItem,
    PlanState, Recover, ReplyDid, ReplyEnd, ReplyProgress, ReviewItem, ReviewOrigin,
};
use kept::mcp_ungranted;
pub use kept::{AgentBox, AgentInstance, AgentRun, AgentState, AgentTrigger, InstanceStanding, RunSaid};
pub(super) use kept::{INSTRUCTIONS_DOC, Kept, MEMORY_DOC, MEMORY_VECTORS_DOC, write_sealed};
pub use links::{Found, LINK as ASSISTANT_LINK, Linked, Source, message_link as assistant_message_link};
pub use script::{HeldKey, KeptScript, ScriptAgent, ScriptAuthorship, ScriptCreator, ScriptParam, ScriptReview, ScriptStoreCall};
pub use script::{McpFieldError, McpForm, mcp_field_checked, mcp_form_checked};
#[doc(hidden)]
pub use script::{run_script_against, script_answer_against};
pub use skills::{INSTRUCTIONS_MOST, SKILLS_MOST, Skill, SkillTools};
pub use tools::{CHAT_FILES_BYTES_MOST, CHAT_FILES_MOST, MadeFile, chrome_step};
pub use tools::{
    DOC_FOLDER_FILES_MOST, DOC_TEXT_BYTES_MOST, DOC_WRITES_MOST, DOCUMENTS_MOST, DocFolderStatus, DocKind, DocWrite, DocsNotKept, IndexedDocument,
};
pub(crate) use trace::Bounds as AnswerBounds;
#[cfg(test)]
pub(crate) use trace::shape as shape_of;
pub use trace::{ArgShape, StepOutcome, TraceStep};
pub use trace::{CapStatus, FallbackCause, ModelFallback, RunUsage};
pub use trace::{
    Limit as ReplyLimit, REPLY_SECONDS_LOCAL, REPLY_SECONDS_MOST, REPLY_TOKENS_MOST, ReplyTrace, TRACE_DAYS, TRACES_MOST, TraceEnd, TraceTool,
};
pub use window::{ASSISTANT_WIDTH, AssistantPane, BrowserPane, browser_internals};

/// The most of steps (answers with tool calls) the assistant takes for one thing the person
/// says: past it, it stops and says so.
pub const STEPS_MOST: u32 = 24;
/// The most steps a reply takes in a chat working in a browser (owner decision, 2026-12-21):
/// one holding Chrome's tools, or whose kept scripts use `browser()` on CEF or agent-browser
/// ([`Session::browser_route`]). A page takes many small steps: a map, a click, a wait.
pub const BROWSER_STEPS_MOST: u32 = 60;
/// The most turns a chat keeps: a longer one is begun again in another.
const TURNS_MOST: usize = 2000;
/// The longest thing the person says in a turn, in bytes.
const SAID_MOST: usize = 64 << 10;
/// The most a chat holds, in bytes of its turns, before it takes no more (each step of an
/// answer writes it whole): a few hundred long messages read.
const CHAT_SIZE_MOST: usize = 8 << 20;
/// The most times a search waits for search by meaning: for its question's vector, then for the
/// messages likest it (the network layer searches the vectors). Past it the search finds by its
/// words alone ([`Session::by_words_alone`]) rather than wait again, so it can never wait in a
/// loop (its folder's messages changed as they were searched, an answer let go before it was
/// used).
const MEANING_WAITS_MOST: u8 = 2;
/// Why a call that would wait for search by meaning even by its words alone failed: none does.
const MEANING_UNUSED: &str = "search by meaning's answer came, but couldn't be used: search again";

/// The action that launched an automation chat: its spending is counted as automations', not
/// the person's chats (AI settings › Spending).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutomationOrigin {
    Schedule,
    MailArrival,
    RunNow,
    /// An open loop woke the agent (`loops/waking.rs`).
    Loop,
}

/// A chat with MailCraft's AI, kept on this computer. Its `Debug` form gives only its size: it
/// holds mail.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Chat {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub alternate_browser: bool,
    /// Explicit selection on newer chats. Older chats resolve the alternate slot until selected again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_override: Option<mailcraft_model::job::BrowserTarget>,
    /// The kept scripts, by name, whose browser access the person revoked in this chat (the
    /// internals panel's Revoke): they may no longer browse here.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub browser_revoked: std::collections::BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) plugin_scope: Option<exchange::PluginScope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automation_origin: Option<AutomationOrigin>,
    /// An arriving message started this chat. Its scripts cannot open web connections.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub started_by_mail: bool,
    /// The open loop it woke the agent for (`loops/waking.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loop_id: Option<String>,
    /// A helper's: the chat and call that started it, and what it may read and call
    /// (`exchange/helpers.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub helper: Option<exchange::HelperOf>,
    /// The automation it runs, by name (an automation's chat): Always allow's rules for that
    /// automation apply here, never matched by the chat's title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automation: Option<String>,
    /// The agent it's an instance of, by id (`crate::blueprints`): none, the Assistant's, or an
    /// automation's run kept before there were agents ([`Session::agent_of_chat`] finds it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The `rev` its agent had as its last reply began: a reply under a newer one used a
    /// definition the person changed since.
    #[serde(skip_serializing_if = "is_zero_rev")]
    pub agent_rev: u32,
    /// What each run changed, approved or under Always allow, with what puts it back.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changesets: Vec<changes::Changeset>,
    /// What the person undid of its changes since they last spoke: told the model with what they
    /// say next, so it doesn't make them again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undone_note: Option<String>,
    /// The nonce its fence's marks carry: mail is put between them for its model, as data
    /// (`looking/fence.rs`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fence: String,
    /// The arriving mail that started it (a chat `started_by_mail`): who sent it, and who was
    /// on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrived: Option<exchange::mail_started::Arrival>,
    pub id: String,
    pub title: String,
    /// When it was begun, and last changed (Unix seconds).
    pub created: i64,
    pub updated: i64,
    /// The profile it asks; none: the one chat work goes to (AI settings).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The person left memory out of it (`memory.leaveOut`, or as it began): its model is told
    /// nothing remembered and has none of memory's tools, so it neither reads nor writes it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub memory_out: bool,
    /// The skill it follows, by name: its instructions told the model, and its tools.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Its skill is one the model switched to (`use_skill`), not the one it was begun with.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skill_switched: bool,
    pub turns: Vec<ChatTurn>,
    /// The tools it called, as each went, in the order called.
    pub runs: Vec<ToolRun>,
    /// The accounts whose mail went into it: a model asked about it must be allowed each one's.
    pub accounts: Vec<String>,
    /// Why its last question got no answer, or why it stopped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What its model's server counted of the last question it answered, beside the estimate:
    /// the estimate is corrected by it when it was low.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counted: Option<Counted>,
    /// What its last compaction for each profile, by id, left out of what that model is sent:
    /// kept out while it fits (fork issue 145). Each model's apart: a fallback asked at each
    /// step keeps its own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub compacted: BTreeMap<String, LeftOut>,
    /// A question of it was on its way to the model when it was kept: read again after
    /// MailCraft closed, it says the answer never came.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub answer_due: bool,
    /// What the person said while it answered, still to go, in the order said: what steers goes
    /// in before its next step, what's queued is said once it has answered.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<Pending>,
    /// Where an edit, or Regenerate, gave it other versions from a turn on: the others kept, to
    /// switch back to. Only the version shown is sent to its model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forks: Vec<Fork>,
    /// The model's plan for what the person asked, as it last wrote it (`update_plan`): shown
    /// above the reply that wrote it ([`Chat::plan_of`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    /// A model's summary of its first turns, told its model in the ledger's place while they're
    /// left out for room (`context/summary.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<ChatSummary>,
    /// The files its model made (`make_file`), kept in it until the person saves them or they're
    /// attached to a message: sealed with it, and deleted with it (owner decision 15).
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "tools::files_in")]
    pub files: Vec<MadeFile>,
}

fn is_zero_rev(rev: &u32) -> bool {
    *rev == 0
}

/// A chat's versions from turn `at` on.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Fork {
    pub at: usize,
    /// Each version, in the order made; the one shown is empty here: it is the chat's own turns.
    pub versions: Vec<Tail>,
    pub shown: usize,
}

/// A version of a chat from a turn on: its turns, the tools they ran, its own versions further
/// on, and the plan its model wrote last, where one of its turns wrote it.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Tail {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<ChatTurn>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<ToolRun>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forks: Vec<Fork>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
}

/// Something the person said while the chat's model answered, not yet in the chat.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Pending {
    pub text: String,
    /// What they pointed at with it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub context: Vec<ContextItem>,
    /// Kept for after the answer, not put in before its next step.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub queued: bool,
}

impl fmt::Debug for Chat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Chat({}, {} turns, {} runs, {} files)", self.id, self.turns.len(), self.runs.len(), self.files.len())
    }
}

impl Chat {
    pub fn run(&self, call: &str) -> Option<&ToolRun> {
        self.runs.iter().find(|r| r.call == call)
    }

    fn run_mut(&mut self, call: &str) -> Option<&mut ToolRun> {
        self.runs.iter_mut().find(|r| r.call == call)
    }

    /// The call that searched as `call` does earlier in this reply (since the person last said
    /// something), if one did: a search the same tool made with the same input. Searches
    /// only: a message read again may have been left out of what the model is sent.
    fn searched_before(&self, call: &AiToolCall) -> Option<&str> {
        if !matches!(call.name.as_str(), "find_messages" | "grep_messages") {
            return None;
        }
        let said = self.turns.iter().rposition(|t| t.turn.role == AiRole::User && t.turn.results.is_empty()).map_or(0, |i| i.saturating_add(1));
        let calls = self.turns.get(said..).unwrap_or_default().iter().filter(|t| t.turn.role == AiRole::Assistant).flat_map(|t| &t.turn.calls);
        calls.take_while(|c| c.id != call.id).find(|c| c.name == call.name && c.input == call.input).map(|c| c.id.as_str())
    }

    /// The calls of its last turn, when that's the model's and it called tools: those still to
    /// be answered.
    fn open_calls(&self) -> Vec<AiToolCall> {
        match self.turns.last() {
            Some(t) if t.turn.role == mailcraft_model::AiRole::Assistant => t.turn.calls.clone(),
            _ => Vec::new(),
        }
    }

    /// Whether its model can be asked again as it is (Try again): it owes the chat an answer
    /// (what the person said, or what the tools gave, came last, or an answer stopped as it
    /// came, which the new one takes the place of), and nothing waits on the person or on a
    /// download.
    pub fn can_ask_again(&self) -> bool {
        let owed = self.turns.last().is_some_and(|t| t.turn.role == AiRole::User || t.stopped);
        owed && self.proposals().is_empty() && !self.runs.iter().any(|r| r.state == RunState::Waiting)
    }

    /// How much it holds, in bytes: its turns, with their thinking and what was pointed at.
    pub fn size(&self) -> usize {
        self.turns.iter().map(|t| t.turn.size().saturating_add(t.thinking.len()).saturating_add(t.context_text.len())).fold(0, usize::saturating_add)
    }

    /// Whether it's as long as a chat gets: nothing more is said in it.
    pub(in crate::session::ai::assistant) fn is_full(&self) -> bool {
        self.turns.len() >= TURNS_MOST || self.size() >= CHAT_SIZE_MOST
    }

    /// Whether it waits on the person: a change proposed, not decided yet.
    pub fn waits_on_person(&self) -> bool {
        !self.proposals().is_empty()
    }

    /// The changes proposed that wait for the person, as calls: its open calls', and those their
    /// scripts proposed (with what the script called them with).
    fn proposals(&self) -> Vec<AiToolCall> {
        let open = self.open_calls();
        let ids: HashSet<&str> = open.iter().map(|c| c.id.as_str()).collect();
        let proposed = |id: &str| self.run(id).is_some_and(|r| r.state == RunState::Proposed);
        let own = open.iter().filter(|c| proposed(&c.id)).cloned();
        let scripts = self
            .runs
            .iter()
            .filter(|r| r.state == RunState::Proposed && r.part_of.as_deref().is_some_and(|p| ids.contains(p)))
            .map(|r| AiToolCall { id: r.call.clone(), name: r.tool.clone(), input: r.input.clone() });
        own.chain(scripts).collect()
    }

    /// A message read for it is of `account`: its mail is in the chat now.
    pub(in crate::session::ai) fn holds(&mut self, account: &str) {
        if !self.accounts.iter().any(|a| a == account) {
            self.accounts.push(account.to_string());
        }
    }
}

/// The tokens a server counted in a question it was sent, and MailCraft's estimate of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counted {
    pub estimated: u64,
    pub read: u64,
}

/// A turn of a chat: what was said, as the model is sent it, and what the window shows with it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatTurn {
    #[serde(flatten)]
    pub turn: AiTurn,
    /// What the model thought before it answered (its turns).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thinking: String,
    /// What the person pointed at as they said it: the items, and their text as it was sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context: Vec<ContextItem>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub context_text: String,
    /// Its answer was cut short at the longest answer its profile asks for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// The person stopped it as it was written: what came of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    #[serde(default)]
    pub at: i64,
    /// An answer's sources: what it links that the chat had seen, and the web pages it links,
    /// kept as it came ([`Chat::sources_of`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Source>,
    /// What the person said here began the chat's first reply under a newer definition of its
    /// agent (`kept/agents/applying.rs`): when that definition was saved (Unix seconds). The
    /// chat says, at this turn, that its agent's instructions changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_changed: Option<i64>,
    /// An answer's memory: the facts its model was given for it, by id, kept as it came
    /// (`memory/given.rs`). Given, which isn't to say the answer rests on them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memory: Vec<String>,
}

impl ChatTurn {
    /// The turn as the model is sent it: when the person sent it (`when` writes the time), what
    /// they pointed at, then what they said. The time is the turn's own, so a turn is sent the
    /// same each time, and a server can reuse what it read.
    fn sent(&self, when: &dyn Fn(i64) -> String) -> AiTurn {
        let parts: Vec<&str> = [self.context_text.as_str(), self.turn.text.as_str()].into_iter().filter(|p| !p.is_empty()).collect();
        let text = parts.join("\n\n");
        // Not a turn that only gives back what the tools gave, nor one kept before the time was.
        if self.turn.role != AiRole::User || text.is_empty() || self.at == 0 {
            return AiTurn { text, ..self.turn.clone() };
        }
        AiTurn { text: format!("(Sent {})\n\n{text}", when(self.at)), ..self.turn.clone() }
    }
}

/// How a tool call went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    /// Read, and what it gave went back to the model.
    Ran,
    /// It couldn't be done: why went back to the model.
    Failed,
    /// Waiting for a message to download.
    Waiting,
    /// A change, waiting for the person to approve it or not.
    Proposed,
    /// A change the person approved, made.
    Done,
    /// A change the person declined, or went on without deciding.
    Declined,
    /// A change proposed beside a find or a read: not shown, for the model to propose again with
    /// the others, so the person approves them together.
    PutOff,
}

/// A tool call as it went: what a card in the chat shows.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRun {
    /// The named script's plugin and grant when it proposed this change, for approval after a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) script_owner: Option<exchange::PluginScope>,
    /// Definition reviewed when an edit was proposed, retained across restarts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_base: Option<String>,
    /// The call it answers.
    pub call: String,
    pub tool: String,
    pub state: RunState,
    /// What it does, in a line ("Move 3 messages to Archive"), in English: for the model, the
    /// CLI and outside agents.
    pub what: String,
    /// The same, as MailCraft's words and the data in them, for the window to say in its
    /// language: none in a run kept before, or where the words aren't MailCraft's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Phrase>,
    /// The messages it reads or changes, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<String>,
    /// The events and people it found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub found: Vec<Found>,
    /// What it gave back to the model: once the model has it (whole, in the chat's turns), its
    /// first thousand characters, what a card shows.
    #[serde(default)]
    pub result: String,
    /// The script whose call it is (its call), shown under it: none, the model's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_of: Option<String>,
    /// A change a script proposed: what the script called it with, made from it when approved
    /// (the model's own are made from its call).
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub input: Value,
    /// A change made under the person's Always allow, unasked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_always: bool,
    /// A change made, undone since from its chat (its card's Undo, or Undo all).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undone: bool,
    /// The model that took the reply's next steps from this call on: the one for scripts and
    /// the browser (`exchange/switching.rs`). None: the chat's model went on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_model: Option<NextModel>,
}

/// A model that takes a reply's next steps: its profile's name, and its provider (its server).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextModel {
    pub name: String,
    pub provider: String,
}

impl ToolRun {
    /// Its line made `what`: in English, and in words the window says in its language.
    pub(crate) fn say(&mut self, what: Phrase) {
        self.what = what.text();
        self.line = what.worded();
    }
}

/// A chat as listed: its name and dates, without what was said.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatHead {
    /// The chat changed since its transcript was last displayed in the assistant pane.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automation_origin: Option<AutomationOrigin>,
    /// A helper's: the chat that started it, which shows it (`exchange/helpers.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The agent it's an instance of, by id, where its chat says so or it was found from the
    /// automation it ran; none: found each time ([`Session::agent_of_chat`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub id: String,
    pub title: String,
    pub created: i64,
    pub updated: i64,
    /// Older headers omit this and recover the state from the saved chat.
    pub waits_on_you: Option<bool>,
    /// Its file is sealed with a key this computer's keychain hasn't (gap 41): it can't be
    /// read here, only deleted. Found as it's read, never kept.
    #[serde(skip)]
    pub locked: bool,
    /// Listed from a locked chat's file alone: its name and dates, sealed in it, are blanks
    /// here. Kept with the list, unlike `locked`, so a run that has the key reads them from the
    /// chat again rather than taking the blanks for them (a chat dated 1970 is deleted as old).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub blank: bool,
}

/// The assistant as it runs: the chats kept, those read so far, and the questions they wait on.
#[derive(Default)]
pub struct Assistant {
    /// What it filed as messages, so the same item isn't filed twice (`changes/filing/ledger.rs`).
    filed: changes::FiledKept,
    /// The documents in the folders granted, indexed (`tools/documents.rs`). Boxed: a session is
    /// built on the stack, many at once in some tests, and this adds a pointer to each.
    documents: Box<tools::Documents>,
    /// Each chat's Chrome connection, by chat (`window/chrome.rs`).
    chrome_tabs: HashMap<String, window::ChromeLink>,
    /// Chrome's request to connect, while it waits for the person.
    chrome_ask: Option<window::ChromeAsk>,
    /// Kept scripts' Chrome actions in flight, by action: the chat, connection and operation of each.
    chrome_actions: HashMap<u64, (String, u64, mailcraft_model::job::ChromeOp)>,
    /// The chat's own Chrome tools' calls waiting for Chrome ([`tools::ChromeState`]).
    chrome: tools::ChromeState,
    browser_grants: std::collections::HashMap<u64, (String, Vec<String>)>,
    script_grants: std::collections::BTreeMap<String, mailcraft_store::plugins::Permissions>,
    plugin_rows: Option<(u64, Result<Vec<Value>, String>)>,
    panes: window::BrowserPages,
    /// Whether each local browser is ready, as last checked.
    browser_checks: window::BrowserChecks,
    visible_browser_chat: Option<String>,
    browser_ui_attached: bool,
    /// Every chat kept, newest last; read from this computer when first wanted.
    heads: Vec<ChatHead>,
    loaded: bool,
    /// When old chats were last looked for ([`Session::assistant_expire`]).
    expired_at: i64,
    /// The chats read so far, by id.
    chats: HashMap<String, Chat>,
    /// The chats changed since they were last kept, and whether the list changed.
    changed: BTreeSet<String>,
    heads_changed: bool,
    /// The question each chat waits on, by question; the steps taken since the person last
    /// said something.
    asking: HashMap<u64, String>,
    steps: HashMap<String, u32>,
    /// The chats whose reply reached a limit, by id: its model is asked once more, to sum up,
    /// with no more tools run ([`exchange`]'s `limits.rs`).
    wrapping: HashMap<String, ReplyLimit>,
    /// The chats whose reply went on to scripts or the browser, by id: the model for that
    /// takes its next steps, until the reply ends ([`exchange`]'s `switching.rs`).
    scripting: HashSet<String>,
    /// The questions summing up chats' first turns, by question: the chat, and how many turns;
    /// and the chats' turns asked about this run, by chat and how many, not asked about again.
    summarising: HashMap<u64, (String, usize)>,
    summary_tried: HashSet<(String, usize)>,
    /// Questions whose chat stopped waiting: their answers are let go as they come.
    dropped: HashSet<u64>,
    /// The scripts waiting for a message to download or an answer, by chat and call.
    scripts: HashMap<(String, String), script::Paused>,
    /// The questions scripts asked, by question: the chat and call of each.
    script_asks: HashMap<u64, (String, String)>,
    /// The calls scripts made to MCP servers, by call: the chat and call of each.
    script_mcps: HashMap<u64, (String, String)>,
    /// Kept scripts' calls to the agents' store, for the window ([`script::StoreCalls`]).
    store: script::StoreCalls,
    /// HTTP calls in flight and their entries in the AI record.
    script_http_lines: HashMap<u64, u64>,
    /// The calls to MCP servers the person approved, by call: the chat and run of each.
    mcp_approved: HashMap<u64, (String, String)>,
    /// The chat's own calls to MCP servers' tools that change nothing (`call_mcp_tool`), by
    /// call: the chat and run of each.
    mcp_reads: HashMap<u64, (String, String)>,
    /// The web's calls waiting, and the pages kept ([`tools::WebState`]).
    web: tools::WebState,
    /// The questions about pictures waiting for the model for pictures ([`tools::Seeing`]).
    seeing: tools::Seeing,
    /// What MCP servers asked while their tools ran, waiting on a model (`script/mcp/asks.rs`).
    mcp_asks: script::McpAsks,
    /// The searches waiting for search by meaning (their question's vector, or the messages
    /// likest it), by what they wait for: the chat and call of each, and how many times it
    /// waited so far ([`MEANING_WAITS_MOST`]).
    meaning_waits: HashMap<u64, Vec<(String, String, u8)>>,
    /// The scripts kept, once read ([`Session::kept_load`]).
    kept: Option<Vec<script::KeptScript>>,
    /// The skills kept, once read ([`Session::skills_load`]).
    skills: Option<Vec<skills::Skill>>,
    /// How many tokens each chat's question was estimated at as it was sent, by question: set
    /// beside the server's count when the answer comes ([`Chat::counted`]).
    estimates: HashMap<u64, u64>,
    /// The automations, and what's to be told of their runs ([`automations`]).
    automations: automations::Automations,
    /// How each reply went ([`trace`]).
    traces: trace::Traces,
    /// The helpers waiting to start and at work (`exchange/helpers/running.rs`).
    helpers: exchange::Helpers,
    /// The key the chats are sealed with, and the keychain it's kept in ([`kept::Lock`]).
    lock: kept::Lock,
    /// The agents kept, once read (`kept/agents.rs`).
    agents: kept::Agents,
}

impl Assistant {
    /// A page of the chats listed ([`Assistant::listed`]) in descending creation order. The cursor
    /// remains usable when its chat is deleted.
    pub fn history_page(&self, query: &str, cursor: Option<&(i64, u64, String)>, limit: usize) -> (Vec<&ChatHead>, Option<(i64, u64, String)>) {
        let query = query.trim().to_lowercase();
        let limit = limit.clamp(1, 100);
        let boundary = cursor.map(|(created, serial, id)| (*created, *serial, id.as_str()));
        let mut rows: Vec<_> = self
            .listed()
            .filter(|h| query.is_empty() || h.title.to_lowercase().contains(&query))
            .map(|h| ((h.created, h.id.strip_prefix('c').and_then(|n| n.parse::<u64>().ok()).unwrap_or_default(), h.id.as_str()), h))
            .filter(|(key, _)| boundary.is_none_or(|end| *key < end))
            .collect();
        rows.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        let next = (rows.len() > limit).then(|| {
            let (created, serial, id) = rows[limit - 1].0;
            (created, serial, id.to_owned())
        });
        (rows.into_iter().take(limit).map(|(_, h)| h).collect(), next)
    }

    /// The chats kept, newest first.
    pub fn heads(&self) -> impl Iterator<Item = &ChatHead> {
        self.heads.iter().rev()
    }

    /// The chats the chat list shows, newest first: not those the agent was woken in for an
    /// open loop, which Open loops opens from each loop, nor helpers, which open from the chat
    /// that started them.
    pub fn listed(&self) -> impl Iterator<Item = &ChatHead> {
        self.heads().filter(|h| h.automation_origin != Some(AutomationOrigin::Loop) && h.parent.is_none())
    }

    /// The scripts kept, once read ([`Session::assistant_scripts`] reads them).
    pub fn kept_scripts(&self) -> &[KeptScript] {
        self.kept.as_deref().unwrap_or_default()
    }

    /// The automations, once read (the window's tick reads them).
    pub fn automations(&self) -> &[Automation] {
        self.automations.list()
    }

    /// Chat `id`, if it's been read ([`Session::assistant_shown`] reads it).
    pub fn chat(&self, id: &str) -> Option<&Chat> {
        self.chats.get(id)
    }

    /// The question chat `id` waits on, if it does.
    pub fn asking(&self, id: &str) -> Option<u64> {
        self.asking.iter().find(|(_, c)| *c == id).map(|(q, _)| *q)
    }

    /// Whether question `q` is a chat's or its script's (asked or let go).
    pub(crate) fn owns(&self, q: u64) -> bool {
        self.asking.contains_key(&q) || self.dropped.contains(&q) || self.script_asks.contains_key(&q)
    }

    /// Chat `id`'s reply begins again (the person said something, or asked again): its steps
    /// are counted anew, and it begins on the chat's own model.
    fn steps_anew(&mut self, id: &str) {
        self.steps.remove(id);
        self.wrapping.remove(id);
        self.scripting.remove(id);
    }

    /// Whether question `q` was let go: its chat stopped or deleted.
    pub(crate) fn let_go(&self, q: u64) -> bool {
        self.dropped.contains(&q)
    }
}
