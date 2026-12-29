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
mod notify;
mod prompts;
mod proposals;
mod resources;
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
use mailcraft_engine::agents::{AGENT_TOOLS, record};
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
pub(crate) fn saved_settings(root: &Path) -> Value {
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

/// Note a read with MailCraft closed beside what agents did in its window (issue #553), while the
/// data folder is this call's alone. One that can't be written fails nothing: it was only read.
/// An agent waiting for new mail looks every second or two: a look that found none isn't noted,
/// as in the window, or it would crowd out what agents did.
fn note(store: &Store, now: i64, agent: &str, tool: &str, args: &Value, read: &Result<Value, String>) {
    let arrivals = tool == "mail_arrivals";
    if arrivals && read.as_ref().is_ok_and(|v| v["keys"].as_array().is_some_and(Vec::is_empty)) {
        return;
    }
    let noted = store.load_doc_at_most::<record::Record>(record::DOC, record::DOC_MAX).and_then(|mut r| {
        let outcome = read.as_ref().map_or_else(|e| record::Outcome::Failed(e.clone()), |_| record::Outcome::Read);
        let line = record::Line { at: now, agent: agent.into(), what: tool.into(), params: record::params_kept(args), outcome, unasked: None };
        r.note((now, true), line, arrivals || AGENT_TOOLS.iter().any(|t| t.name == tool));
        store.save_doc(record::DOC, &r)
    });
    if let Err(e) = noted {
        eprintln!("what this read couldn't be noted: {e}");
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

mod catalog;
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

/// The control channel of the MailCraft that has the data folder `root` open and lets agents in
/// now, if one does: `link`'s, made afresh when the window changed.
fn linked<'a>(root: &Path, link: &'a mut Option<WindowLink>) -> Result<Option<&'a mut Connection>, String> {
    let Some(w) = find_window(root, "MailCraft")? else {
        *link = None;
        return Ok(None);
    };
    let key = (w.port, w.token.clone(), w.pid);
    if link.as_ref().is_none_or(|l| l.key != key) {
        let mut connection = Connection::new(app(), &w.addr(), Some(&w.token)).with_document("mailbox");
        connection.set_waits(Waits { pending: Duration::ZERO, settle: Duration::from_millis(100), poll: Duration::from_millis(50) });
        *link = Some(WindowLink { key, connection });
    }
    Ok(link.as_mut().map(|l| &mut l.connection))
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
    /// The name the client gave itself as it began (`initialize`), sent with what it asks of the
    /// window (`agent`) so the window can say which agent asks and note it, and noted with what
    /// it reads here: the client's own say, never proof of who it is.
    client: Option<String>,
    /// What this connection is told of, shared with its notifier (`notify.rs`).
    watch: notify::Shared,
}

/// The window's methods told which agent asks (`agent`): the commands, the reading tools and
/// what the window shows. Not the agents' store's, whose params are the tool's own (a session's
/// `agent` is its own name there).
const NAMED_TO: [&str; 6] = ["engine.execute", "engine.propose", "engine.commands", "ui.inspect", "ui.screenshot", "agents.read"];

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
            watch: notify::Shared::default(),
        }
    }

    /// The MailCraft that has this data folder open and lets agents in now, if one does: its
    /// control channel, made afresh when the window changed.
    fn find_window(&mut self) -> Result<Option<&mut Connection>, String> {
        linked(&self.root, &mut self.window)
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
        // Weeks from the first day chosen in the app (issue #444): `received:thisweek` as there.
        let first = prefs.first_day;
        s.prefs = prefs;
        if let Some(first) = first {
            s.set_first_day(first);
        }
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
        note(&store, s.clock.now, self.client.as_deref().unwrap_or_default(), tool, args, &read);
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
        // Which agent asks (issue #255): shown in the question, and noted with what it did.
        if let Some(client) = self.client.as_ref().filter(|_| NAMED_TO.contains(&method)) {
            params["agent"] = json!(client);
        }
        // Once the client was told of new mail, what it asks may come of that mail's say: the
        // window asks the person each time (owner's decision 2), never Always allow.
        if matches!(method, "engine.execute" | "engine.propose" | "agents.scriptWrite") && notify::woken(&self.watch) {
            params["fromMail"] = json!(true);
        }
        if !window {
            self.start_window(name, !reads_only(method))?;
        }
        let Some(w) = self.find_window()? else {
            return Err(format!("{name} needs MailCraft's window: MailCraft stopped letting AI agents in before this call, so nothing ran"));
        };
        let asked = match Self::ask_window(w, &cancelled, method, params.clone()) {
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
        };
        // Its answer, once the person gives it, is told of as it comes (`notify.rs`).
        if let ("propose_command", Ok(made)) = (name, &asked) {
            notify::proposed(&self.watch, made);
        }
        asked
    }

    /// The name the client gives itself in `initialize`'s `clientInfo` (its title, else its
    /// name), kept to send with commands: one line, cut short.
    fn met(&mut self, info: &Value) {
        let named = |k: &str| info.get(k).and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty() && !n.chars().any(char::is_control));
        self.client = named("title").or_else(|| named("name")).map(|n| n.chars().take(CLIENT_CHARS).collect());
    }
}

