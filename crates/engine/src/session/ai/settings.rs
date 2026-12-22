//! What the person set up for MailCraft's AI: the models it may ask (profiles), which one does
//! each kind of work, and how far each account's mail may go. Kept with the other settings; a
//! profile's key is in the keychain, never here.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use mailcraft_model::{AiEffort, AiEndpoint};
use serde::{Deserialize, Serialize};

mod always;
mod chrome;
mod folders;
mod instructions;
mod secrets;
mod web;

pub(crate) use always::commands as always_commands;
pub use chrome::ChromeFiles;
pub(crate) use chrome::commands as chrome_commands;
pub(crate) use folders::commands as folder_commands;
pub use folders::{SAVE_FOLDERS_MOST, SaveFolder, SaveMode};
pub use instructions::{STANDING_MOST, StandingInstructions};
pub(crate) use instructions::{Standing, commands as standing_commands};
#[doc(hidden)]
pub use secrets::credentials_against;
pub use secrets::{NamedSecret, SECRET_HOSTS_MOST, SECRETS_MOST, secret_name_ok};
pub(crate) use secrets::{commands as secret_commands, looks as credential_looks, suggested as secret_suggested};
pub(crate) use web::{commands as web_commands, web_shown};

/// Sections on the standalone AI settings rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiSection {
    Models,
    Tasks,
    Accounts,
    Spending,
    Assistant,
    Memory,
    Automations,
    /// What MailCraft's AI may do without asking (`crate::allowing`).
    Allowed,
    Library,
    Record,
}

impl AiSection {
    pub const ALL: [Self; 10] = [
        Self::Models,
        Self::Tasks,
        Self::Accounts,
        Self::Spending,
        Self::Assistant,
        Self::Memory,
        Self::Automations,
        Self::Allowed,
        Self::Library,
        Self::Record,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Models => "Models",
            Self::Tasks => "Tasks",
            Self::Accounts => "Accounts",
            Self::Spending => "Spending",
            Self::Assistant => "Assistant",
            Self::Memory => "Memory",
            Self::Automations => "Automations",
            Self::Allowed => "Always allowed",
            Self::Library => "Library",
            Self::Record => "Record",
        }
    }
}

/// A kind of work a profile does; each AI feature names the one it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiTask {
    /// Writing, summarising, research: the best model set up.
    Chat,
    /// Small, quick choices: triage, routing, whether a message needs an answer.
    Decision,
    /// Pictures: a model that sees them. None chosen, the one for questions (many see them).
    Vision,
    /// Search by meaning: an embedding model, never one chosen for it by default (it reads all
    /// of an account's mail) nor one it falls back to (another model's vectors can't be
    /// compared with its own).
    Meaning,
    /// Scripts and the browser in a chat: once a reply writes, checks or runs a script, or
    /// drives Chrome, this model takes its next steps (`assistant/exchange/switching.rs`). None
    /// chosen, the chat's own model goes on.
    Scripting,
}

impl AiTask {
    pub const ALL: [AiTask; 5] = [AiTask::Chat, AiTask::Decision, AiTask::Vision, AiTask::Meaning, AiTask::Scripting];

    pub fn code(self) -> &'static str {
        match self {
            AiTask::Chat => "chat",
            AiTask::Decision => "decision",
            AiTask::Vision => "vision",
            AiTask::Meaning => "meaning",
            AiTask::Scripting => "scripting",
        }
    }

    pub fn from_code(s: &str) -> Option<AiTask> {
        AiTask::ALL.into_iter().find(|t| t.code() == s)
    }
}

/// How far an account's mail may go to a model. An account not given one sends none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiReach {
    /// To models on this computer or its own network alone ([`AiProfile::local`]).
    Local,
    /// To any model set up, a cloud provider's too.
    Any,
}

/// The longest a profile may let one reply of the assistant go on by itself, in minutes: a day.
pub const REPLY_MINUTES_MOST: u32 = 24 * 60;

