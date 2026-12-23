//! AI agents in the open window (issue #255): what MailCraft's MCP server asks of it, over the
//! control channel the desktop app serves while the user lets agents in (File › Options › AI
//! agents). What reads (the agents' tools, the commands there are, what the window shows) is
//! answered at once and changes nothing. A command waits for the user, in a small window of its
//! own above the rest (a dialog being filled in stays): Allow, Always allow (that kind of change in
//! those accounts, from then on, where Undo puts it back: `always.rs`), or Deny; a proposal, which
//! the agent doesn't wait on, also Later (`proposals.rs`). What agents asked, and what came of it,
//! is listed in File › Info.

use std::collections::VecDeque;

use serde_json::{Value, json};

use crate::*;

#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
mod channels;
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
mod tables;
mod turn;

/// What agents asked lately, kept for File › Info.
const LOG_KEPT: usize = 50;
/// The most commands waiting for the user at once; past that, one is refused.
const ASKS_MAX: usize = 8;
/// The most characters of a command's params the asking window shows; past that, it says so.
const PARAMS_SHOWN: usize = 20_000;

/// The messages a question names one by one; how many more is said after them.
const SHOWN: usize = 5;

/// How the window answers a request.
#[derive(Debug, PartialEq)]
pub enum AgentAnswer {
    /// Answered.
    Now(Result<Value, String>),
    /// Waits for the user: [`MailApp::agent_decisions`] gives its answer under this ticket.
    Asking(u64),
}

/// A command an agent asked to run, waiting for the user.
#[derive(Clone)]
pub struct AgentAsk {
    pub ticket: u64,
    pub command: String,
    pub label: &'static str,
    pub params: Value,
    /// The params as the asking window shows them, made once.
    pub shown: String,
    /// What it's about, in words, made once ([`MailApp::described`]).
    pub about: Vec<String>,
    /// The details are shown at once: a script the person reads before answering.
    pub open: bool,
    /// Who asked, as the agent says, and how: after arriving mail woke it, or as a proposal.
    pub(crate) origin: Origin,
    /// The rule Always allow would add for agents outside MailCraft (`always.rs`): none where
    /// Undo couldn't put it back, and the asking window offers no Always allow.
    pub(crate) offer: Option<mailcraft_engine::allowing::Offer>,
    /// A proposal the person put off (Later): out of the asking window, still waiting in File ›
    /// Options › AI agents.
    pub(crate) later: bool,
    claim: std::sync::Arc<dyn Fn() -> bool + Send + Sync>,
    /// What it acts on that could change while it waits, as the user was asked
    /// ([`MailApp::agent_binding`]). Changed by Allow, or `about` worded otherwise by then, it
    /// isn't run but asked about again.
    pub binds: String,
    /// Asked again: what it acts on changed after the user was asked.
    pub changed: bool,
    /// When it was first shown asked again, at the window's time: Allow waits [`ALLOW_HOLD`].
    pub held_from: Option<f64>,
}

/// An agent session as the window names it: the name it gave itself, or its number.
pub(crate) fn agent_who(session: i64, agent: &str) -> String {
    let agent = agent.trim();
    if agent.is_empty() { tf!("Session {id}", id = session) } else { agent.to_string() }
}

/// A reviewer's verdict on an agent's script draft, in words.
pub(crate) fn verdict_words(verdict: &str) -> &'static str {
    match verdict {
        "keep" => tl!("Keep it"),
        "change" => tl!("Needs changes"),
        "reject" => tl!("Don't keep it"),
        _ => tl!("Not known"),
    }
}

/// How an ask is shown: its details, what it's about in words, and whether the details are open.
struct Shown {
    text: String,
    about: Vec<String>,
    open: bool,
}

#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
mod scripts;
#[cfg(not(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64"))))]
impl MailApp {
    fn agent_script_ended(&mut self, _command: &str, _params: &Value) {}
}

/// Why the agents' store refused to open, when it can say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentStoreRefusal {
    /// A newer MailCraft saved it.
    Newer,
    /// It was made on a computer with another kind of processor.
    OtherMachine,
    /// It couldn't be moved to this version's layout and was left as it was.
    UpgradeFailed,
    /// Its files are another PostgreSQL version's than the one MailCraft has.
    OtherVersion,
}

/// What an agent asked, and what came of it.
#[derive(Clone, Debug)]
pub struct AgentLogLine {
    pub at: i64,
    /// The tool, or the command's id.
    pub what: String,
    pub outcome: AgentOutcome,
    /// It ran without the person being asked, and what let it (fork issue 188).
    pub unasked: Option<Unasked>,
}

/// What let an agent's command run without asking: both are the person's, listed with Forget
/// under File › Options › AI agents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unasked {
    /// It's on the list of commands agents run without asking.
    Listed,
    /// An Always allow rule for outside agents covers the change.
    Rule,
}

