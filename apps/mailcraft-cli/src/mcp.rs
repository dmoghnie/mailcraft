//! `mailcraft-cli mcp` (issue #255): MailCraft's MCP server, newline-delimited JSON-RPC on stdin
//! and stdout (the Craft apps' `craft-mcp-server`), for AI assistants on this computer (Claude
//! Desktop, Claude Code…).
//!
//! Before each tool call it looks for the MailCraft that has the same data folder open and lets
//! agents in (File › Options › AI agents): its control channel's connection file and token in
//! the data folder (`craft-control`'s agents). There it reads the mail, calendar, tasks and
//! people as the window has them, runs a command once the user allowed it in the window, and sees
//! the window. With no such MailCraft, and agents let in by its settings, it reads the data
//! folder itself for that one call, as `mailcraft-cli` does, with the user's settings (the
//! accounts kept from agents among them), its search reading each account's whole search index,
//! and lets go of it after: an assistant stays connected all day, and MailCraft opening meanwhile
//! finds its mail free and takes the next call. It runs nothing there: only the window asks the
//! user about a change, so a tool only the window has starts MailCraft, minimised, and waits for
//! its window (`start.rs`, gap 16). Logs go to stderr; stdout carries the protocol alone.

#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
mod deals;
mod proposals;
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
mod scripts;
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
mod sessions;
mod start;
pub(crate) use start::data_option;
mod stdio;
mod tasks;

use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use craft_control::Effect;
use craft_control::agents::find_window;
use craft_control::client::{CallError, Connection, Request, Waits};
use craft_mcp_server::{Info, Server, Tools, text_result};
use mailcraft_engine::store::Store;
use mailcraft_engine::{Prefs, Session};
use mailcraft_net::instance::presence;
use serde_json::{Value, json};

const INFO: Info = Info { name: "mailcraft", title: "MailCraft", version: env!("CARGO_PKG_VERSION"), max_line: 4 << 20 };

/// How long a command waits for the user's answer in the window: a minute past the ten minutes
/// the window waits for it, so the window's own answer (refused, unanswered) comes back.
const ANSWER_WAIT: Duration = Duration::from_secs(660);
/// The largest settings file read.
const SETTINGS_MAX: u64 = 64 << 20;
/// How long the data folder is waited for when it looks open elsewhere, and how often it's tried.
const OPEN_WAIT: Duration = Duration::from_secs(2);
const OPEN_POLL: Duration = Duration::from_millis(100);

/// The app's option that starts it minimised, behind the window in front (its `args::MINIMISED`).
pub(crate) const MINIMISED: &str = "--minimised";

/// Said when MailCraft's settings don't let agents in.
const NOT_LET_IN: &str =
    "MailCraft doesn't let AI agents in: the user turns that on in MailCraft, File › Options › AI agents › Let AI agents use MailCraft";

fn app() -> craft_control::auth::App {
    craft_control::auth::App {
        name: "MailCraft",
        data_dir: || None,
        env: |name| std::env::var_os(format!("MAILCRAFT_{name}")),
        utc: |secs| secs.to_string(),
        default_port: 0,
    }
}