/// A model MailCraft may ask, as the person named it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiProfile {
    /// `p1`, `p2`…: also the name its key is kept under in the keychain.
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub endpoint: AiEndpoint,
    /// A key is kept in the keychain for it.
    pub has_key: bool,
    /// The longest answer it's asked for, in tokens.
    pub max_tokens: u32,
    /// What it takes in at once, in tokens (0: [`CONTEXT_AT_FIRST`](super::CONTEXT_AT_FIRST)):
    /// the assistant's chats are fitted into it.
    #[serde(skip_serializing_if = "is_zero")]
    pub context: u32,
    /// The share of the room a chat leaves in its context, in percent, that it's compacted at
    /// (from [`COMPACT_AT_LEAST`](super::COMPACT_AT_LEAST) to
    /// [`COMPACT_AT_MOST`](super::COMPACT_AT_MOST)); none:
    /// [`COMPACT_AT_FIRST`](super::COMPACT_AT_FIRST).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact_at: Option<u8>,
    /// What its server said of how much the model takes in (fork issue 146), at the address
    /// and model it has; none: not asked yet, or another address or model since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<mailcraft_model::ModelLimits>,
    /// The profile asked instead when this one can't be reached or refuses (one on this
    /// computer, say).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    /// Its temperature, in hundredths (0 to 200); none: the model's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<u16>,
    /// How much it thinks before it answers; none: as the model does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<AiEffort>,
    /// The most tokens it may use in a calendar month, its questions' and answers'; none: no
    /// limit. Past it, the model it falls back to is asked instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<u64>,
    /// The most tokens it may use in a day, in local time; none: no limit. Past it, as past its
    /// monthly budget.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daily: Option<u64>,
    /// What it costs, as the person gave it (never looked up); none: not known, and only its
    /// tokens are counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prices: Option<super::AiPrices>,
    /// The most it may cost in a calendar month, and in a day, in millionths of the currency
    /// its prices are in; none: no limit. Past either, as past its budgets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spend_month: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spend_day: Option<u64>,
    /// The most one reply of the assistant may cost by its answers, in millionths: past it,
    /// the reply stops and says so, as past its steps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spend_reply: Option<u64>,
    /// The longest one reply of the assistant goes on by itself with it, in minutes (up to
    /// [`REPLY_MINUTES_MOST`]), since the person last said or decided something; none: as
    /// [`AiProfile::reply_seconds`] says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_minutes: Option<u32>,
    /// The assistant may run scripts it writes with it (code mode): off until the person turns
    /// it on.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub scripts: bool,
    /// Not a model but an outside agent, whose script reads every account (`script.run`), as
    /// the agent's own commands do: made in code alone, never read from the settings.
    #[serde(skip)]
    pub(crate) agent: bool,
    /// Applies only to the transient profile used while running a scoped plugin.
    #[serde(skip)]
    pub(crate) plugin_accounts: Option<BTreeSet<String>>,
    /// Applies only to a transient profile: the accounts whose mail it may read, and no other.
    /// A helper chat's (`assistant/exchange/helpers.rs`), never more than its parent's; and the
    /// model for scripts and the browser's in a chat (`assistant/exchange/switching.rs`), never
    /// more than the chat's own model's.
    #[serde(skip)]
    pub(crate) only_accounts: Option<BTreeSet<String>>,
    /// Applies only to the transient profile a conversation of one of MailCraft's own agents asks
    /// (`assistant/kept/agents/applying.rs`): what that agent may read and call.
    #[serde(skip)]
    pub(crate) blueprint: Option<BlueprintScope>,
}

/// What an agent lets the model its conversation asks read and call, where it's less than the
/// settings allow.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BlueprintScope {
    /// The agent's name, for a refusal to say whose grant is missing.
    pub(crate) agent: String,
    /// The accounts whose mail it may read; none: whatever the settings allow.
    pub(crate) accounts: Option<BTreeSet<String>>,
    /// The MCP servers it may call, by name; none: whatever the settings allow.
    pub(crate) mcp: Option<BTreeSet<String>>,
}

impl AiProfile {
    /// What it takes in at once, in tokens: its own, or else [`AiProfile::automatic`]; never
    /// more than its server takes ([`AiProfile::ceiling`]).
    pub fn takes_in(&self) -> u32 {
        let wanted = if self.context > 0 { self.context } else { self.automatic() };
        self.ceiling().map_or(wanted, |most| wanted.min(most))
    }