impl Unasked {
    /// As the log says it, after what came of the command.
    pub fn text(self) -> &'static str {
        match self {
            Unasked::Listed => tl!("Without asking: it's on your list"),
            Unasked::Rule => tl!("Without asking: your rule covers it"),
        }
    }
}

/// What came of an agent's request.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentOutcome {
    /// Read; nothing changed.
    Read,
    /// The command ran.
    Ran,
    /// The user didn't allow it.
    Denied,
    /// It failed: why, as the engine said.
    Failed(String),
}

impl AgentOutcome {
    /// As File › Info says it.
    pub fn text(&self) -> String {
        match self {
            AgentOutcome::Read => tl!("Looked, changed nothing").to_string(),
            AgentOutcome::Ran => tl!("Ran").to_string(),
            AgentOutcome::Denied => tl!("You didn't allow it").to_string(),
            AgentOutcome::Failed(why) => tf!("Didn't run: {why}", why = why),
        }
    }
}

/// What agents asked of the window, and what's waiting.
#[derive(Default)]
pub struct Agents {
    pub(crate) directory: super::agent_directory::Directory,
    pub(crate) asks: Vec<AgentAsk>,
    /// Asks answered in the assistant's Waiting for you (ticket, allow, always), as the asking
    /// window answers them, next frame.
    pub(crate) answered: Vec<(u64, bool, bool)>,
    decided: Vec<(u64, Result<Value, String>)>,
    pub(crate) log: VecDeque<AgentLogLine>,
    next: u64,
    /// The ask last brought to the user's attention.
    announced: u64,
    /// The ask whose Always allow was pressed: what it would allow from now on is said in the
    /// asking window before it's made (fork issue 188).
    granting: Option<u64>,
    /// The ask in front last frame, and since when, at the window's time: Allow waits
    /// [`ALLOW_HOLD`] after another comes to the front (found in review: a double-click on one
    /// allowed the next).
    front: u64,
    front_since: f64,
    /// Commands run whose answer is the server's, awaited ([`SETTLES`]).
    settling: Vec<Settling>,
    /// Proposals agents made, waiting or decided ([`proposals`]).
    pub(crate) proposals: proposals::Proposals,
    /// What agents made unasked under Always allow this hour ([`always`]).
    tally: mailcraft_engine::agents::always::HourTally,
    /// Agents' script drafts the person kept (`Some(true)`), rejected (`Some(false)`) or never
    /// answered (`None`), for the agents' store to record.
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    script_settles: Vec<(i64, Option<bool>)>,
    /// While an agent's command is asked about or run, the message the user had at hand
    /// ([`MailApp::in_agents_turn`]).
    users_message: Option<u64>,
}

/// A command that asks a server, answering `pending` (issue #255: an agent was given only that):
/// its answer is what it reads with `refresh` false, once that isn't pending any more.
const SETTLES: [&str; 2] = ["rules.server", "account.vacation"];
/// How long a server's answer is awaited, in seconds.
const SETTLE_WAIT: f64 = 60.0;

/// How long Allow waits, in seconds, when a question comes back changed: a second click of the
/// first Allow isn't taken for an answer to it (found in review).
const ALLOW_HOLD: f64 = 1.0;

/// A command run whose answer is awaited from the server.
#[derive(Clone, Debug)]
struct Settling {
    ticket: u64,
    command: String,
    params: Value,
    /// When it was first looked at (the window's clock), once it has been.
    since: Option<f64>,
}

/// A reply's error, refused because agents are off.
pub const AGENTS_OFF: &str = "AI agents are turned off in MailCraft: File › Options › AI agents › Let AI agents use MailCraft";

fn store_action(method: &str) -> Option<&'static str> {
    match method {
        "agents.scratchWrite" => Some("Change agent scratch data"),
        "agents.sessionCreate" => Some("Create an agent session"),
        "agents.memberSet" => Some("Change access to the entire group transcript"),
        "agents.messageAcknowledge" => Some("Mark agent messages as read"),
        "agents.messageSend" => Some("Send an agent message"),
        "agents.conversationCreate" => Some("Create an agent conversation"),
        "agents.scriptWrite" => Some("Write an agent script draft"),
        "agents.scriptShare" => Some("Share an agent script draft"),
        "agents.scriptReview" => Some("Review an agent script draft"),
        "agents.scriptPropose" => Some("Keep a script an agent wrote"),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        other => channels::label(other)
            .or_else(|| tables::label(other))
            .or_else(|| tasks::label(other))
            .or_else(|| deals::label(other))
            .or_else(|| sessions::label(other)),
        #[cfg(not(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64"))))]
        other => tasks::label(other).or_else(|| deals::label(other)).or_else(|| sessions::label(other)),
    }
}