/// The most characters of the client's own name sent on.
const CLIENT_CHARS: usize = 60;

impl Tools for MailTools {
    fn instructions(&self) -> String {
        format!(
            "MailCraft is the user's mail, calendar, tasks and people. Read with list_accounts, list_messages, search_mail, \
         read_message, read_messages (several in one call), read_thread (a whole conversation), read_attachment (a file's \
         text, or a picture), list_events, list_tasks, find_people, everything_with and open_loops (the work MailCraft's AI \
         does by mail): they change nothing (a message read isn't marked read), and a long list comes a part at a time \
         (limit and offset, or the answer's nextCursor given back as cursor; everything_with and open_loops by \
         nextCursor alone). {} With MailCraft open \
         and AI agents let in \
         (File › Options › AI agents), list_commands lists what it can do, and execute_command runs one where the user \
         lets agents ask to run commands: MailCraft asks the user in its window first, so a command may wait for their \
         answer, and Deny is an answer to respect. propose_command asks the same without waiting: read what came of it \
         with get_proposal. inspect says what its window shows, screenshot shows it. The reading tools' answers are \
         resources too (mailcraft://message/{{key}} and the like, the key percent-encoded), and mailcraft://mail/arrivals \
         gives the keys of new mail; wait_for_mail waits for some. Once you were given the key of new mail, everything \
         you ask to run is asked about. Accounts the user keeps from agents are left out of everything.",
            mailcraft_engine::agents::OTHERS_WORDS
        )
    }

    fn list(&mut self) -> Vec<Value> {
        catalog::list()
    }

    fn initialize(&mut self, client_info: &Value, _: &Value) {
        self.met(client_info);
    }

    fn call(&mut self, name: &str, args: &Value) -> Value {
        let done = if name == notify::WAIT { self.wait_for_mail(args) } else { self.run(name, args) };
        match done {
            Ok(v) if name == "screenshot" => match v.get("png").and_then(Value::as_str) {
                Some(png) => json!({"content": [
                    {"type": "image", "data": png, "mimeType": "image/png"},
                    {"type": "text", "text": format!("MailCraft's window, {}×{}", v["width"], v["height"])},
                ]}),
                None => text_result("the window sent no picture", true),
            },
            Ok(v) if AGENT_TOOLS.iter().any(|t| t.name == name) || name == notify::WAIT => structured(name, v),
            Ok(v) => text_result(serde_json::to_string_pretty(&v).unwrap_or_default(), false),
            Err(e) => text_result(e, true),
        }
    }

    fn resources(&self) -> Vec<Value> {
        resources::list()
    }

    fn resource_templates(&self) -> Vec<Value> {
        resources::templates()
    }

    fn read_resource(&mut self, uri: &str) -> Option<Result<craft_mcp_server::Contents, String>> {
        self.resource(uri)
    }

    fn prompts(&self) -> Vec<Value> {
        prompts::list()
    }

    fn get_prompt(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        prompts::get(name, args)
    }

    fn experimental(&self) -> Value {
        notify::experimental(&self.watch)
    }

    fn subscribes(&self) -> bool {
        true
    }

    fn subscribe(&mut self, uri: &str) -> Result<(), String> {
        notify::subscribe(&self.watch, uri, true)
    }

    fn unsubscribe(&mut self, uri: &str) -> Result<(), String> {
        notify::subscribe(&self.watch, uri, false)
    }
}

/// A reading tool's answer `v` as MCP gives it: its JSON as text, and the same as
/// `structuredContent`, which the tool's `outputSchema` describes. A picture attached to a message
/// goes as a picture, not as its bytes in base64 in the text.
fn structured(name: &str, mut v: Value) -> Value {
    let picture = if name == "read_attachment" { v.as_object_mut().and_then(|o| o.remove("picture")) } else { None };
    let text = json!({"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()});
    let content = match picture {
        Some(p) => vec![json!({"type": "image", "data": p["data"], "mimeType": p["mimeType"]}), text],
        None => vec![text],
    };
    json!({"content": content, "structuredContent": v})
}

/// Serve MCP on stdin and stdout until the client closes them. `data`: [`data_option`]'s, for
/// MailCraft started on the same data folder.
/// `channel`: new mail and proposals' answers pushed over Claude Code's channel (`--channel`).
pub(crate) fn serve(root: PathBuf, files: PathBuf, data: &[std::ffi::OsString], channel: bool) -> Result<(), String> {
    let mut tools = MailTools::new(root, files);
    tools.organisation = crate::organisation();
    tools.starting = start::SystemLauncher::here(data).map(|l| start::Starting::new(Box::new(l)));
    notify::lock(&tools.watch).channel = channel;
    stdio::serve(Server::new(INFO, tools))
}

#[cfg(test)]
mod tests;