    /// What it takes in when the person sets nothing: as its server says (llama.cpp's own
    /// setting, an Ollama model's own `num_ctx`), else what the model was made for up to
    /// [`CONTEXT_AUTO_MOST`](super::CONTEXT_AUTO_MOST) (more could fill the memory), else
    /// [`CONTEXT_AT_FIRST`](super::CONTEXT_AT_FIRST).
    pub fn automatic(&self) -> u32 {
        let l = self.limits.unwrap_or_default();
        l.server.or(l.trained.map(|t| t.min(super::CONTEXT_AUTO_MOST))).unwrap_or(super::CONTEXT_AT_FIRST)
    }

    /// The most its server takes in, as it said: a llama.cpp server's setting, for every
    /// request; else what the model was made for. None: not known.
    pub fn ceiling(&self) -> Option<u32> {
        self.limits.and_then(|l| if l.fixed { l.server } else { l.trained })
    }

    /// The share of the room a chat leaves in its context, in percent, that the chat is
    /// compacted at: its own, kept within the bounds a damaged settings file could break, or
    /// [`COMPACT_AT_FIRST`](super::COMPACT_AT_FIRST).
    pub fn compacts_at(&self) -> u8 {
        self.compact_at.map_or(super::COMPACT_AT_FIRST, |n| n.clamp(super::COMPACT_AT_LEAST, super::COMPACT_AT_MOST))
    }

    /// The longest one reply of the assistant goes on by itself with it, in seconds: as the
    /// person set it, else [`REPLY_SECONDS_LOCAL`](super::REPLY_SECONDS_LOCAL) for a model on
    /// this computer or its network (slower), [`REPLY_SECONDS_MOST`](super::REPLY_SECONDS_MOST)
    /// for a cloud provider's.
    pub fn reply_seconds(&self) -> i64 {
        match self.reply_minutes {
            Some(m) => i64::from(m).saturating_mul(60),
            None if self.local() => super::REPLY_SECONDS_LOCAL,
            None => super::REPLY_SECONDS_MOST,
        }
    }

    /// Whether its server is on this computer or its own network: a loopback, private or
    /// link-local address, `localhost`, or a `.local` name. Anything else is taken for a third
    /// party's, whatever it's called.
    pub fn local(&self) -> bool {
        local_url(&self.endpoint.url)
    }
}

/// The longest the person can keep chats for, in days ([`AiPrefs::chats_days`]): a hundred years.
pub const CHATS_DAYS_MOST: u32 = 36_500;

