//! MailCraft engine: the session and its commands.
//!
//! **Everything is a command.** Each user-visible action is a [`CommandSpec`] with a stable id
//! (`mail.reply`, `folder.open`), a label, its place in the UI, a default shortcut, a params
//! description and a `run` function. The toolbar, menus, shortcuts, the CLI and agents all call
//! [`Session::run`].
//!
//! **Sans-I/O.** The session reads the local cache ([`Store`]) but never touches the network: it
//! queues [`Job`]s ([`Session::take_jobs`]) and applies the [`Event`]s that come back
//! ([`Session::apply`]). The desktop app connects the two to `mailcraft-net`'s worker pool; tests
//! script the events directly.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod agent_catalog;
pub mod agents;
pub mod allowing;
pub mod backup;
pub mod blueprints;
pub mod chat_seal;
pub mod cmd;
mod deals;
pub mod hub;
pub mod loops;
pub mod policy;
pub mod sample;
mod session;
pub mod toolbar;

use std::collections::HashMap;

use serde_json::Value;

pub use agents::agents_params;
pub use cmd::asking::{AgentRule, Begins};
pub use mailcraft_mime as mime;
pub use mailcraft_model as model;
pub use mailcraft_pgp as pgp;
/// The paper PDFs are laid out on ([`Session::print_paper`]).
pub use mailcraft_print::Paper;
/// A title cut to a narrow box at whole words: the Schedule view's and the printed calendar's.
pub use mailcraft_print::whole_words;
pub use mailcraft_smime as smime;
pub use mailcraft_store as store;
pub use session::camel as setting_key;
/// What MailCraft's AI remembers for the person: the memory book, its writes and its privacy rule.
pub use session::memory;
pub use session::{
    ACCENTS, AI_LOG_KEPT, ARRANGE_HEADINGS, ASSISTANT_LINK, ASSISTANT_WIDTH, AboutKind, AboutMessage, AccountCheck, AccountState, AgeUnit,
    AiLogEntry, AiPrefs, AiPrices, AiProfile, AiReach, AiSection, AiState, AiTask, AiTest, AiTokens, AlreadyThere, ArchiveRule, Arrange, Assistant,
    AssistantPane, AutoArchive, Automation, AutomationOrigin, AutomationReport, AutomationRun, AutomationWhen, Automations, BACKUP_RETRY_AFTER_S,
    BACKUP_START_AFTER_S, BROWSER_STEPS_MOST, BY_ORGANISATION, BackingUp, BackupChange, BackupEnded, Backups, BodyWork, BrowserPane, BudgetUsed,
    CHAT_FILES_BYTES_MOST, CHAT_FILES_MOST, COLUMN_WIDTH, COMPACT_AT_FIRST, COMPACT_AT_LEAST, COMPACT_AT_MOST, COMPACT_FALL, CONTEXT_AT_FIRST,
    CONTEXT_AUTO_MOST, CONTEXT_ITEMS_MOST, CONTEXT_QUOTE_MOST, CardSearch, Changes, Chat, ChatHead, ChatStanding, ChatSummary, ChatTurn, ChromeFiles,
    Compacting, Compaction, Compose, ContactGroupMember, ContextItem, CtrlEnter, Digest, DigestWhen, Drafted, Favorite, FeedDownload, FieldFrom,
    FieldWhy, Filed, FolderArchive, FolderCopying, FolderDensity, FolderRef, Fork, HOME_BUTTONS, HeldKey, HelperOf, IDLE_AFTER_S, INSTRUCTIONS_MOST,
    ImportState, Imports, InboxGroup, IndexPass, KEPT_BY_ORGANISATION, KeptScript, KeySource, KnownCert, KnownKey, Leaving, ListColumn, ListColumns,
    ListFilter, Lock, MONEY_MOST, MadeFile, McpSampling, McpServer, MeaningProgress, MoveTarget, NO_HELD_KEYS, NORMAL_TEXT, NOTICE_APPROVE_MOST,
    NamedSecret, NextModel, NotesOrder, Notice, ORG_SETTINGS, OpenGroups, OutboxGoing, PANICS_CAUGHT, PGP_DOC, PINNED_HEADING, PLAN_ITEM_CHARS,
    PLAN_ITEMS_MOST, PaneSection, Pending, PersonActivity, PersonFile, PersonLink, PersonMeeting, PersonPeer, PersonSearch, PersonThread,
    PgpSettings, Picture, Plan, PlanItem, PlanState, Prefs, PreparedBody, PrintTypeface, ProviderServers, Quote, REPLY_MINUTES_MOST,
    REPLY_SECONDS_LOCAL, REPLY_SECONDS_MOST, REPLY_TOKENS_MOST, RIBBON_ADDED_MOST, RIBBON_MOST, RIBBON_ROW, ROW_ACTIONS_MAX, Reach, Reactions,
    ReadInPane, Reading, ReadingPane, Recover, ReplyDid, ReplyEnd, ReplyLimit, ReplyProgress, ReplyTrace, ReportProposal, ReportSaid, ReviewItem,
    ReviewOrigin, RevocationCheck, Rewrite, RewriteHow, Row, RowAction, RuleProposal, RunEnd, RunSkip, RunState, RunsIn, SAVE_DRAFTS_MAX,
    SAVE_FOLDERS_MOST, SECRET_HOSTS_MOST, SECRETS_MOST, SKILLS_MOST, SMIME_DOC, SNOOZED_ITEMS, SOURCE_SHOWN, SPAM_FOUND_MOST, STANDING_MOST,
    STEPS_MOST, SaveFolder, SaveMode, Scheme, ScriptAgent, ScriptAuthorship, ScriptCreator, ScriptParam, ScriptReview, ScriptStoreCall, Seal,
    SearchProgress, SearchScope, SearchStats, SearchWork, Security, SendBlock, SendCheck, SendReceive, SenderAddresses, SenderMarks, SentFollowUp,
    ServerSearch, ServerTools, Session, SignInCheck, SignedBy, Skill, SkillTools, SmimeSettings, SourceView, SpamCheck, SpamCheckState, SpamFound,
    StandingInstructions, StartIn, SwipeAction, TEMPLATE_TITLE_MAX, TEXT_SIZE_RANGE, TEXT_SIZES, TRACE_DAYS, TRACES_MOST, Tail, Template, ToolRun,
    TraceEnd, TraceTool, TransferRow, TriageSuggestion, TrustedCertificate, UNDO_SEND_MAX, Undo, UndoHold, UpdateCheck, VacationState, View,
    WrittenAs, accent_code, accent_rgb, ai_server, ai_url_is_local, assistant_message_link,
    attached::{AttachedFile, FILES_MESSAGES_MOST, FILES_MOST, FileKind, FilesFilter},
    brings_events, browser_internals, card_photo, chrome_step,
    cleanup::{Cleanup, OLD_DAYS, OldMail, SenderCleanup},
    event_numbers,
    invite::{
        AnsweredInvites, Fit, Invite, InviteDay, InviteProblem, MailWords, PRINT_WORDS, PassedOn, PrintWords, Route, WaitingInvite, WaitingSearch,
        forwarding_allowed, proposals_allowed,
    },
    is_feeds_id,
    junk::{JunkList, junk_entry},
    leaving_way, money_of_text, money_said, newer_release,
    no_answer::{NO_ANSWER_DAYS, NO_ANSWER_DAYS_MAX, NO_ANSWER_FOLDER},
    parse_key,
    pim::{
        AgendaItem, CALENDAR_COLORS, CalColor, CalMode, CalendarWay, DueReminder, EVENT_HITS_MAX, EventHit, EventWhen, FREE_LENGTHS, FreeBusyState,
        GuestTimes, LDAP_CERTIFICATE_ENCRYPTED, LDAP_CERTIFICATE_NEEDED, LDAP_NAME_NEEDED, LDAP_OTHERS_MAX, LDAP_PASSWORD_NEEDED, LDAP_USER_NEEDED,
        LdapCheck, ListedTask, LocalEvents, LocalMove, Module, NoteRef, Person, RoomsState, SUBTASK_DEPTH_MAX, TASKS_CALENDAR, TODO_BAR_SPLIT,
        TODO_BAR_WIDTH, TaskHeading, TaskLine, TaskRef, TasksOrder, TasksView, TodoBar, TodoGroup, TodoItem, TodoWhat, WorkDayHoursChange,
        parse_local, side_by_side,
    },
    quick_steps::{QuickForward, QuickStep},
    search_folders::SearchFolder,
    secret_name_ok,
    server_rules::{FORWARD_PERSON_ONLY, OUTLOOK_LIST, ServerRulesState},
    signature_parts,
    suggest::{DATE_WORDS, MONTHS, SuggestKind, Suggestion},
    sweep::{SWEEP_DAYS, StandingSweep, SweepChoice, SweepOf},
    vips::{VIP_FOLDER, VIPS_MAX},
};
pub use session::{AI_PURPOSES, AiFeature, ArgShape, HISTORY_MONTHS, StepOutcome, TraceStep, UsageDay, UsageRange, UsageReport, Used};
pub use session::{AgentBox, AgentInstance, AgentProposal, AgentRun, AgentState, AgentTrigger, InstanceStanding, RunSaid};
/// Which decisions waiting for the person may be taken together, and what came of a set.
pub use session::{CapStatus, FallbackCause, ModelFallback, RunUsage};
pub use session::{
    DOC_FOLDER_FILES_MOST, DOC_TEXT_BYTES_MOST, DOC_WRITES_MOST, DOCUMENTS_MOST, DocFolderStatus, DocKind, DocWrite, DocsNotKept, IndexedDocument,
};
pub use session::{DecidedAlone, DecidedTogether, DecisionSkipped};
pub use session::{FactAmount, FactEvent, FactTask, FactTracking, Facts, STYLE_MOST, ai_reads_file, facts_from};
pub use session::{McpFieldError, McpForm, mcp_field_checked, mcp_form_checked};
#[doc(hidden)]
pub use session::{credentials_against, run_script_against, script_answer_against};