/// MailCraft's settings in `root` (`ui.json`), as JSON; nothing when there are none to read.
fn saved_settings(root: &Path) -> Value {
    let path = root.join("ui.json");
    let read = std::fs::metadata(&path).ok().filter(|m| m.len() < SETTINGS_MAX).and_then(|_| std::fs::read(&path).ok());
    read.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// MailCraft's settings in `root`, when they let agents in. Which accounts are kept from them
/// must be read: settings that don't say are refused, never taken as none kept.
fn agents_prefs(root: &Path) -> Result<Prefs, String> {
    let saved = saved_settings(root);
    let saved = saved.get("prefs").filter(|p| p.get("agents").and_then(Value::as_bool) == Some(true)).ok_or(NOT_LET_IN)?;
    match Prefs::from_saved(saved) {
        Some((p, unread)) if !unread.iter().any(|n| n.starts_with("agents")) => Ok(p),
        _ => Err("MailCraft's settings for AI agents couldn't be read: the user sets them again in File › Options › AI agents".into()),
    }
}

/// The tools only the open window has.
const WINDOW_TOOLS: &[&str] = &[
    "execute_command",
    "list_commands",
    "inspect",
    "screenshot",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "list_agent_conversations",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "read_agent_messages",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "list_agent_sessions",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "list_session_events",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "read_agent_scratch",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "write_agent_scratch",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "search_session_memory",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "create_agent_session",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "end_agent_session",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "create_agent_conversation",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "send_agent_message",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "acknowledge_agent_message",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "set_agent_conversation_member",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "write_agent_script",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "share_agent_script",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "list_agent_scripts",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "read_agent_script",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "review_agent_script",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "propose_agent_script",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "run_agent_script",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "list_deals",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "save_deal",
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    "link_deal",
];

mod channels;

/// Whether this build has the agents' store, which channels are kept in.
const STORE: bool = cfg!(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")));

/// The window's method a channel tool asks, where the agents' store is.
fn channel_tool(name: &str) -> Option<&'static str> {
    if STORE { channels::method(name) } else { None }
}

/// Whether a channel tool changes something, so the window may ask the person first.
fn channel_tool_changes(name: &str) -> bool {
    STORE && channels::changes(name)
}

mod tables;

/// Whether this build's agents' store has scratch tables: the multi-process store of macOS and
/// Linux. Windows' and the phones' don't.
const TABLES: bool = cfg!(any(target_os = "linux", target_os = "macos"));

/// The window's method a scratch table tool asks, where there are scratch tables.
fn table_tool(name: &str) -> Option<&'static str> {
    if TABLES { tables::method(name) } else { None }
}

/// Whether a scratch table tool changes something, so the window may ask the person first.
fn table_tool_changes(name: &str) -> bool {
    TABLES && tables::changes(name)
}

/// Whether the window's `method` only reads: anything else may change something, so it's sent
/// once, and the window lets an agent ask for it only where agents may ask to run commands.
fn reads_only(method: &str) -> bool {
    matches!(
        method,
        "agents.conversations"
            | "agents.messages"
            | "agents.channelRead"
            | "agents.read"
            | "agents.sessions"
            | "agents.events"
            | "agents.scratchRead"
            | "agents.memorySearch"
            | "agents.tasks"
            | "agents.task"
            | "agents.scripts"
            | "agents.script"
            | "agents.sqlQuery"
            | "agents.deals"
            | "engine.commands"
            | "engine.proposal"
            | "engine.proposals"
            | "ui.inspect"
            | "ui.screenshot"
    )
}

/// Said when MailCraft's settings let agents read but not ask to run commands, as its window says.
const READS_ONLY: &str =
    "MailCraft lets AI agents read only: the user lets them ask to run commands in File › Options › AI agents › Let AI agents ask to run commands";