mod always;
mod asking_window;
pub(crate) use asking_window::{Origin, asked_how};
mod deals;
mod gate;
pub(crate) mod proposals;
mod question;
use question::{shown, unsaid};
mod script_calls;
mod sessions;
mod tasks;

impl MailApp {
    /// Answer a request an agent sent the window: `method` with `params`, as the control channel
    /// has them.
    pub fn agent_request(&mut self, method: &str, params: &Value) -> AgentAnswer {
        self.agent_request_while(method, params, || true)
    }

    /// Claim a request at the point its command is allowed to start, whether previously
    /// allowed or approved in the dialog. A cancelled request never changes the window.
    pub fn agent_request_while(&mut self, method: &str, params: &Value, claim: impl Fn() -> bool + Send + Sync + 'static) -> AgentAnswer {
        let claim = std::sync::Arc::new(claim);
        if !self.session.prefs.agents {
            return AgentAnswer::Now(Err(AGENTS_OFF.into()));
        }
        let text = |name: &str| params.get(name).and_then(Value::as_str).unwrap_or_default().to_string();
        match method {
            "agents.read" => {
                let tool = text("tool");
                let args = params.get("args").cloned().unwrap_or_else(|| json!({}));
                let read = self.session.agent_read(&tool, &args);
                // An agent waiting for new mail looks every second or two: a look that found none
                // isn't noted, or it would crowd out what agents did.
                let nothing_new = tool == "mail_arrivals" && read.as_ref().is_ok_and(|v| v["keys"].as_array().is_some_and(Vec::is_empty));
                if !nothing_new {
                    self.agent_log(tool, read.as_ref().map_or_else(|e| AgentOutcome::Failed(e.clone()), |_| AgentOutcome::Read));
                }
                AgentAnswer::Now(read)
            }
            "engine.commands" => AgentAnswer::Now(Ok(self.agent_commands(&text("search")))),
            "ui.inspect" => {
                // What the window shows can be a message's subject and who it's from: noted.
                self.session.agents_see_window();
                self.agent_log("inspect".into(), AgentOutcome::Read);
                AgentAnswer::Now(Ok(self.agent_inspect()))
            }
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scratchWrite" => {
                let (Some(session), Some(key), Some(token), Some(value)) =
                    (params["session"].as_i64(), params["key"].as_str(), params["credential"].as_str(), params.get("value"))
                else {
                    return AgentAnswer::Now(Err("invalid scratch request".into()));
                };
                if session <= 0
                    || token.len() != 36
                    || key.is_empty()
                    || key.len() > 128
                    || key.chars().any(char::is_control)
                    || !(value.is_null() || value.as_str().is_some_and(|s| s.len() <= 65536))
                {
                    return AgentAnswer::Now(Err("invalid scratch request".into()));
                }
                self.agent_execute(
                    claim,
                    method,
                    json!({"session":session,"key":key,"delete":value.is_null(),"bytes":value.as_str().map_or(0,str::len)}),
                )
            }
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.sessionCreate" => {
                let valid = params.as_object().is_some_and(|fields| {
                    fields.iter().all(|(key, value)| {
                        let max = match key.as_str() {
                            "agent" => 80,
                            "run" => 160,
                            _ => return false,
                        };
                        value.as_str().is_some_and(|text| text.chars().count() <= max && !text.chars().any(char::is_control))
                    })
                });
                if valid { self.agent_execute(claim, method, params.clone()) } else { AgentAnswer::Now(Err("invalid agent session names".into())) }
            }
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.memberSet" => {
                let positive = |key: &str| params[key].as_i64().filter(|id| *id > 0);
                match (positive("session"), positive("conversation"), positive("member"), params["active"].as_bool(), params["credential"].as_str()) {
                    (Some(session), Some(conversation), Some(member), Some(active), Some(token)) if token.len() == 36 && session != member => {
                        self.agent_execute(claim, method, json!({"session":session,"conversation":conversation,"member":member,"active":active}))
                    }
                    _ => AgentAnswer::Now(Err("invalid group membership parameters".into())),
                }
            }
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.messageAcknowledge" => {
                let positive = |key: &str| params[key].as_i64().filter(|id| *id > 0);
                match (positive("session"), positive("conversation"), positive("message"), params["credential"].as_str()) {
                    (Some(session), Some(conversation), Some(message), Some(token)) if token.len() == 36 => {
                        self.agent_execute(claim, method, json!({"session":session,"conversation":conversation,"message":message}))
                    }
                    _ => AgentAnswer::Now(Err("invalid acknowledgement parameters".into())),
                }
            }
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.messageSend" => {
                let positive = |key: &str| params[key].as_i64().filter(|id| *id > 0);
                let valid_text = |key: &str, max| params[key].as_str().is_some_and(|s| !s.is_empty() && s.len() <= max);
                if positive("session").is_none()
                    || positive("conversation").is_none()
                    || params["credential"].as_str().is_none_or(|s| s.len() != 36)
                    || !valid_text("body", 16384)
                    || !valid_text("requestId", 128)
                    || (params.get("replyTo").is_some() && positive("replyTo").is_none())
                {
                    return AgentAnswer::Now(Err("invalid message parameters".into()));
                }
                self.agent_execute(
                    claim,
                    method,
                    json!({"session":positive("session"),"conversation":positive("conversation"),
                    "body":params["body"],"replyTo":positive("replyTo")}),
                )
            }
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.conversationCreate" => {
                let session = params["session"].as_i64().filter(|id| *id > 0);
                let recipients = params["recipients"]
                    .as_array()
                    .filter(|ids| (1..=31).contains(&ids.len()))
                    .and_then(|ids| ids.iter().map(|v| v.as_i64().filter(|id| *id > 0)).collect::<Option<Vec<_>>>());
                match (session, recipients, params["credential"].as_str()) {
                    (Some(session), Some(recipients), Some(token))
                        if token.len() == 36
                            && !recipients.contains(&session)
                            && recipients.iter().collect::<std::collections::BTreeSet<_>>().len() == recipients.len() =>
                    {
                        self.agent_execute(claim, method, json!({"session":session,"recipients":recipients}))
                    }
                    _ => AgentAnswer::Now(Err("invalid conversation parameters".into())),
                }
            }
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            m if channels::label(m).is_some() => match channels::shown(m, params) {
                Ok(shown) => self.agent_execute(claim, method, shown),
                Err(e) => AgentAnswer::Now(Err(e)),
            },
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            m if tables::label(m).is_some() => match tables::shown(m, params) {
                Ok(shown) => self.agent_execute(claim, method, shown),
                Err(e) => AgentAnswer::Now(Err(e)),
            },
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            m if mailcraft_engine::agents::TASK_CHANGES.contains(&m) => match tasks::shown(m, params) {
                Ok(shown) => self.agent_execute(claim, method, shown),
                Err(e) => AgentAnswer::Now(Err(e.into())),
            },
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            m if sessions::label(m).is_some() => match sessions::shown(params) {
                Ok(shown) => self.agent_execute(claim, method, shown),
                Err(e) => AgentAnswer::Now(Err(e.into())),
            },
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            m if mailcraft_engine::agents::DEAL_CHANGES.contains(&m) => match deals::shown(m, params) {
                Ok(shown) => self.agent_execute(claim, method, shown),
                Err(e) => AgentAnswer::Now(Err(e.into())),
            },
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scriptWrite" | "agents.scriptShare" | "agents.scriptReview" | "agents.scriptPropose" | "agents.scriptRun" => {
                self.agent_script_request(claim, method, params)
            }
            "engine.execute" if store_action(&text("command")).is_some() => AgentAnswer::Now(Err("use the dedicated agent tool".into())),
            "engine.execute" => {
                let origin = Origin::of(params);
                self.agent_execute_as(claim, &text("command"), params.get("params").cloned().unwrap_or_else(|| json!({})), origin)
            }
            m if proposals::METHODS.contains(&m) => AgentAnswer::Now(self.agent_proposal_request(m, params)),
            other => AgentAnswer::Now(Err(format!("unknown method `{other}`"))),
        }
    }

    /// Whether an agent may have a picture of the window now, noted as what it read when it may:
    /// agents let in, and no account kept from them (the window could show it: the calendar
    /// shows every account's).
    pub fn agent_may_picture(&mut self) -> Result<(), String> {
        if !self.session.prefs.agents {
            return Err(AGENTS_OFF.into());
        }
        if !self.session.agents_kept().is_empty() {
            return Err("no picture of the window while an account is kept from AI agents: it could show it".into());
        }
        if (self.ui.agents.directory.opened || self.ui.agents.directory.storage.opened)
            && self.ui.backstage.as_ref().is_some_and(|b| b.page == crate::backstage::Page::Info)
        {
            return Err("the local agent session directory is visible".into());
        }
        self.session.agents_see_window();
        self.agent_log("screenshot".into(), AgentOutcome::Read);
        Ok(())
    }

    /// A command an agent asks to run: at once when the user always allows it
    /// ([`MailApp::agent_runs_unasked`]), else asked about. Only the agents' store calls it
    /// (desktop alone): the browser build has none.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fn agent_execute(&mut self, claim: std::sync::Arc<dyn Fn() -> bool + Send + Sync>, command: &str, params: Value) -> AgentAnswer {
        self.agent_execute_as(claim, command, params, Origin::default())
    }

    /// [`Self::agent_execute`] of a request from `origin`: never run unasked after arriving mail
    /// woke the agent; run unasked under the agents' own older list, or a rule of Always allow
    /// for outside agents ([`always`]); else asked, with the rule Always allow would add.
    fn agent_execute_as(
        &mut self,
        claim: std::sync::Arc<dyn Fn() -> bool + Send + Sync>,
        command: &str,
        params: Value,
        origin: Origin,
    ) -> AgentAnswer {
        self.in_agents_turn(command, |app| app.agent_asks_or_runs(claim, command, params, origin))
    }

    /// [`Self::agent_execute_as`] on the agent's own message, where it's one on the message
    /// being written.
    fn agent_asks_or_runs(
        &mut self,
        claim: std::sync::Arc<dyn Fn() -> bool + Send + Sync>,
        command: &str,
        params: Value,
        origin: Origin,
    ) -> AgentAnswer {
        if !params.is_object() {
            return AgentAnswer::Now(Err("a command's params are an object".into()));
        }
        // In one form before anything looks at them: what it's asked about is what runs.
        let params = match mailcraft_engine::agents_params(command, &params) {
            Ok(p) => p.into_owned(),
            Err(e) => return AgentAnswer::Now(Err(e)),
        };
        let label = match self.agent_gate(command, &params) {
            Ok(label) => label,
            Err(e) => return AgentAnswer::Now(Err(e)),
        };
        // As the agent gave them: a rule of Always allow covers the messages it names, never the
        // window's selection bound below (`always.rs`).
        let given = params.clone();
        // Bound to what's selected, open and shown now, run unasked as asked (found in the
        // sixth review): one with nothing open, or no folder shown, is refused saying so.
        let params = match self.agent_bound(command, params) {
            Ok(p) => p,
            Err(e) => return AgentAnswer::Now(Err(e)),
        };
        let listed = !origin.from_mail && self.agent_runs_unasked(command, Some(&params));
        let ruled = if listed || store_action(command).is_some() { None } else { self.agent_always_covers(command, &given, origin.from_mail) };
        if store_action(command).is_none() && (listed || ruled.is_some()) {
            if !claim() {
                return AgentAnswer::Now(Err("the request expired or was cancelled".into()));
            }
            if let Some(messages) = ruled {
                self.agent_always_counted(messages);
            }
            let ran = self.agent_run(command, &params);
            // What let it run unasked, on the line just noted for it.
            if let Some(line) = self.ui.agents.log.back_mut() {
                line.unasked = Some(if ruled.is_some() { Unasked::Rule } else { Unasked::Listed });
            }
            if awaits_server(command, &ran) {
                self.ui.agents.next = self.ui.agents.next.wrapping_add(1);
                let ticket = self.ui.agents.next;
                self.ui.agents.settling.push(Settling { ticket, command: command.to_string(), params, since: None });
                return AgentAnswer::Asking(ticket);
            }
            return AgentAnswer::Now(ran);
        }
        let shown = shown_params(&params);
        let (about, binds) = self.agent_question(command, &params);
        // Nothing being written: nothing to ask about (found in review: one written before Allow
        // was sent, never asked about).
        if command == "compose.send" && self.session.compose.is_none() {
            return AgentAnswer::Now(Err("nothing to send: no message is being written".into()));
        }
        let offer = if store_action(command).is_none() { self.session.outside_offer(command, &given, origin.from_mail) } else { None };
        let asked = self.agent_ask(claim, command, label, params, Shown { text: shown, about, open: false });
        if let AgentAnswer::Asking(ticket) = &asked
            && let Some(ask) = self.ui.agents.asks.iter_mut().find(|a| a.ticket == *ticket)
        {
            ask.origin = origin;
            ask.offer = offer;
            // Tied to what it acts on, to be asked again if that changes: not the agents' store's
            // (a kept script's call says which script it is in its words, `script_calls.rs`).
            if store_action(command).is_none() {
                ask.binds = binds;
            }
        }
        asked
    }

    /// Put a request to the user: it waits for their answer under the ticket returned.
    fn agent_ask(
        &mut self,
        claim: std::sync::Arc<dyn Fn() -> bool + Send + Sync>,
        command: &str,
        label: &'static str,
        params: Value,
        shown: Shown,
    ) -> AgentAnswer {
        if self.ui.agents.asks.iter().filter(|a| a.origin.proposal.is_none()).count() >= ASKS_MAX {
            return AgentAnswer::Now(Err("too many commands are waiting for the user's answer".into()));
        }
        self.ui.agents.next = self.ui.agents.next.wrapping_add(1);
        let ticket = self.ui.agents.next;
        let Shown { text, about, open } = shown;
        self.ui.agents.asks.push(AgentAsk {
            ticket,
            command: command.to_string(),
            label,
            params,
            shown: text,
            about,
            open,
            origin: Origin::default(),
            offer: None,
            later: false,
            claim,
            binds: String::new(),
            changed: false,
            held_from: None,
        });
        AgentAnswer::Asking(ticket)
    }

    /// Run an agent's command, and note it. With an account kept from agents, what the command
    /// returns isn't given them ([`Self::agent_answer`]).
    fn agent_run(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        let ran = self.session.run_for_agent(command, params).map_err(|e| e.to_string());
        self.agent_log(command.to_string(), ran.as_ref().map_or_else(|e| AgentOutcome::Failed(e.clone()), |_| AgentOutcome::Ran));
        self.agent_answer(ran)
    }

    /// What a command that ran gives an agent. With an account kept from agents, neither its
    /// result nor why it failed: a command can read (`list.messages`, `account.list`…), only
    /// the reading tools leave that account out, and an error can carry what was read (a
    /// script's says what it printed, and what it threw). File › Info shows the person why.
    fn agent_answer(&self, ran: Result<Value, String>) -> Result<Value, String> {
        if self.session.agents_kept().is_empty() {
            return ran;
        }
        ran.map(|_| json!({"ran": true, "result": "not given while an account is kept from AI agents"}))
            .map_err(|_| "it failed: why isn't given while an account is kept from AI agents (the person sees it in File › Info)".into())
    }

    /// The asks that may no longer run (agents let ask no more, an account kept meanwhile, the
    /// window showing one) are refused, each said: every frame, before the user is asked.
    pub(crate) fn agents_recheck(&mut self) {
        let asks = std::mem::take(&mut self.ui.agents.asks);
        for ask in asks {
            match self.in_agents_turn(&ask.command, |app| app.agent_gate(&ask.command, &ask.params)) {
                Ok(_) => self.ui.agents.asks.push(ask),
                Err(e) => {
                    self.agent_log(ask.command.clone(), AgentOutcome::Failed(e.clone()));
                    self.ui.agents.decided.push((ask.ticket, Err(e)));
                    self.agent_script_ended(&ask.command, &ask.params);
                }
            }
        }
    }

    /// The ask under `ticket` taken back, unanswered: the agent cancelled it or gave up waiting,
    /// or it waited too long. Whether it was still waiting.
    pub fn agent_withdraw(&mut self, ticket: u64) -> bool {
        let before = self.ui.agents.asks.len() + self.ui.agents.settling.len();
        let (gone, asks): (Vec<_>, Vec<_>) = std::mem::take(&mut self.ui.agents.asks).into_iter().partition(|a| a.ticket == ticket);
        self.ui.agents.asks = asks;
        self.ui.agents.settling.retain(|a| a.ticket != ticket);
        for ask in &gone {
            self.agent_script_ended(&ask.command, &ask.params);
        }
        self.ui.agents.asks.len() + self.ui.agents.settling.len() != before
    }

    /// The commands awaiting a server's answer, answered once it came, or after [`SETTLE_WAIT`]
    /// with what there is: every frame, at the window's time `now`.
    pub(crate) fn agents_settle(&mut self, now: f64) {
        for mut w in std::mem::take(&mut self.ui.agents.settling) {
            let since = *w.since.get_or_insert(now);
            let mut asked = w.params.clone();
            if let Some(o) = asked.as_object_mut() {
                o.insert("refresh".into(), json!(false));
            }
            let read = self.session.run_for_agent(&w.command, &asked).map_err(|e| e.to_string());
            let waiting = read.as_ref().is_ok_and(|v| v.get("pending").and_then(Value::as_bool) == Some(true));
            if waiting && now - since < SETTLE_WAIT {
                self.ui.agents.settling.push(w);
                continue;
            }
            let answer = if waiting {
                Err(format!("`{}`: the server didn't answer within a minute; ask again with \"refresh\": false later", w.command))
            } else {
                self.agent_answer(read)
            };
            self.ui.agents.decided.push((w.ticket, answer));
        }
    }

    /// Whether answers are awaited from servers for agents.
    pub fn agents_settling(&self) -> bool {
        !self.ui.agents.settling.is_empty()
    }

    /// The user's answer to the command waiting under `ticket`: `allow` (and, with `always`, that
    /// command from then on), or not.
    pub fn agent_decide(&mut self, ticket: u64, allow: bool, always: bool) {
        let Some(i) = self.ui.agents.asks.iter().position(|a| a.ticket == ticket) else { return };
        let ask = self.ui.agents.asks.remove(i);
        let command = ask.command.clone();
        self.in_agents_turn(&command, |app| app.agent_decided(ask, allow, always));
    }

    fn agent_decided(&mut self, ask: AgentAsk, allow: bool, always: bool) {
        let ticket = ask.ticket;
        // What was asked about isn't what it would act on now, or would do (an agent, or the
        // user, changed the message, the Quick Step or the note meanwhile): not run, asked about
        // again as it is (GHSA-j6hp-9m89-5m2c). Only a command asked about in the usual words
        // (`binds` made): a script's, or the agents' store's, is asked about in words of its own.
        // Before its request is claimed, which is once.
        if allow && !ask.binds.is_empty() {
            let (about, binds) = self.agent_question(&ask.command, &ask.params);
            if ask.about != about || ask.binds != binds {
                let again = AgentAsk { about, binds, changed: true, held_from: None, ..ask };
                self.ui.agents.asks.insert(0, again);
                return;
            }
        }
        if allow && !(ask.claim)() {
            self.ui.agents.decided.push((ticket, Err("the request expired or was cancelled before approval".into())));
            self.agent_script_ended(&ask.command, &ask.params);
            return;
        }
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        if ask.command == "agents.scriptPropose" {
            let answer = self.agent_script_decide(&ask, allow);
            self.ui.agents.decided.push((ticket, answer));
            return;
        }
        let answer = if allow {
            // As things are now, not as they were when it asked.
            match self.agent_gate(&ask.command, &ask.params) {
                #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
                Ok(_) if ask.command == "agents.scriptWrite" => self.agent_script_written(&ask.params),
                Ok(_) if store_action(&ask.command).is_some() => Ok(Value::Null),
                Ok(_) => {
                    if always {
                        self.agent_always_from(&ask);
                    }
                    let ran = self.agent_run(&ask.command, &ask.params);
                    if awaits_server(&ask.command, &ran) {
                        self.ui.agents.settling.push(Settling { ticket, command: ask.command.clone(), params: ask.params.clone(), since: None });
                        return;
                    }
                    ran
                }
                Err(e) => {
                    self.agent_log(ask.command.clone(), AgentOutcome::Failed(e.clone()));
                    Err(e)
                }
            }
        } else {
            if ask.origin.proposal.is_some() {
                self.ui.agents.proposals.denied(ticket);
            }
            self.agent_log(ask.command.clone(), AgentOutcome::Denied);
            Err(format!("the user didn't allow `{}`", ask.command))
        };
        self.ui.agents.decided.push((ticket, answer));
    }

    /// The answers the user gave since the last call, each under its ticket.
    pub fn agent_decisions(&mut self) -> Vec<(u64, Result<Value, String>)> {
        self.proposals_take_decided();
        std::mem::take(&mut self.ui.agents.decided)
    }

    /// Whether commands agents asked to run are waiting for the user.
    pub fn agents_asking(&self) -> bool {
        !self.ui.agents.asks.is_empty()
    }

    /// Everything waiting is refused: agents were turned off, or the channel closed.
    pub fn agents_refuse_all(&mut self, why: &str) {
        for ask in std::mem::take(&mut self.ui.agents.asks) {
            self.ui.agents.decided.push((ask.ticket, Err(why.to_string())));
            self.agent_script_ended(&ask.command, &ask.params);
        }
    }

    /// Note what an agent asked, and what came of it. The tool or command is the agent's own
    /// text, so it's cut short, as is why it failed.
    fn agent_log(&mut self, what: String, outcome: AgentOutcome) {
        let outcome = match outcome {
            AgentOutcome::Failed(e) => AgentOutcome::Failed(e.chars().take(200).collect()),
            o => o,
        };
        let code = match &outcome {
            AgentOutcome::Read => "read",
            AgentOutcome::Ran => "ran",
            AgentOutcome::Denied => "denied",
            AgentOutcome::Failed(_) => "failed",
        };
        self.session.record_agent_activity(&what, code);
        let what = what.chars().take(80).collect();
        self.ui.agents.log.push_back(AgentLogLine { at: self.session.clock.now, what, outcome, unasked: None });
        while self.ui.agents.log.len() > LOG_KEPT {
            self.ui.agents.log.pop_front();
        }
    }

    /// Say the agents' store didn't open, and why when the reason is known; with a `backup` (when
    /// it was made) to carry on from, offer it. The mail goes on.
    pub fn agent_store_unavailable(&mut self, refusal: Option<AgentStoreRefusal>, backup: Option<i64>) {
        let text = match refusal {
            None => tl!("Agent storage could not open. Check free space and folder permissions, then restart MailCraft."),
            Some(AgentStoreRefusal::Newer) => {
                tl!("Agent storage is off: it was saved by a newer version of MailCraft. Update MailCraft to use it. Nothing in it was changed.")
            }
            Some(AgentStoreRefusal::OtherMachine) => {
                tl!("Agent storage is off: it was made on a computer with a different kind of processor and can't be opened here.")
            }
            Some(AgentStoreRefusal::UpgradeFailed) => {
                tl!("Agent storage is off: it couldn't be updated for this version of MailCraft, so it was left as it was.")
            }
            Some(AgentStoreRefusal::OtherVersion) => {
                tl!("Agent storage is off: its files were written by another version of the database MailCraft uses and can't be opened here.")
            }
        };
        self.session.notice(text.to_owned(), true);
        if let Some(made) = backup {
            self.offer_agent_store_backup(refusal, made);
        }
    }

    /// Record a committed store event in the agent activity list.
    pub fn agent_store_event(&mut self, id: i64) {
        self.agent_log(format!("agent.event.{id}"), AgentOutcome::Ran);
    }

    /// Show mailbox activity without putting conversation content in the log.
    pub fn agent_mailbox_message(&mut self, id: i64) {
        self.agent_log(format!("agent.message.{id}"), AgentOutcome::Ran);
    }

    /// Show a channel's activity by its channel and message row IDs, never their content.
    pub fn agent_channel_message(&mut self, channel: i64, message: i64) {
        self.agent_log(format!("agent.channel.{channel}.{message}"), AgentOutcome::Ran);
    }

    /// What agents asked lately, the newest last.
    pub fn agents_log(&self) -> impl Iterator<Item = &AgentLogLine> {
        self.ui.agents.log.iter()
    }

    /// The commands there are (those whose id, label or place has `search`), as the CLI's
    /// `commands` lists them, with whether each can run now and whether agents run it without
    /// asking.
    fn agent_commands(&self, search: &str) -> Value {
        let s = search.trim().to_lowercase();
        let listed: Vec<Value> = self
            .session
            .registry()
            .all()
            .iter()
            .filter(|c| self.session.agent_command(c.id).is_ok())
            .filter(|c| s.is_empty() || [c.id, c.label, c.location].iter().any(|x| x.to_lowercase().contains(&s)))
            .map(|c| {
                let why = (c.enabled)(&self.session);
                let mut d = json!({
                    "id": c.id,
                    "label": c.label,
                    "location": c.location,
                    "params": c.params,
                    "enabled": why.is_none(),
                    "withoutAsking": self.agent_runs_unasked(c.id, None),
                });
                // Why not now, and (issue #255: "enabled: false unless something is selected")
                // that the messages a command acts on can be named instead.
                if let Some(why) = why {
                    d["why"] = json!(why);
                }
                if c.on_selection {
                    d["keys"] = json!("the messages it acts on, in the list shown: [key]; else those selected");
                }
                d
            })
            .collect();
        json!(listed)
    }

    /// What the window shows: where it is, what's open, what's waiting. What's of an account kept
    /// from agents is left out.
    fn agent_inspect(&self) -> Value {
        let s = &self.session;
        let kind = |d: &Dialog| format!("{d:?}").split(['(', ' ', '{']).next().unwrap_or_default().to_string();
        json!({
            "module": s.module,
            "view": match &s.view {
                mailcraft_engine::View::Folder { account, .. } if !s.agent_sees(account) => Value::Null,
                mailcraft_engine::View::Folder { account, folder } => json!({"account": account, "folder": folder}),
                other => json!(format!("{other:?}")),
            },
            "search": s.search.as_ref().map(|(q, _)| q.clone()),
            "listed": s.list.iter().filter(|m| s.agent_sees(&m.key.account)).count(),
            "selected": s.selection.iter().filter(|k| s.agent_sees(&k.account)).take(100).map(|k| k.to_id()).collect::<Vec<_>>(),
            "reading": s.reading.as_ref().filter(|r| s.agent_sees(&r.key.account)).map(|r| json!({"key": r.key.to_id(), "subject": r.parsed.as_ref().map(|m| m.subject.clone())})),
            "writing": s.compose.as_ref().filter(|c| s.agent_sees(&c.account)).map(|c| json!({"to": c.to, "subject": c.subject})),
            "dialog": self.ui.dialog.as_ref().map(kind),
            // An event, a task, a contact or a person's card open in its window (issue #370).
            "item": self.ui.item.as_ref().map(kind),
            "accounts": s.accounts.iter().map(|a| a.config.id.clone()).filter(|a| s.agent_sees(a)).collect::<Vec<_>>(),
            "waitingForUser": self.ui.agents.asks.iter().map(|a| a.command.clone()).collect::<Vec<_>>(),
        })
    }
}

/// Whether a command's answer is a server's, still to come ([`SETTLES`]).
fn awaits_server(command: &str, ran: &Result<Value, String>) -> bool {
    SETTLES.contains(&command) && ran.as_ref().is_ok_and(|v| v.get("pending").and_then(Value::as_bool) == Some(true))
}

/// A command's params as the asking window shows them: every one, as JSON, up to
/// [`PARAMS_SHOWN`] characters, then how many more there are (never cut without a word).
fn shown_params(params: &Value) -> String {
    shown_text(serde_json::to_string_pretty(params).unwrap_or_default())
}

/// Text as the asking window shows it: up to [`PARAMS_SHOWN`] characters, then how many more.
fn shown_text(all: String) -> String {
    let total = all.chars().count();
    if total <= PARAMS_SHOWN {
        return all;
    }
    let mut shown: String = all.chars().take(PARAMS_SHOWN).collect();
    shown.push('\n');
    shown.push_str(&tf!("… and {n} more characters", n = total - PARAMS_SHOWN));
    shown
}