/// What `--version` prints for the program `name` (`mailcraft`, `mailcraft-cli`): its version,
/// plus the commit and date of release builds (packaging/common.sh).
pub fn version_line(name: &str) -> String {
    build_line(name, env!("CARGO_PKG_VERSION"), option_env!("MAILCRAFT_BUILD_SHA"), option_env!("MAILCRAFT_BUILD_DATE"))
}

/// [`version_line`] of a build: the commit shortened to 9 characters.
fn build_line(name: &str, version: &str, sha: Option<&str>, date: Option<&str>) -> String {
    let v = format!("{name} {version}");
    match (sha, date) {
        (Some(sha), Some(date)) if !sha.is_empty() => format!("{v} ({}, {date})", sha.get(..9).unwrap_or(sha)),
        _ => v,
    }
}

#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum CmdError {
    #[error("unknown command `{0}`")]
    Unknown(String),
    #[error("bad parameters: {0}")]
    Params(String),
    #[error("not available: {0}")]
    Disabled(String),
    #[error("{0}")]
    Failed(String),
}

impl From<mailcraft_store::StoreError> for CmdError {
    fn from(e: mailcraft_store::StoreError) -> Self {
        CmdError::Failed(e.to_string())
    }
}

pub type CmdResult = Result<Value, CmdError>;