/// MailCraft's AI as set up. Empty at first: nothing is asked until the person adds a model and
/// lets an account's mail go to it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiPrefs {
    pub profiles: Vec<AiProfile>,
    /// The profile each kind of work goes to (none named: the first profile).
    pub uses: BTreeMap<AiTask, String>,
    /// How far each account's mail may go, by account id.
    pub accounts: BTreeMap<String, AiReach>,
    /// Models on this computer or its network alone, whatever an account allows: nothing goes
    /// to a cloud provider, a test included.
    pub local_only: bool,
    /// Public HTTPS access requires explicit consent, including after upgrading from an allowlist.
    pub script_web_enabled: bool,
    /// A blocked domain covers its subdomains as well.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub script_blocked_hosts: Vec<String>,
    /// The browser stays disconnected until the person enables its debugging endpoint.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub script_browser_on: bool,
    /// An unset default uses the bundled CEF provider.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script_browser_endpoint: Option<mailcraft_model::job::BrowserTarget>,
    /// A second local browser explicitly configured for individual chats.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script_browser_alternate: Option<mailcraft_model::job::BrowserTarget>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub script_browser_alternate_off: bool,
    /// Chats with the assistant are deleted once they're this many days old (since they last
    /// changed), with the mail they hold; 0: kept until the person deletes them.
    #[serde(skip_serializing_if = "is_zero")]
    pub chats_days: u32,
    /// The MCP servers whose tools its scripts may call (`servers.rs`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mcp: Vec<super::McpServer>,
    /// Mail arriving in an Inbox is read by the model for quick decisions and marked when it
    /// needs the person (`needs_me.rs`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub needs_me: bool,
    /// Mail arriving in an Inbox is read by the model for quick decisions, and what it suggests
    /// kept for the person to apply (`triage/suggestions.rs`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub triage: bool,
    /// When the digest is made by itself (`digest.rs`), the language it's written in, and the
    /// one account whose mail it goes over (none: every account's).
    #[serde(skip_serializing_if = "super::DigestWhen::is_off")]
    pub digest: super::DigestWhen,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest_language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest_account: Option<String>,
    /// How the person writes, given with each email written for them (`style.rs`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub style: String,
    /// The accounts whose mail that needs the person gets replies drafted (`drafting.rs`).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub auto_drafts: BTreeSet<String>,
    /// The changes the assistant and automations may make without asking (`crate::allowing`):
    /// at most [`RULES_MOST`](crate::allowing::RULES_MOST), each for accounts named one by one.
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::allowing::rules_read")]
    pub always: Vec<crate::allowing::AllowRule>,
    /// Always allow paused: every change is asked, the rules kept.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub always_paused: bool,
    /// MailCraft's AI may not remember (`memory/`): on by default, what it remembers being the
    /// person's to see, change and undo. What's remembered is kept either way.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub memory_off: bool,
    /// Minutes the agent's messages in an open loop wait in the Outbox, to be cancelled, before
    /// they go ([`AiPrefs::agent_send_hold`]); 0: as it starts.
    #[serde(skip_serializing_if = "is_zero")]
    pub agent_send_hold_mins: u32,
    /// The agent sends nothing without asking, whatever a conversation's approval allows.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub agent_sending_paused: bool,
    /// The accounts whose new mail the model for quick decisions reads for commitments
    /// (`loops/commitments.rs`), where their mail may go to it: none until the person turns one on.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub commitments: BTreeSet<String>,
    /// The assistant may not hand parts of its work to helpers (`delegate`): on by default
    /// (owner decision 13), their spending counted against the chat that started them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub helpers_off: bool,
    /// The provider the assistant searches the web through (`settings/web.rs`): none until the
    /// person picks one and adds its key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_search: Option<mailcraft_model::WebProvider>,
    /// The assistant may fetch web pages by their links: off until the person turns it on.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub web_fetch: bool,
    /// The search providers whose key is kept in the keychain (never the key).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub web_keys: Vec<mailcraft_model::WebProvider>,
    /// Files downloaded in Chrome into a chat, and a chat's files uploaded there
    /// (`settings/chrome.rs`): on sites the chat approved unless the person says otherwise.
    #[serde(skip_serializing_if = "ChromeFiles::is_default")]
    pub chrome_downloads: ChromeFiles,
    #[serde(skip_serializing_if = "ChromeFiles::is_default")]
    pub chrome_uploads: ChromeFiles,
    /// The folders the assistant may save the chat's files into (`settings/folders.rs`): none
    /// until the person adds one.
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "folders::folders_in")]
    pub save_folders: Vec<SaveFolder>,
    /// Forms submitted in Chrome (a submit button clicked, Enter in a form): on sites the chat
    /// approved unless the person says otherwise (owner decision, 2026-12-21).
    #[serde(skip_serializing_if = "ChromeFiles::is_default")]
    pub chrome_forms: ChromeFiles,
    /// The secrets kept for scripts (`settings/secrets.rs`): each one's name and the hosts it
    /// may go to. Their values are in the keychain alone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<NamedSecret>,
    /// Each automation kept before there were agents was given one (`crate::blueprints`): set
    /// once the agents' file and the automations are both kept, so an agents' file missing
    /// after that is one lost, not one never made.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub agents_migrated: bool,
}

impl AiPrefs {
    /// Seconds the agent's messages in an open loop wait in the Outbox before they go: 5
    /// minutes unless the person chose 1 to 60.
    pub fn agent_send_hold(&self) -> i64 {
        use mailcraft_model::loops::{HOLD_MINS, HOLD_MINS_DEFAULT};
        let mins = if self.agent_send_hold_mins == 0 { HOLD_MINS_DEFAULT } else { self.agent_send_hold_mins };
        i64::from(mins.clamp(*HOLD_MINS.start(), *HOLD_MINS.end())).saturating_mul(60)
    }

    /// Address shown in settings, also when the browser is turned off.
    pub fn browser_endpoint(&self) -> mailcraft_model::job::BrowserTarget {
        self.script_browser_endpoint.clone().unwrap_or(mailcraft_model::job::BrowserTarget::Cef)
    }

    /// Recheck saved data before allowing a connection.
    pub fn active_browser_endpoint(&self) -> Option<mailcraft_model::job::BrowserTarget> {
        let addr = self.browser_endpoint();
        (self.script_browser_on && (addr != mailcraft_model::job::BrowserTarget::ChromeTab || cfg!(target_os = "macos"))).then_some(addr)
    }