/// The open window's tools: the window's method the tool `name` asks, with what it sends.
fn window_request(name: &str, args: &Value) -> (&'static str, Value) {
    let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    if let Some(method) = channel_tool(name).or_else(|| table_tool(name)) {
        return (method, args.clone());
    }
    if let Some(method) = proposals::method(name) {
        return (method, proposals::params(name, args));
    }
    match name {
        "execute_command" => {
            let params = args.get("params").cloned().unwrap_or_else(|| json!({}));
            ("engine.execute", json!({"command": text("command"), "params": params}))
        }
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "set_agent_conversation_member" => ("agents.memberSet", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "acknowledge_agent_message" => ("agents.messageAcknowledge", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "send_agent_message" => ("agents.messageSend", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "create_agent_conversation" => ("agents.conversationCreate", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "create_agent_session" => ("agents.sessionCreate", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "end_agent_session" => (sessions::END.1, args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "read_agent_scratch" => ("agents.scratchRead", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "write_agent_scratch" => ("agents.scratchWrite", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "search_session_memory" => ("agents.memorySearch", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "list_agent_conversations" => ("agents.conversations", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "read_agent_messages" => ("agents.messages", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "list_agent_sessions" => ("agents.sessions", args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        "list_session_events" => ("agents.events", args.clone()),
        "list_commands" => ("engine.commands", json!({"search": text("search")})),
        "inspect" => ("ui.inspect", json!({})),
        "screenshot" => ("ui.screenshot", json!({})),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tool if scripts::method(tool).is_some() => (scripts::method(tool).unwrap_or_default(), args.clone()),
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tool if deals::method(tool).is_some() => (deals::method(tool).unwrap_or_default(), args.clone()),
        tool => match tasks::method(tool) {
            Some(method) => (method, args.clone()),
            None => ("agents.read", json!({"tool": tool, "args": args})),
        },
    }
}

/// The open window's control channel, kept while it's the same window: port, token, process.
struct WindowLink {
    key: (u16, String, u32),
    connection: Connection,
}

/// MailCraft's tools: what the engine reads ([`mailcraft_engine::agents`]), and the window's.
struct MailTools {
    root: PathBuf,
    files: PathBuf,
    window: Option<WindowLink>,
    /// The organisation's profile (issue #245), read once: its locks hold here too.
    organisation: mailcraft_engine::policy::Organisation,
    cancelled: Arc<AtomicBool>,
    /// How MailCraft is started for a tool only its window has (`None`: it isn't, and the call
    /// says to open it).
    starting: Option<start::Starting>,
    /// The name the client gave itself as it began (`initialize`), sent with each command so the
    /// window can say it: the client's own say, never proof of who it is.
    client: Option<String>,
}

impl MailTools {
    fn new(root: PathBuf, files: PathBuf) -> MailTools {
        MailTools {
            root,
            files,
            window: None,
            cancelled: Arc::default(),
            organisation: mailcraft_engine::policy::Organisation::default(),
            starting: None,
            client: None,
        }
    }

    /// The MailCraft that has this data folder open and lets agents in now, if one does: its
    /// control channel, made afresh when the window changed.
    fn find_window(&mut self) -> Result<Option<&mut Connection>, String> {
        let Some(w) = find_window(&self.root, "MailCraft")? else {
            self.window = None;
            return Ok(None);
        };
        let key = (w.port, w.token.clone(), w.pid);
        if self.window.as_ref().is_none_or(|l| l.key != key) {
            let mut connection = Connection::new(app(), &w.addr(), Some(&w.token)).with_document("mailbox");
            connection.set_waits(Waits { pending: Duration::ZERO, settle: Duration::from_millis(100), poll: Duration::from_millis(50) });
            self.window = Some(WindowLink { key, connection });
        }
        Ok(self.window.as_mut().map(|l| &mut l.connection))
    }

    /// Ask the open window `method` with `params`.
    fn ask_window(c: &mut Connection, cancelled: &AtomicBool, method: &str, params: Value) -> Result<Value, String> {
        // Retry only known reads. A new method may already have changed state when the connection drops.
        let changes = !reads_only(method);
        let what = match params.get("command").and_then(Value::as_str) {
            Some(cmd) if changes => format!("`{method}` ({cmd})"),
            _ => format!("`{method}`"),
        };
        // A change is never sent twice: the window may have run it.
        let request =
            Request { method: method.into(), params, what, effect: if changes { Effect::Changes } else { Effect::ReadsOnly }, once: changes };
        if cancelled.load(Ordering::Acquire) {
            return Err("the client cancelled this request".into());
        }
        let start = std::time::Instant::now();
        let mut result = c.call(request);
        if matches!(result, Err(CallError::StillRunning(_))) {
            loop {
                if cancelled.load(Ordering::Acquire) || start.elapsed() >= ANSWER_WAIT {
                    let cancelled = c.cancel(json!({}));
                    c.disconnect();
                    let outcome = cancelled.map_err(|e| e.message().to_owned())?;
                    if let Some(reply) = outcome.get("reply") {
                        return c.outcome(reply).map_err(|e| e.message().to_owned());
                    }
                    return Err("the client stopped waiting for this request".into());
                }
                let pending = c.pending();
                if pending.get("done").and_then(Value::as_bool) == Some(true) {
                    result = c.outcome(&pending["reply"]);
                    break;
                }
                if pending.get("lost") == Some(&Value::Bool(true)) || pending["pending"].is_null() {
                    result = Err(CallError::Lost("the connection to MailCraft was lost".into()));
                    break;
                }
            }
        }
        result.map_err(|e| match e {
            // The library's own words name a way of starting a Craft app that MailCraft doesn't have.
            CallError::NotRunning(_) => "MailCraft closed, or stopped letting AI agents in, before this call: nothing ran".into(),
            CallError::Lost(_) => "MailCraft stopped answering during this call (it closed, or AI agents were turned off), after running it or not: look before trying a change again".into(),
            other => other.message().to_string(),
        })
    }

    /// Read the data folder here, for this one call: MailCraft isn't open on it with agents let in.
    fn here(&self, tool: &str, args: &Value) -> Result<Value, String> {
        let prefs = agents_prefs(&self.root)?;
        // Taken from MailCraft working in the background for this call, which works again a
        // while after (design H). Let go last, after the store.
        let _taken = crate::take_over(&self.root);
        let (store, mut s) = self.open_here()?;
        s.prefs = prefs;
        // AI agents turned off by the organisation stay off, whatever the person's setting. Only
        // that is looked at: its profile put into the session would put in its signatures, and
        // write the accounts' settings, in a call that only reads.
        if !s.prefs.agents || self.agents_locked_off(&s) {
            return Err(NOT_LET_IN.into());
        }
        // The accounts it keeps from agents are kept from them here too (gap 16): only the
        // profile as read, nothing of it applied.
        s.organisation = Arc::new(self.organisation.clone());
        let read = s.agent_read_here(tool, args);
        // The session and the store close here: the files are MailCraft's again.
        drop((s, store));
        read
    }

    /// Whether the organisation's profile turns AI agents off for the accounts `s` has: its
    /// window's own lock, or that of a profile of one of their domains.
    fn agents_locked_off(&self, s: &Session) -> bool {
        let domains: Vec<String> = s.accounts.iter().map(|a| mailcraft_engine::policy::domain_of(&a.config.email)).collect();
        self.agents_locked_off_for(&domains)
    }

    /// Whether the organisation's profile turns AI agents off with accounts of `domains`.
    fn agents_locked_off_for(&self, domains: &[String]) -> bool {
        self.organisation.effective(domains).settings.get("agents").is_some_and(|g| g.locked && g.value == Value::Bool(false))
    }

    /// The data folder opened here, every account's mail with it: an account whose mail can't be
    /// read fails the call, rather than reading as if it had none. A store closed a moment ago may
    /// still be letting go of a data file (one being sealed as it closed), which looks like
    /// MailCraft having it: a moment's wait before saying so.
    fn open_here(&self) -> Result<(Store, Session), String> {
        let open_there =
            "MailCraft has its data folder open but isn't letting AI agents in at the moment: the user turns that on in File › Options › AI agents";
        let mut waited = Duration::ZERO;
        loop {
            // The session reads each account's folders as it opens, and one it couldn't read it
            // takes as having none: what the store has now must be what the session took, or
            // it's opened again. (`Err(None)`: not read whole yet, for no reason said.)
            let opened = Store::open_packed(&self.root, &self.files).map_err(Some).and_then(|store| {
                let s = Session::open(Some(store.clone()), crate::clock());
                for a in &s.accounts {
                    let folders = store.load_folders(&a.config.id).map_err(Some)?;
                    if folders.len() != a.folders.len() {
                        return Err(None);
                    }
                }
                Ok((store, s))
            });
            match opened {
                Ok(here) => return Ok(here),
                Err(_) if waited < OPEN_WAIT => {
                    std::thread::sleep(OPEN_POLL);
                    waited += OPEN_POLL;
                }
                Err(Some(e)) if e.is_open_elsewhere() => return Err(open_there.into()),
                Err(Some(e)) => return Err(e.to_string()),
                Err(None) => return Err(open_there.into()),
            }
        }
    }

    /// Whether the tool `name` is only the open window's.
    fn needs_window(name: &str) -> bool {
        WINDOW_TOOLS.contains(&name)
            || channel_tool(name).is_some()
            || table_tool(name).is_some()
            || tasks::method(name).is_some()
            || proposals::method(name).is_some()
    }

    /// MailCraft's window letting agents in, for the tool `name` that needs it (one that
    /// `changes` something, if it does): started minimised when MailCraft is closed, and waited
    /// for (`start.rs`). Only for an agent its settings let in, and let ask for a change where
    /// it's one, and never where nothing may start it.
    fn start_window(&mut self, name: &str, changes: bool) -> Result<(), String> {
        let open_it = "open MailCraft and let AI agents in there (File › Options › AI agents)";
        let Some(starting) = &self.starting else { return Err(format!("{name} needs MailCraft's window: {open_it}")) };
        let prefs = agents_prefs(&self.root)?;
        // Its window would refuse the change (`Session::agent_may_run`): nothing is started for it.
        if changes && !prefs.agents_run {
            return Err(READS_ONLY.into());
        }
        // A window on this data folder that doesn't let agents in yet may be opening still: it's
        // waited for, never started again (that would bring it to the front). MailCraft working
        // in the background answers on the same socket, but asks nobody: the window is started,
        // and takes over.
        let open = mailcraft_net::instance::running(&self.root) && !presence::background_held(&self.root);
        // The open window's data file isn't read here: only the window's own lock is looked at.
        if open && self.agents_locked_off_for(&[]) {
            return Err(NOT_LET_IN.into());
        }
        if !open {
            // A profile of one of the accounts' domains may lock agents out, and MailCraft's
            // window would never let them in: the accounts are read here, and let go of, first.
            // Let go before the window starts: one that found the folder held would take none.
            let locked_off = {
                let _taken = crate::take_over(&self.root);
                let (store, s) = self.open_here()?;
                let locked_off = self.agents_locked_off(&s);
                drop((s, store));
                locked_off
            };
            if locked_off {
                return Err(NOT_LET_IN.into());
            }
            starting.launcher.start().map_err(|e| format!("{name} needs MailCraft's window, and MailCraft couldn't be started ({e}): {open_it}"))?;
        }
        let deadline = std::time::Instant::now() + starting.wait;
        loop {
            // A connection file being written, or its token, is looked at again.
            if let Ok(Some(_)) = find_window(&self.root, "MailCraft") {
                return Ok(());
            }
            if self.cancelled.load(Ordering::Acquire) {
                return Err("the client cancelled this request".into());
            }
            if std::time::Instant::now() >= deadline {
                let secs = starting.wait.as_secs();
                return Err(if open {
                    format!(
                        "{name} needs MailCraft's window: MailCraft is open but didn't let AI agents in within {secs} s, so nothing ran. Look at MailCraft's window, then try again"
                    )
                } else {
                    format!(
                        "{name} needs MailCraft's window: MailCraft was started for it, minimised, but didn't let AI agents in within {secs} s, so nothing ran. It may still be opening the mail: look at its window, then try again"
                    )
                });
            }
            std::thread::sleep(starting.poll);
        }
    }

    fn run(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let cancelled = self.cancelled.clone();
        let window = self.find_window()?.is_some();
        if !window && let Some(answer) = proposals::without_window(name, args) {
            return answer;
        }
        if !window && !Self::needs_window(name) {
            return self.here(name, args);
        }
        let (method, mut params) = window_request(name, args);
        if let (Some(client), "engine.execute" | "engine.propose") = (&self.client, method) {
            params["client"] = json!(client);
        }
        if !window {
            self.start_window(name, !reads_only(method))?;
        }
        let Some(w) = self.find_window()? else {
            return Err(format!("{name} needs MailCraft's window: MailCraft stopped letting AI agents in before this call, so nothing ran"));
        };
        match Self::ask_window(w, &cancelled, method, params.clone()) {
            // MailCraft working in the background answers what needs the person so, at once and
            // running nothing: the window is started, takes over, and is asked instead.
            Err(e) if e == presence::WINDOW_NEEDED => {
                self.window = None;
                self.start_window(name, !reads_only(method))?;
                let Some(w) = self.find_window()? else {
                    return Err(format!("{name} needs MailCraft's window: MailCraft stopped letting AI agents in before this call, so nothing ran"));
                };
                Self::ask_window(w, &cancelled, method, params)
            }
            asked if name == proposals::GET => self.proposal_waited(args, asked),
            asked => asked,
        }
    }

    /// The name the client gives itself in `initialize`'s `clientInfo` (its title, else its
    /// name), kept to send with commands: one line, cut short.
    fn met(&mut self, initialize: &Value) {
        let info = &initialize["params"]["clientInfo"];
        let named = |k: &str| info.get(k).and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty() && !n.chars().any(char::is_control));
        self.client = named("title").or_else(|| named("name")).map(|n| n.chars().take(CLIENT_CHARS).collect());
    }
}

/// The most characters of the client's own name sent on.
const CLIENT_CHARS: usize = 60;

impl Tools for MailTools {
    fn instructions(&self) -> String {
        "MailCraft is the user's mail, calendar, tasks and people. Read with list_accounts, list_messages, search_mail, \
         read_message, list_events, list_tasks, find_people, everything_with and open_loops (the work MailCraft's AI does \
         by mail): they change nothing (a message read isn't marked read). With MailCraft open and AI agents let in \
         (File › Options › AI agents), list_commands lists what it can do, and execute_command runs one where the user \
         lets agents ask to run commands: MailCraft asks the user in its window first, so a command may wait for their \
         answer, and Deny is an answer to respect. propose_command asks the same without waiting: read what came of it \
         with get_proposal. inspect says what its window shows, screenshot shows it. Accounts the user keeps from agents \
         are left out of everything."
            .into()
    }

    fn list(&mut self) -> Vec<Value> {
        let mut tools = mailcraft_engine::agents::agent_tool_list();
        let read = |name: &str, title: &str, desc: &str, schema: Value| {
            json!({"name": name, "title": title, "description": desc, "inputSchema": schema,
                   "annotations": {"title": title, "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false}})
        };
        let none = json!({"type": "object", "properties": {}, "additionalProperties": false});
        tools.push(json!({
            "name": "execute_command",
            "title": "Run a MailCraft command",
            "description": "Run one of MailCraft's commands (list_commands has them, each with its params) in its open window: sending, replying, moving, flagging, answering an invitation, making an event or a task… The user is asked in MailCraft's window first, unless they always allow that command: the call waits for their answer.",
            "inputSchema": {"type": "object", "properties": {
                "command": {"type": "string", "description": "The command's id (`mail.flag`, `event.create`…)."},
                "params": {"type": "object", "description": "Its params, as list_commands describes them."}
            }, "required": ["command"], "additionalProperties": false},
            "annotations": {"title": "Run a MailCraft command", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true},
        }));
        tools.push(read(
            "list_commands",
            "MailCraft's commands",
            "Every command MailCraft has (those whose id, label or place has `search`): id, label, where it is in the window, its params, whether it can run now, and whether agents run it without the user being asked.",
            json!({"type": "object", "properties": {"search": {"type": "string", "description": "Words of the id, label or place."}}, "additionalProperties": false}),
        ));
        tools.push(read(
            "inspect",
            "What MailCraft shows",
            "What MailCraft's window shows now: Mail, Calendar, People, Tasks or Notes, the folder, the search, what's selected and open, the message being written, a dialog, and the commands waiting for the user.",
            none.clone(),
        ));
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.push(json!({
            "name":"set_agent_conversation_member","title":"Change group membership",
            "description":"As the group creator, ask to grant or revoke another session's access. Adding a member grants access to the entire group transcript, including earlier messages.",
            "inputSchema":{"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
                "conversation":{"type":"integer","minimum":1},"member":{"type":"integer","minimum":1},"active":{"type":"boolean"}},
                "required":["session","credential","conversation","member","active"],"additionalProperties":false},
            "annotations":{"readOnlyHint":false,"destructiveHint":true,"idempotentHint":true,"openWorldHint":false}
        }));
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.push(json!({
            "name":"acknowledge_agent_message","title":"Mark agent messages as read",
            "description":"Ask to mark a conversation as read through this message for your session. Returns the stored cursor. Later reads without an explicit cursor resume after it.",
            "inputSchema":{"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
                "conversation":{"type":"integer","minimum":1},"message":{"type":"integer","minimum":1}},
                "required":["session","credential","conversation","message"],"additionalProperties":false},
            "annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}
        }));
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.push(json!({
            "name":"send_agent_message","title":"Send an agent message",
            "description":"Ask to send a message to a conversation. Reuse the same requestId when retrying the same message. Set replyTo to reply to a message in that conversation.",
            "inputSchema":{"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
                "conversation":{"type":"integer","minimum":1},"body":{"type":"string","minLength":1,"maxLength":16384},
                "requestId":{"type":"string","minLength":1,"maxLength":128},"replyTo":{"type":"integer","minimum":1}},
                "required":["session","credential","conversation","requestId","body"],"additionalProperties":false},
            "annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}
        }));
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.push(json!({
            "name":"create_agent_conversation","title":"Create an agent conversation",
            "description":"Ask to create a direct conversation with one recipient or a group with multiple recipients. The creator is included automatically.",
            "inputSchema":{"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
                "recipients":{"type":"array","minItems":1,"maxItems":31,"uniqueItems":true,"items":{"type":"integer","minimum":1}}},
                "required":["session","credential","recipients"],"additionalProperties":false},
            "annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":false}
        }));
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.push(json!({
            "name": "create_agent_session",
            "title": "Create an agent session",
            "description": "Ask MailCraft to create a private agent session. Keep the returned session ID and credential for later calls.",
            "inputSchema": {"type":"object","properties":{"agent":{"type":"string","maxLength":80,"description":"Agent display name"},"run":{"type":"string","maxLength":160,"description":"Run title"}},"additionalProperties":false},
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false}
        }));
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.push(read("list_agent_conversations","Agent conversations","List the conversations your session belongs to, newest first. Pass the last conversation ID as before for another page.",
            json!({"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
            "before":{"type":"integer","minimum":1},"limit":{"type":"integer","minimum":1,"maximum":50}},"required":["session","credential","limit"],"additionalProperties":false})));
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.push(read("read_agent_messages","Agent messages","Read a conversation in message order. Omit after to resume from your acknowledgement, or pass zero to read from the start. Set waitMs to wait for a committed message when the page is empty.",
            json!({"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
            "conversation":{"type":"integer","minimum":1},"after":{"type":"integer","minimum":0},"waitMs":{"type":"integer","minimum":0,"maximum":3000},"limit":{"type":"integer","minimum":1,"maximum":8}},
            "required":["session","credential","conversation","limit"],"additionalProperties":false})));
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.push(read(
            "list_agent_sessions", "Agent run directory",
            "Find runs for the credentials you hold. Search agent or run names or a session ID. Results are newest first; pass the last session ID as before for the next page. Use list_session_events with the matching credential to open a run.",
            json!({"type":"object","properties":{
                "credentials":{"type":"array","minItems":1,"maxItems":64,"items":{"type":"string","minLength":36,"maxLength":36}},
                "search":{"type":"string","maxLength":160},"before":{"type":"integer","minimum":1},"limit":{"type":"integer","minimum":1,"maximum":50}
            },"required":["credentials","limit"],"additionalProperties":false}),
        ));
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.push(read(
            "list_session_events",
            "Agent session events",
            "Read committed events for one agent session. Start with after=0, then pass the last event ID to get the next page.",
            json!({"type": "object", "properties": {
                "session": {"type": "integer", "minimum": 1}, "credential": {"type": "string", "minLength": 36, "maxLength": 36},
                "after": {"type": "integer", "minimum": 0}, "limit": {"type": "integer", "minimum": 1, "maximum": 255}
            }, "required": ["session", "credential", "after", "limit"], "additionalProperties": false}),
        ));
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        for (name, changes) in [("read_agent_scratch", false), ("write_agent_scratch", true)] {
            let mut schema = json!({"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},"key":{"type":"string","minLength":1,"maxLength":128}},"required":["session","credential","key"],"additionalProperties":false});
            if changes {
                schema["properties"]["value"] = json!({"type":["string","null"],"maxLength":65536});
                schema["required"] = json!(["session", "credential", "key", "value"]);
            }
            let detail = if changes {
                "Ask to replace a scratch value in your own run. Pass null to delete it. Run and agent quotas apply."
            } else {
                "Read a working value in your own run."
            };
            tools.push(json!({"name":name,"description":detail,"inputSchema":schema,"annotations":{"readOnlyHint":!changes,"destructiveHint":changes,"idempotentHint":true,"openWorldHint":false}}));
        }
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.push(read(
            "search_session_memory",
            "Search agent memory",
            "Find the closest memories in your session using a vector from the same embedding model.",
            json!({"type":"object","properties":{
                "session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
                "model":{"type":"string","minLength":1,"maxLength":256},
                "embedding":{"type":"array","minItems":1,"maxItems":16000,"items":{"type":"number"}},
                "limit":{"type":"integer","minimum":1,"maximum":8}
            },"required":["session","credential","model","embedding","limit"],"additionalProperties":false}),
        ));
        if STORE {
            tools.extend(channels::list());
            tools.extend(tasks::list());
        }
        if TABLES {
            tools.extend(tables::list());
        }
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.extend(scripts::list());
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.extend(deals::list());
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        tools.extend(sessions::list());
        tools.extend(proposals::list());
        tools.push(read("screenshot", "Picture of MailCraft", "A picture of MailCraft's window as it is now (PNG).", none));
        tools
    }

    fn call(&mut self, name: &str, args: &Value) -> Value {
        match self.run(name, args) {
            Ok(v) if name == "screenshot" => match v.get("png").and_then(Value::as_str) {
                Some(png) => json!({"content": [
                    {"type": "image", "data": png, "mimeType": "image/png"},
                    {"type": "text", "text": format!("MailCraft's window, {}×{}", v["width"], v["height"])},
                ]}),
                None => text_result("the window sent no picture", true),
            },
            Ok(v) => text_result(serde_json::to_string_pretty(&v).unwrap_or_default(), false),
            Err(e) => text_result(e, true),
        }
    }
}

/// Serve MCP on stdin and stdout until the client closes them. `data`: [`data_option`]'s, for
/// MailCraft started on the same data folder.
pub(crate) fn serve(root: PathBuf, files: PathBuf, data: &[std::ffi::OsString]) -> Result<(), String> {
    let mut tools = MailTools::new(root, files);
    tools.organisation = crate::organisation();
    tools.starting = start::SystemLauncher::here(data).map(|l| start::Starting::new(Box::new(l)));
    stdio::serve(Server::new(INFO, tools))
}

#[cfg(test)]
mod tests;