/// A registered command.
#[derive(Clone)]
pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    /// Where it lives in the UI: `Home › Respond`, `View › Layout`…
    pub location: &'static str,
    /// Default shortcut in a portable form (`Mod+R`, `Mod+Shift+R`, `F9`). `Mod` = Ctrl, or ⌘ on macOS.
    pub shortcut: &'static str,
    /// Parameter description for agents (`{"folder": string}`).
    pub params: &'static str,
    /// `None` = enabled; `Some(reason)` = disabled.
    pub enabled: fn(&Session) -> Option<&'static str>,
    pub run: fn(&mut Session, &Value) -> CmdResult,
    /// It leaves the open message's body being got ready on another thread, where every other
    /// command waits for it: it only moves about the list (or opens another message), changes the
    /// list or the view without acting on the open message, or is about a data file (the window
    /// tells the idle policy how long it's been every half minute).
    pub leaves_body: bool,
    /// The setting it changes, as the settings name it (`autoPictures`, or the field's own name,
    /// `auto_pictures`); `""` for none. Locked by the organisation (issue #245), it's refused.
    pub setting: &'static str,
    /// It acts on the selected messages: `keys` (messages in the list shown; an AI agent's, any it
    /// reads, for [`crate::agents::KEYS_ANYWHERE`]) selects them first, as clicks would (issue #255: an agent couldn't name the messages to delete).
    pub on_selection: bool,
    /// With no `account`, it acts on the account shown (`account_or_shown`): an agent's is asked
    /// about naming that account, and acts on it whatever is shown by the time it's allowed
    /// (GHSA-j6hp-9m89-5m2c, found in review).
    pub on_shown_account: bool,
    /// It acts on the message open: `key`, when given, must be that message (an agent's is
    /// asked about naming it, and acts on no other), which is checked before any runs
    /// ([`Session::run`]). One that names its own item (`uid`) acts on that instead.
    pub on_open_message: bool,
    /// The message `key` names needn't be open: with none, it's the one open
    /// ([`CommandSpec::on_open_message_or_named`]).
    pub names_any_message: bool,
    /// With no `key`, it acts on the message in focus in the list ([`Session::message_in_focus`]):
    /// an agent's is asked about naming that one, and acts on no other.
    pub on_message_in_focus: bool,
    /// With no `folder` (and `account`), it acts on the folder shown: an agent's is asked about
    /// naming it, and acts on it whatever is shown by then (found in review).
    pub on_shown_folder: bool,
    /// What AI agents may do with it: with no mark, the user is asked every time, however agents
    /// are allowed (GHSA-j6hp-9m89-5m2c). One that's safe is marked so where it's written, with
    /// why ([`CommandSpec::agents_free`]).
    pub agents: AgentRule,
    /// Agents are asked before it runs whatever `agents` says ([`CommandSpec::asks()`]).
    pub must_ask: bool,
    /// It begins a message, with what an agent gives it or what it answers in it
    /// ([`CommandSpec::agents_begin`]).
    pub begins: Option<Begins>,
    /// Why it would be refused with these params, as things are, said before an agent's is asked
    /// about (issue #469: approved, it was refused): what it checks first, changing nothing.
    /// `None`: nothing checked first.
    pub checks: Option<fn(&Session, &Value) -> Result<(), CmdError>>,
    /// Whether MailCraft's own AI, and an Always allow rule, still ask before it runs with these
    /// params, as things are (issue #281; outside agents' own question is [`CommandSpec::agents`]
    /// and [`CommandSpec::must_ask`], which [`CommandSpec::asks()`] sets too): it sends mail or
    /// invitations to other people (a message, a reaction, automatic replies, a meeting's
    /// invitations, changes or cancellation, an answer to one); it adds or changes an account,
    /// its servers, password or addresses (a password sent elsewhere, mail copied out); it
    /// reaches the web (a calendar subscribed to, pictures shown); it changes certificates, keys
    /// or how mail is encrypted; it saves a file, or attaches one from disk; or it deletes for
    /// good. `None`: none of these. A command that does any of these is marked where it's
    /// written.
    pub asks: Option<fn(&Session, &Value) -> bool>,
    /// What it does to the person's things, for MailCraft's own AI: reads only, changes Undo
    /// puts back, or changes that last (the default). `asks` wins over it.
    pub reach: CommandReach,
}