    pub fn chat_browser_endpoint(&self, alternate: bool) -> Option<mailcraft_model::job::BrowserTarget> {
        let default = self.active_browser_endpoint()?;
        if alternate { self.alternate_browser() } else { Some(default) }
    }

    pub fn browser_for_chat(&self, chat: &super::Chat) -> Option<mailcraft_model::job::BrowserTarget> {
        self.browser_for_selection(chat.alternate_browser, chat.browser_override.clone())
    }

    pub(super) fn browser_for_selection(
        &self,
        alternate: bool,
        pinned: Option<mailcraft_model::job::BrowserTarget>,
    ) -> Option<mailcraft_model::job::BrowserTarget> {
        let default = self.active_browser_endpoint()?;
        match pinned {
            Some(target) => self.browser_available(&target).then_some(target),
            None if alternate => self.alternate_browser(),
            None => Some(default),
        }
    }

    pub fn browser_available(&self, target: &mailcraft_model::job::BrowserTarget) -> bool {
        use mailcraft_model::job::BrowserTarget;
        match target {
            BrowserTarget::ChromeTab => cfg!(target_os = "macos"),
            BrowserTarget::Mcp(name) => self.mcp.iter().any(|s| s.on && s.name == *name),
            BrowserTarget::AgentBrowser | BrowserTarget::Cef if matches!(self.browser_endpoint(), BrowserTarget::Mcp(_)) => true,
            _ => *target == self.browser_endpoint() || self.alternate_browser().as_ref() == Some(target),
        }
    }

    pub fn alternate_browser(&self) -> Option<mailcraft_model::job::BrowserTarget> {
        use mailcraft_model::job::BrowserTarget;
        self.script_browser_alternate.clone().or_else(|| {
            (!self.script_browser_alternate_off).then_some(match self.browser_endpoint() {
                BrowserTarget::ChromeTab | BrowserTarget::AgentBrowser | BrowserTarget::Mcp(_) => BrowserTarget::Cef,
                BrowserTarget::Cef | BrowserTarget::Endpoint(_) => BrowserTarget::AgentBrowser,
            })
        })
    }

    pub fn is_empty(&self) -> bool {
        *self == AiPrefs::default()
    }

    pub fn profile(&self, id: &str) -> Option<&AiProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// How far mail of `account` may go (`None`: no mail goes, as in a test), or `None` when
    /// none of its mail may go to a model.
    pub fn reach(&self, account: Option<&str>) -> Option<AiReach> {
        let reach = match account {
            Some(a) => *self.accounts.get(a)?,
            None => AiReach::Any,
        };
        Some(if self.local_only { AiReach::Local } else { reach })
    }

    /// Whether what MailCraft's AI holds of `account`'s mail (none: no mail) may go to MCP
    /// server `server`: one on this computer or its network wherever mail may go to a model,
    /// one elsewhere only where it may go to any.
    pub fn allows_server(&self, server: &super::McpServer, account: Option<&str>) -> bool {
        match self.reach(account) {
            Some(AiReach::Any) => true,
            Some(AiReach::Local) => server.local(),
            None => false,
        }
    }

    /// Whether `profile` may be asked about mail of `account`.
    pub fn allows(&self, profile: &AiProfile, account: Option<&str>) -> bool {
        // A helper reads no account beyond its own, nor the model for scripts beyond its chat's
        // own model's (a question holding no mail either may ask).
        if profile.only_accounts.as_ref().is_some_and(|ids| account.is_some_and(|id| !ids.contains(id))) {
            return false;
        }
        if profile.plugin_accounts.as_ref().is_some_and(|ids| account.is_none_or(|id| !ids.contains(id))) {
            return false;
        }
        // An agent's conversation reads no account beyond those the person ticked for it.
        let ticked = profile.blueprint.as_ref().and_then(|b| b.accounts.as_ref());
        if ticked.is_some_and(|ids| account.is_some_and(|id| !ids.contains(id))) {
            return false;
        }
        if profile.agent {
            return true;
        }
        match self.reach(account) {
            Some(AiReach::Any) => true,
            Some(AiReach::Local) => profile.local(),
            None => false,
        }
    }