/// What a command does to the person's things ([`CommandSpec::reach`]): whether MailCraft's own
/// AI could ever run it unasked. Only an [`CommandReach::Undoable`] one can, and only under a
/// rule the person made (`crate::allowing`); the guard tests in `allowing/reach/tests.rs` keep
/// the mark honest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommandReach {
    /// It changes nothing kept: it reads, or moves about the window.
    Reads,
    /// Each change it makes leaves an entry Undo puts back.
    Undoable,
    /// What it changes stays changed (sending, deleting for good, settings…), or it's not known
    /// to be put back: never run unasked.
    #[default]
    Lasting,
}

impl CommandReach {
    /// How [`Registry::describe`] says it.
    pub fn code(self) -> &'static str {
        match self {
            CommandReach::Reads => "reads",
            CommandReach::Undoable => "undoable",
            CommandReach::Lasting => "lasting",
        }
    }
}

fn always(_: &Session) -> Option<&'static str> {
    None
}

impl CommandSpec {
    pub const fn new(id: &'static str, label: &'static str, location: &'static str, run: fn(&mut Session, &Value) -> CmdResult) -> Self {
        CommandSpec {
            id,
            label,
            location,
            shortcut: "",
            params: "{}",
            enabled: always,
            run,
            leaves_body: false,
            setting: "",
            on_selection: false,
            on_shown_account: false,
            on_open_message: false,
            names_any_message: false,
            on_message_in_focus: false,
            on_shown_folder: false,
            agents: AgentRule::Asks,
            must_ask: false,
            begins: None,
            checks: None,
            asks: None,
            reach: CommandReach::Lasting,
        }
    }
    pub const fn key(mut self, s: &'static str) -> Self {
        self.shortcut = s;
        self
    }
    pub const fn params(mut self, p: &'static str) -> Self {
        self.params = p;
        self
    }
    /// It leaves the open message's body waiting ([`CommandSpec::leaves_body`]).
    pub const fn leaves_body(mut self) -> Self {
        self.leaves_body = true;
        self
    }
    /// What it checks before an agent's is asked about ([`CommandSpec::checks`]).
    pub const fn checks(mut self, f: fn(&Session, &Value) -> Result<(), CmdError>) -> Self {
        self.checks = Some(f);
        self
    }
    pub const fn when(mut self, f: fn(&Session) -> Option<&'static str>) -> Self {
        self.enabled = f;
        self
    }
    /// It acts on the selected messages ([`CommandSpec::on_selection`]), enabled as `f` says.
    pub const fn on_selection(mut self, f: fn(&Session) -> Option<&'static str>) -> Self {
        self.enabled = f;
        self.on_selection = true;
        self
    }
    /// With no `account`, it acts on the account shown ([`CommandSpec::on_shown_account`]).
    pub const fn on_shown_account(mut self) -> Self {
        self.on_shown_account = true;
        self
    }
    /// It acts on the message open ([`CommandSpec::on_open_message`]).
    pub const fn on_open_message(mut self) -> Self {
        self.on_open_message = true;
        self
    }
    /// It acts on the message named, open or not, or with none named on the one open.
    pub const fn on_open_message_or_named(mut self) -> Self {
        self.on_open_message = true;
        self.names_any_message = true;
        self
    }
    /// It acts on the message in focus ([`CommandSpec::on_message_in_focus`]).
    pub const fn on_message_in_focus(mut self) -> Self {
        self.on_message_in_focus = true;
        self
    }
    /// It acts on the folder shown ([`CommandSpec::on_shown_folder`]).
    pub const fn on_shown_folder(mut self) -> Self {
        self.on_shown_folder = true;
        self
    }
    /// MailCraft's own AI, and an Always allow rule, ask every time before it runs (its `asks`).
    pub const fn ai_asks(self) -> Self {
        self.asks_when(|_, _| true)
    }
    /// MailCraft's own AI, and an Always allow rule, still ask with these params, as things are
    /// (its `asks`).
    pub const fn asks_when(mut self, f: fn(&Session, &Value) -> bool) -> Self {
        self.asks = Some(f);
        self
    }
    /// It only reads ([`CommandReach::Reads`]).
    pub const fn reads(mut self) -> Self {
        self.reach = CommandReach::Reads;
        self
    }
    /// Each change it makes leaves an entry Undo puts back ([`CommandReach::Undoable`]): a guard
    /// test runs it to check.
    pub const fn undoable(mut self) -> Self {
        self.reach = CommandReach::Undoable;
        self
    }
    /// The setting it changes ([`CommandSpec::setting`]).
    pub const fn setting(mut self, key: &'static str) -> Self {
        self.setting = key;
        self
    }
}

/// All commands by id.
pub struct Registry {
    specs: Vec<CommandSpec>,
    by_id: HashMap<&'static str, usize>,
}

impl Registry {
    pub fn new(specs: Vec<CommandSpec>) -> Self {
        let by_id = specs.iter().enumerate().map(|(i, s)| (s.id, i)).collect();
        Registry { specs, by_id }
    }
    pub fn get(&self, id: &str) -> Option<&CommandSpec> {
        self.by_id.get(id).and_then(|i| self.specs.get(*i))
    }
    pub fn all(&self) -> &[CommandSpec] {
        &self.specs
    }
    /// The command list as JSON (for agents and `mailcraft-cli commands`).
    pub fn describe(&self) -> Value {
        Value::Array(
            self.specs
                .iter()
                .map(|s| {
                    let mut d = serde_json::json!({"id": s.id, "label": s.label, "location": s.location, "shortcut": s.shortcut, "params": s.params, "reach": s.reach.code()});
                    if s.on_selection {
                        d["keys"] = serde_json::json!("the messages it acts on, in the list shown: [key]; else those selected");
                    }
                    d
                })
                .collect(),
        )
    }
    /// The command bound to a shortcut, if any.
    pub fn by_shortcut(&self, key: &str) -> Option<&CommandSpec> {
        self.specs.iter().find(|s| !s.shortcut.is_empty() && s.shortcut.split(" / ").any(|k| k.eq_ignore_ascii_case(key)))
    }
}