    /// Whether `profile` may be asked about mail of every one of `accounts` (none: a question
    /// that holds no mail).
    pub fn allows_all(&self, profile: &AiProfile, accounts: &[String]) -> bool {
        if accounts.is_empty() { self.allows(profile, None) } else { accounts.iter().all(|a| self.allows(profile, Some(a))) }
    }

    /// `from`, or the first along its fallbacks allowed mail of every one of `accounts`, past
    /// those in `spent` (that have used their budget).
    pub fn allowed_for_all<'a>(&'a self, from: &'a AiProfile, accounts: &[String], spent: &super::budget::Spent) -> Option<&'a AiProfile> {
        let mut seen: Vec<&str> = Vec::new();
        let mut at = Some(from);
        while let Some(p) = at.filter(|p| !seen.contains(&p.id.as_str())) {
            if self.allows_all(p, accounts) && !spent.contains_key(&p.id) {
                return Some(p);
            }
            seen.push(&p.id);
            at = p.fallback.as_deref().and_then(|id| self.profile(id));
        }
        None
    }

    /// The profile `task` goes to for mail of `account`: the one named for it, or the first,
    /// or else along their fallbacks the first that's allowed and not in `spent` (that have used
    /// their budget). Search by meaning's goes to the one named for it alone. Why none, when
    /// none is.
    pub fn route(&self, task: AiTask, account: Option<&str>, spent: &super::budget::Spent) -> Result<&AiProfile, String> {
        if self.reach(account).is_none() {
            return Err("MailCraft's AI is off for this account: choose a model access level in AI settings › Accounts".into());
        }
        let chosen = |task| self.uses.get(&task).and_then(|id| self.profile(id));
        if task == AiTask::Meaning {
            let Some(p) = chosen(task) else { return Err("no model is chosen for search by meaning: AI settings".into()) };
            return match spent.get(&p.id) {
                Some(used) => Err(format!("{} has used its {used}", p.name)),
                None if self.allows(p, account) => Ok(p),
                None => Err(format!("{} isn't on this computer or its network, and this mail goes only to a model that is", p.name)),
            };
        }
        // The first: not search by meaning's (an embedding model answers no question), unless
        // it's the only one.
        let embeds = self.uses.get(&AiTask::Meaning);
        let first_model = || self.profiles.iter().find(|p| Some(&p.id) != embeds).or_else(|| self.profiles.first());
        // None chosen for pictures, or for scripts and the browser: the one for questions.
        let as_chat = matches!(task, AiTask::Vision | AiTask::Scripting);
        let first = chosen(task).or_else(|| as_chat.then(|| chosen(AiTask::Chat)).flatten()).or_else(first_model);
        let Some(first) = first else { return Err("no model is set up: add one in AI settings".into()) };
        self.allowed_from(first, account, spent).ok_or_else(|| {
            if let Some(used) = spent.get(&first.id) {
                format!("{} has used its {used}, and no model it falls back to may have this mail", first.name)
            } else {
                format!("{} isn't on this computer or its network, and this mail goes only to a model that is", first.name)
            }
        })
    }

    /// `from`, or the first allowed along its fallbacks (each profile tried once), past those in
    /// `spent`.
    pub fn allowed_from<'a>(&'a self, from: &'a AiProfile, account: Option<&str>, spent: &super::budget::Spent) -> Option<&'a AiProfile> {
        let mut seen: Vec<&str> = Vec::new();
        let mut at = Some(from);
        while let Some(p) = at.filter(|p| !seen.contains(&p.id.as_str())) {
            if self.allows(p, account) && !spent.contains_key(&p.id) {
                return Some(p);
            }
            seen.push(&p.id);
            at = p.fallback.as_deref().and_then(|id| self.profile(id));
        }
        None
    }
}

/// Whether a web address's host is this computer or its own network ([`AiProfile::local`]).
pub fn local_url(url: &str) -> bool {
    let rest = url.trim();
    let rest =
        ["https://", "http://"].iter().find_map(|s| rest.get(..s.len()).filter(|h| h.eq_ignore_ascii_case(s)).and_then(|_| rest.get(s.len()..)));
    let Some(rest) = rest else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return false;
    }
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => authority.rsplit_once(':').map_or(authority, |(h, _)| h),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        Ok(IpAddr::V6(v6)) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            None => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
        },
        Err(_) => false,
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}