/// Parameter helpers.
pub mod p {
    use serde_json::Value;

    use crate::CmdError;

    pub fn str<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
        v.get(k).and_then(Value::as_str)
    }
    pub fn req_str<'a>(v: &'a Value, k: &str) -> Result<&'a str, CmdError> {
        str(v, k).ok_or_else(|| CmdError::Params(format!("`{k}` (string) is required")))
    }
    pub fn u64(v: &Value, k: &str) -> Option<u64> {
        v.get(k).and_then(|x| x.as_u64().or_else(|| x.as_f64().filter(|f| *f >= 0.0 && f.is_finite()).map(|f| f as u64)))
    }
    pub fn bool(v: &Value, k: &str) -> Option<bool> {
        v.get(k).and_then(Value::as_bool)
    }
    pub fn i64(v: &Value, k: &str) -> Option<i64> {
        v.get(k).and_then(|x| x.as_i64().or_else(|| x.as_f64().filter(|f| f.is_finite() && f.abs() < 9.0e15).map(|f| f as i64)))
    }
    /// A file's bytes given as `k` (a list of numbers, 0 to 255), at most `max` of them: `None`
    /// when there's no list, "too big" as for a file named by its path (`read_capped`), and read
    /// where it is (each caller decoded its own way: one without the cap, two after a copy).
    pub fn bytes(v: &Value, k: &str, max: usize) -> Result<Option<Vec<u8>>, CmdError> {
        let Some(list) = v.get(k).and_then(Value::as_array) else { return Ok(None) };
        if list.len() > max {
            return Err(CmdError::Params(format!("`{k}` is too big")));
        }
        let not_bytes = || CmdError::Params(format!("`{k}` must be bytes"));
        list.iter().map(|b| b.as_u64().and_then(|x| u8::try_from(x).ok()).ok_or_else(not_bytes)).collect::<Result<_, _>>().map(Some)
    }
}

#[cfg(test)]
mod tests;
