//! AI agents in the open window (issue #255): while the user lets them in (File › Options › AI
//! agents), MailCraft serves the Craft apps' control channel on loopback (`craft-control`), behind
//! a token made afresh each time in an owner-only file, and publishes where in its data folder
//! (`agent-connection.json`: the port, its process id and the token file, no secret), where
//! `mailcraft-cli mcp` finds it before each tool call. Turned off, or as MailCraft closes, it stops
//! listening and the file goes.
//!
//! Each request is handed to the window ([`MailApp::agent_request`]): reading answers at once; a
//! command waits for the user's Allow or Deny, its reply sent once they answered; a picture of
//! the window is taken over the next frames. MailCraft's own switch decides, not the ArtCraft
//! Launcher's list of Craft apps (MailCraft isn't one of them).

#[cfg(any(target_os = "linux", target_os = "macos", all(target_os = "windows", target_arch = "x86_64")))]
pub(crate) mod store;

#[cfg(any(target_os = "linux", target_os = "macos", all(target_os = "windows", target_arch = "x86_64")))]
mod drafts;

#[cfg(any(target_os = "linux", target_os = "macos", all(target_os = "windows", target_arch = "x86_64")))]
mod meanings;
#[cfg(any(target_os = "linux", target_os = "macos", all(target_os = "windows", target_arch = "x86_64")))]
pub(crate) use meanings::forget_removed_accounts;

#[cfg(any(target_os = "linux", target_os = "macos", all(target_os = "windows", target_arch = "x86_64")))]
mod script_calls;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use craft_control::agents::{
    CONNECTION_FILE, Connection, PROBE_TIMEOUT, TOKEN_FILE, probe, read_connection, remove_connection, remove_stale_connection, write_connection,
};
use craft_control::server::{Hub, Protocol, Stop, Summary, Waits};
use craft_control::{ControlRequest, Effect};
use mailcraft_net::instance::presence;
use mailcraft_ui_egui::{AgentAnswer, MailApp};
use serde_json::{Value, json};

/// Longest request line taken (a command's params).
const MAX_LINE: usize = 4 << 20;
/// The most pictures of the window waiting at once.
const SHOTS_MAX: usize = 4;
/// How long a command waits for the user's answer: then it's refused, nothing run.
const ASK_WAIT: Duration = Duration::from_secs(600);
/// A request for the agents' store refused because there is no store to send it to.
const STORE_MISSING: &str = "agent store unavailable";
/// A change to the agents' store refused because agents may no longer run commands.
const STORE_CHANGES_OFF: &str = "AI agents may not run commands now: nothing was stored";

/// The data folder the token file goes in, for `craft-control`'s [`craft_control::auth::App`].
static DATA: OnceLock<PathBuf> = OnceLock::new();

fn app() -> craft_control::auth::App {
    craft_control::auth::App {
        name: "MailCraft",
        data_dir: || DATA.get().cloned(),
        env: |name| std::env::var_os(format!("MAILCRAFT_{name}")),
        utc: utc_text,
        default_port: 0,
    }
}

/// A time in seconds since the Unix epoch as UTC (`2026-11-23T09:30:00Z`), as the channel's
/// messages give times.
fn utc_text(secs: u64) -> String {
    let secs = i64::try_from(secs).unwrap_or(i64::MAX);
    let (y, m, d) = mailcraft_engine::model::dates::civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", t / 3600, t % 3600 / 60, t % 60)
}

/// What MailCraft's requests mean to the channel.
struct Mail;

/// The requests that change something, so the person may be asked before they run.
fn may_ask(method: &str) -> bool {
    matches!(method, "engine.execute" | "agents.scriptPropose" | "agents.scriptRun") || store_write(method)
}

/// What only the window can answer, which work in the background (design H) refuses at once
/// with [`presence::WINDOW_NEEDED`], running nothing: every request that changes something
/// (asked about in the window, or a claim on a task kept or given back), a proposal made or
/// taken back (design G: proposals wait in the window), and a look at the window or a picture of
/// it. `mailcraft-cli mcp` then starts the window, which takes over and asks. What only reads is
/// answered as the window answers it (a proposal read there is one MailCraft has no record of).
fn needs_the_window(method: &str) -> bool {
    may_ask(method) || proposes(method) || mailcraft_engine::agents::TASK_HOLDS.contains(&method) || matches!(method, "ui.inspect" | "ui.screenshot")
}

/// A proposal made or taken back: it changes what waits in the window, answered at once (never
/// waiting on the person, so never taken back when its client goes).
fn proposes(method: &str) -> bool {
    matches!(method, "engine.propose" | "engine.withdraw")
}

/// The requests that change the agents' store, run there once the person allowed them.
fn store_write(method: &str) -> bool {
    matches!(
        method,
        "agents.scratchWrite"
            | "agents.sessionCreate"
            | "agents.sessionEnd"
            | "agents.conversationCreate"
            | "agents.messageSend"
            | "agents.messageAcknowledge"
            | "agents.memberSet"
            | "agents.channelCreate"
            | "agents.channelSubscribe"
            | "agents.channelUnsubscribe"
            | "agents.channelPublish"
            | "agents.channelAcknowledge"
            | "agents.scriptWrite"
            | "agents.scriptShare"
            | "agents.scriptReview"
            | "agents.sqlExecute"
            | "agents.sqlShare"
            | "agents.sqlUnshare"
    ) || mailcraft_engine::agents::TASK_CHANGES.contains(&method)
        || mailcraft_engine::agents::DEAL_CHANGES.contains(&method)
}

/// The requests that only read the agents' store, sent there at once.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
fn store_read(method: &str) -> bool {
    matches!(
        method,
        "agents.scratchRead"
            | "agents.sessions"
            | "agents.events"
            | "agents.memorySearch"
            | "agents.conversations"
            | "agents.messages"
            | "agents.channelRead"
            | "agents.scripts"
            | "agents.script"
            | "agents.sqlQuery"
    ) || mailcraft_engine::agents::TASK_READS.contains(&method)
        || mailcraft_engine::agents::DEAL_READS.contains(&method)
}

/// The requests that need their draft from the agents' store before the window can ask about it.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
const SCRIPT_DRAFT_ASKS: [&str; 2] = ["agents.scriptPropose", "agents.scriptRun"];

impl Protocol for Mail {
    fn summary(&self, method: &str, params: &Value) -> Summary {
        let command = params.get("command").and_then(Value::as_str).unwrap_or_default();
        let what = if matches!(method, "engine.execute" | "engine.propose") { format!("`{method}` ({command})") } else { format!("`{method}`") };
        let needs_approval = may_ask(method);
        let changes = needs_approval || proposes(method) || mailcraft_engine::agents::TASK_HOLDS.contains(&method);
        let effect = if changes { Effect::Changes } else { Effect::ReadsOnly };
        Summary { what, effect, command: None, steps: None, long: needs_approval }
    }
    /// A request the person may be asked about is its client's own: when the client goes, by
    /// closing or by being killed, the question is taken back at once instead of staying on
    /// screen, where an Allow would run a command nobody is waiting for.
    fn cancel_on_disconnect(&self, method: &str) -> bool {
        may_ask(method)
    }
    fn document(&self) -> &'static str {
        "mailbox"
    }
    fn change_event(&self) -> &'static str {
        "mailbox.changed"
    }
    fn revision_method(&self) -> &'static str {
        "mailbox.revision"
    }
    fn docs(&self) -> &'static str {
        "docs/mcp.md"
    }
    fn capabilities(&self) -> Value {
        let methods = [
            "agents.read",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.tasks",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.task",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskOffer",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskClaim",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskRenew",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskRelease",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskFinish",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskReply",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.taskWithdraw",
            "engine.commands",
            "engine.execute",
            "engine.propose",
            "engine.proposal",
            "engine.proposals",
            "engine.withdraw",
            "ui.inspect",
            "ui.screenshot",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.memberSet",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.messageAcknowledge",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.messageSend",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.conversationCreate",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.sessionCreate",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.sessionEnd",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.conversations",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.messages",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.sessions",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.events",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scratchRead",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scratchWrite",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.memorySearch",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelCreate",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelSubscribe",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelUnsubscribe",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelPublish",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelRead",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.channelAcknowledge",
            "agents.scriptWrite",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scriptShare",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scripts",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.script",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scriptReview",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scriptPropose",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.scriptRun",
            // Scratch tables need the multi-process store, which Windows doesn't have.
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            "agents.sqlQuery",
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            "agents.sqlExecute",
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            "agents.sqlShare",
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            "agents.sqlUnshare",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.deals",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.dealSave",
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            "agents.dealLink",
        ];
        #[cfg(all(windows, target_arch = "x86_64"))]
        if store::installed_helper().is_none() {
            return json!({"methods":methods.into_iter().filter(|m|!m.starts_with("agents.") || *m=="agents.read").collect::<Vec<_>>()});
        }
        json!({"methods": methods.as_slice()})
    }
}

/// The channel while it listens.
struct Listening {
    stop: Stop,
    requests: Receiver<ControlRequest>,
    token_file: PathBuf,
    token: String,
}

/// The control channel, and the requests waiting for the user or for a picture.
pub(crate) struct Channel {
    dir: Option<PathBuf>,
    listening: Option<Listening>,
    /// Commands waiting for the user's answer, by the window's ticket, and since when.
    asking: Vec<(u64, ControlRequest, Instant)>,
    /// Script-draft requests waiting for their draft from the agents' store, and since when.
    fetching: Vec<(ControlRequest, Receiver<Value>, Instant)>,
    /// Pictures of the window asked for and not taken yet.
    shots: Arc<AtomicUsize>,
    /// It couldn't listen: not tried again until the setting changes.
    failed: bool,
    /// Work in the background serves it, with no window: what needs the person is refused at
    /// once ([`needs_the_window`]).
    background: bool,
    /// Kept scripts' calls to the agents' store, and the sessions they act as.
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    scripts: script_calls::ScriptCalls,
}

impl Channel {
    /// The channel for the data folder `dir` (none: never listens); the files a MailCraft that
    /// didn't close cleanly left there go: its connection file, and its token with no connection
    /// beside it (a live one, another window's, keeps its own).
    pub(crate) fn new(dir: Option<PathBuf>) -> Channel {
        if let Some(d) = &dir {
            let _ = DATA.set(d.clone());
            remove_stale_connection(d);
            if !d.join(CONNECTION_FILE).exists() {
                let token_file = d.join(TOKEN_FILE);
                let small = std::fs::metadata(&token_file).is_ok_and(|m| m.len() <= 4096);
                if let Some(token) = small.then(|| std::fs::read_to_string(&token_file).ok()).flatten() {
                    craft_control::auth::remove_token_file(&token_file, &token);
                }
            }
        }
        Channel {
            dir,
            listening: None,
            asking: Vec::new(),
            fetching: Vec::new(),
            shots: Arc::default(),
            failed: false,
            background: false,
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            scripts: script_calls::ScriptCalls::default(),
        }
    }

    /// The channel as work in the background serves it (design H, gap 16): reads answered as in
    /// the window, and what needs the person answered at once with [`presence::WINDOW_NEEDED`].
    pub(crate) fn in_background(self) -> Channel {
        Channel { background: true, ..self }
    }

    /// Kept scripts' agent sessions kept in `keys`, the system keychain, past a restart; where
    /// there's no agents' store, nothing is.
    pub(crate) fn with_script_keys(self, keys: Option<Arc<dyn mailcraft_net::worker::Credentials>>) -> Channel {
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        {
            let mut channel = self;
            if let Some(keys) = keys {
                channel.keep_script_sessions(keys);
            }
            channel
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64"))))]
        {
            let _ = keys;
            self
        }
    }

    /// Each frame: listening as the setting says, requests handed to the window, answers sent.
    pub(crate) fn follow(
        &mut self,
        app: &mut MailApp,
        ctx: &egui::Context,
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))] store: Option<&store::Events>,
    ) {
        let wanted = app.session.prefs.agents;
        match (&self.listening, wanted) {
            (None, true) if !self.failed => self.start(ctx),
            (Some(_), false) => {
                self.stop();
                app.agents_refuse_all(mailcraft_ui_egui::AGENTS_OFF);
            }
            (None, false) => self.failed = false,
            _ => {}
        }
        self.answer_decided(
            app,
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            store,
        );
        self.withdraw_stale(app);
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        self.take_fetched(app);
        // Kept scripts' calls are answered whether the channel listens or not: refused while agents are off.
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        {
            self.follow_scripts(app, store);
            if self.scripts.busy() {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
        }
        let Some(l) = &self.listening else { return };
        let requests: Vec<ControlRequest> = l.requests.try_iter().take(64).collect();
        for req in requests {
            self.take_request(
                app,
                ctx,
                req,
                #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
                store,
            );
        }
        if !self.asking.is_empty() || !self.fetching.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        keep_painting(&self.shots, ctx);
    }

    /// An agent's request: answered, sent to the agents' store, or waiting for the person or a
    /// picture of the window. With no window ([`Channel::in_background`]), what needs one is
    /// refused at once.
    fn take_request(
        &mut self,
        app: &mut MailApp,
        ctx: &egui::Context,
        req: ControlRequest,
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))] store: Option<&store::Events>,
    ) {
        // One the agent cancelled on its way here isn't run (the channel answered it).
        if req.ticket.is_cancelled() {
            return;
        }
        req.started.store(true, Ordering::Release);
        if self.background && needs_the_window(&req.method) {
            reply(&req, Err(presence::WINDOW_NEEDED.into()));
            return;
        }
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        let Some(req) = to_store(app, req, store) else { return };
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        if SCRIPT_DRAFT_ASKS.contains(&req.method.as_str()) {
            self.fetch_draft(app, req, store);
            return;
        }
        if req.method == "ui.screenshot" {
            if self.shots.load(Ordering::Acquire) >= SHOTS_MAX {
                reply(&req, Err("too many pictures of the window are waiting".into()));
            } else if let Err(e) = app.agent_may_picture() {
                reply(&req, Err(e));
            } else {
                // Taken once the next frame is drawn: sent from there.
                self.shots.fetch_add(1, Ordering::AcqRel);
                let shots = Arc::clone(&self.shots);
                ctx.request_screenshot(move |image| {
                    shots.fetch_sub(1, Ordering::AcqRel);
                    reply(&req, png(&image).map(|(data, w, h)| json!({"png": base64(&data), "width": w, "height": h})));
                });
                ctx.request_repaint();
            }
            return;
        }
        let since = Instant::now();
        let owner = Arc::clone(&req.ticket);
        match app.agent_request_while(&req.method, &req.params, move || since.elapsed() < ASK_WAIT && owner.take()) {
            AgentAnswer::Now(r) => reply(&req, r),
            // Asked about (the window brings itself forward and says so, `agents_asking_window`),
            // or a server's answer awaited: answered once decided.
            AgentAnswer::Asking(ticket) => self.asking.push((ticket, req, since)),
        }
    }

    fn answer_decided(
        &mut self,
        app: &mut MailApp,
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))] store: Option<&store::Events>,
    ) {
        for (ticket, answer) in app.agent_decisions() {
            if let Some(i) = self.asking.iter().position(|(t, ..)| *t == ticket) {
                let (_, mut req, _) = self.asking.remove(i);
                #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
                if store_write(&req.method) && answer.is_ok() {
                    if app.session.prefs.agents
                        && app.session.prefs.agents_run
                        && !req.ticket.is_cancelled()
                        && let Some(store) = store
                    {
                        // The kept script's revision a draft changes is the window's record, never
                        // the agent's.
                        if req.method == "agents.scriptWrite" {
                            req.params["baseRevision"] = answer.as_ref().map(|v| v["baseRevision"].clone()).unwrap_or_default();
                        }
                        // The window's deals are read again after the agent's change is stored. The
                        // store refuses a change to a deal naming an account kept from agents.
                        if mailcraft_engine::agents::DEAL_CHANGES.contains(&req.method.as_str()) {
                            if !name_hidden(&mut req, &app.session.agents_kept()) {
                                continue;
                            }
                            app.session.hub.reload();
                        }
                        store.request(req);
                        continue;
                    }
                    reply(&req, Err(if store.is_none() { STORE_MISSING } else { STORE_CHANGES_OFF }.into()));
                    continue;
                }
                reply(&req, answer);
            }
        }
    }

    /// The commands asked about that may no longer run are taken back from the window: those
    /// the agent cancelled (`control.cancel`), and those unanswered for [`ASK_WAIT`].
    fn withdraw_stale(&mut self, app: &mut MailApp) {
        let mut kept = Vec::with_capacity(self.asking.len());
        for (ticket, req, since) in self.asking.drain(..) {
            if req.ticket.is_cancelled() {
                app.agent_withdraw(ticket);
            } else if since.elapsed() >= ASK_WAIT {
                app.agent_withdraw(ticket);
                reply(&req, Err("the user didn't answer within ten minutes: nothing ran".into()));
            } else {
                kept.push((ticket, req, since));
            }
        }
        self.asking = kept;
    }

    fn start(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.dir.clone() else {
            self.failed = true;
            return;
        };
        match listen(&dir, ctx) {
            Ok(l) => {
                log::info!("AI agents: listening on 127.0.0.1:{}", l.stop.port());
                self.listening = Some(l);
            }
            Err(e) => {
                log::warn!("AI agents: can't listen ({e})");
                self.failed = true;
            }
        }
    }

    /// Stop listening: the connection file and the token go, and every request still waiting is
    /// refused.
    pub(crate) fn stop(&mut self) {
        let Some(l) = self.listening.take() else { return };
        // Answered first: stopping ends the connections they'd be answered on (once the port is
        // closed, which gives the answers time to go out).
        for (_, req, _) in self.asking.drain(..) {
            reply(&req, Err(mailcraft_ui_egui::AGENTS_OFF.into()));
        }
        for (req, ..) in self.fetching.drain(..) {
            reply(&req, Err(mailcraft_ui_egui::AGENTS_OFF.into()));
        }
        if let Some(dir) = &self.dir {
            remove_connection(dir, std::process::id());
        }
        craft_control::auth::remove_token_file(&l.token_file, &l.token);
        l.stop.stop();
    }
}

/// Sends `req` to the agents' store when it goes there without the person: what only reads the
/// store, and a claim's renewal or release ([`mailcraft_engine::agents::TASK_HOLDS`]), which grant
/// nothing new (while agents may run commands). Any other request is given back, for the window.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
fn to_store(app: &MailApp, mut req: ControlRequest, store: Option<&store::Events>) -> Option<ControlRequest> {
    let method = req.method.as_str();
    let reads = store_read(method);
    let holds = mailcraft_engine::agents::TASK_HOLDS.contains(&method);
    if !reads && !holds {
        return Some(req);
    }
    let prefs = &app.session.prefs;
    // The deals naming an account kept from agents are left out by the store.
    if mailcraft_engine::agents::DEAL_READS.contains(&method) && !name_hidden(&mut req, &app.session.agents_kept()) {
        return None;
    }
    match store {
        _ if holds && !(prefs.agents && prefs.agents_run) => reply(&req, Err(STORE_CHANGES_OFF.into())),
        Some(store) => store.request(req),
        None => reply(&req, Err(STORE_MISSING.into())),
    }
    None
}

/// The accounts kept from agents named in a deal request's params (`hidden`), over whatever the
/// agent sent, for the store to leave out or refuse the deals naming one. Params that aren't an
/// object are answered as invalid (false): indexing them to insert would panic.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
fn name_hidden(req: &mut ControlRequest, hidden: &[String]) -> bool {
    match req.params.as_object_mut() {
        Some(params) => {
            params.insert("hidden".into(), json!(hidden));
            true
        }
        None => {
            reply(req, Err("invalid deal parameters".into()));
            false
        }
    }
}

/// Listen on a free loopback port with a new token, the token in an owner-only file and the
/// connection file published in `dir`.
fn listen(dir: &Path, ctx: &egui::Context) -> Result<Listening, String> {
    // Another MailCraft on this data folder that lets agents in already keeps them: its token
    // and connection file aren't written over (a second window, where the single-instance check
    // can't keep one out, may be running without the mail).
    if let Ok(Some(c)) = read_connection(dir)
        && c.pid != std::process::id()
        && probe(c.port, PROBE_TIMEOUT)
    {
        return Err(format!("another MailCraft (process {}) lets AI agents in on this data folder", c.pid));
    }
    let token = craft_control::server::new_token().ok_or("no token: the system's random source didn't answer")?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token_file = dir.join(TOKEN_FILE);
    app().write_token_file(&token_file, &token).map_err(|e| e.to_string())?;
    let wake = ctx.clone();
    // Return a pending ticket promptly. Its owner can cancel on this same connection
    // while the approval remains open for ASK_WAIT.
    let waits = Waits { long: Duration::from_millis(200), ..Waits::default() };
    let hub = Arc::new(Hub::new(Mail, move || mailcraft_ui_egui::wake(&wake), MAX_LINE).with_waits(waits));
    let (tx, requests) = channel();
    let stop = hub.listen_stoppable(listener, token.clone(), tx, false).map_err(|e| e.to_string())?;
    let version = format!("MailCraft {}", env!("CARGO_PKG_VERSION"));
    if let Err(e) = write_connection(dir, &Connection::new(port, token_file.clone(), version)) {
        stop.stop();
        craft_control::auth::remove_token_file(&token_file, &token);
        return Err(e.to_string());
    }
    Ok(Listening { stop, requests, token_file, token })
}

fn reply(req: &ControlRequest, r: Result<Value, String>) {
    let v = match r {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(error) => json!({"ok": false, "error": error}),
    };
    let _ = req.reply.send(v);
}

/// A picture of the window as PNG, and its size.
fn png(image: &egui::ColorImage) -> Result<(Vec<u8>, usize, usize), String> {
    let [w, h] = image.size;
    let rgba: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    let buffer = image::RgbaImage::from_raw(u32::try_from(w).map_err(|e| e.to_string())?, u32::try_from(h).map_err(|e| e.to_string())?, rgba)
        .ok_or("the picture's size doesn't match its pixels")?;
    let mut out = std::io::Cursor::new(Vec::new());
    buffer.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok((out.into_inner(), w, h))
}

/// Standard base64 with padding (RFC 4648), as MCP's image content carries a picture.
fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk.first().copied().unwrap_or(0), chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            let c = T.get(((n >> shift) & 63) as usize).copied().unwrap_or(b'=');
            out.push(if i <= chunk.len() { char::from(c) } else { '=' });
        }
    }
    out
}

/// Frames go on while a picture of the window is on its way: egui-wgpu reads it back only at a
/// later frame, and an idle window drew none until its next idle frame, twenty seconds on (as
/// DeckCraft found, b760926b).
fn keep_painting(shots: &AtomicUsize, ctx: &egui::Context) {
    if shots.load(Ordering::Acquire) > 0 {
        ctx.request_repaint_after(Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_creation_uses_the_approval_wait_and_reports_a_write() {
        let summary = Mail.summary("agents.sessionCreate", &json!({}));
        assert!(summary.long);
        assert!(matches!(summary.effect, Effect::Changes));
        let replay = Mail.summary("agents.events", &json!({}));
        assert!(!replay.long);
        assert!(matches!(replay.effect, Effect::ReadsOnly));
        // Keeping or giving back a claim changes the store but waits for no one.
        for method in mailcraft_engine::agents::TASK_HOLDS {
            let hold = Mail.summary(method, &json!({}));
            assert!(!hold.long && !Mail.cancel_on_disconnect(method), "{method}");
            assert!(matches!(hold.effect, Effect::Changes), "{method}");
        }
    }

    /// An approved task change that can't reach the store is refused in words about the store,
    /// not about creating a session.
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    #[test]
    fn an_approved_task_change_without_a_store_says_the_store_is_unavailable() {
        use mailcraft_engine::{Session, model::dates::Clock};
        let mut app = MailApp::new(
            Session::open(None, Clock::new(0, 0)),
            Box::new(mailcraft_ui_egui::NullBackend),
            Box::new(mailcraft_ui_egui::NullServices(0)),
        );
        app.session.prefs.agents = true;
        app.session.prefs.agents_run = true;
        let mut channel = Channel::new(None);
        let params = json!({"session":2,"credential":"0".repeat(36),"task":7,"outcome":"done","result":"Summarised"});
        let (req, answer) = ControlRequest::new("agents.taskFinish", params);
        let AgentAnswer::Asking(ticket) = app.agent_request(&req.method, &req.params) else { panic!("finishing a task is asked about") };
        channel.asking.push((ticket, req, Instant::now()));
        app.agent_decide(ticket, true, false);
        channel.answer_decided(&mut app, None);
        assert_eq!(answer.recv_timeout(Duration::from_secs(1)).unwrap(), json!({"ok":false,"error":STORE_MISSING}));
    }

    /// Design H, gap 16: work in the background answers an agent's reads as the window does, and
    /// what needs the person (a command, any change to the agents' store, a claim kept or given
    /// back, a look at the window or a picture of it) at once with "window needed", running
    /// nothing and asking no one; the window asks.
    #[test]
    fn in_the_background_what_needs_the_person_needs_the_window() {
        use mailcraft_engine::{Session, model::dates::Clock};
        let mut app = MailApp::new(
            Session::open(None, Clock::new(0, 0)),
            Box::new(mailcraft_ui_egui::NullBackend),
            Box::new(mailcraft_ui_egui::NullServices(0)),
        );
        app.session.prefs.agents = true;
        app.session.prefs.agents_run = true;
        let ctx = egui::Context::default();
        let mut c = Channel::new(None).in_background();
        let send = |c: &mut Channel, app: &mut MailApp, method: &str, params: Value| {
            let (req, answer) = ControlRequest::new(method, params);
            c.take_request(
                app,
                &ctx,
                req,
                #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
                None,
            );
            answer.recv_timeout(Duration::from_millis(100)).ok()
        };
        let mut asks: Vec<&str> =
            vec!["engine.execute", "engine.propose", "engine.withdraw", "agents.scriptPropose", "agents.scriptRun", "ui.inspect", "ui.screenshot"];
        asks.extend([
            "agents.scratchWrite",
            "agents.sessionCreate",
            "agents.messageSend",
            "agents.channelPublish",
            "agents.scriptWrite",
            "agents.sqlExecute",
        ]);
        asks.extend(mailcraft_engine::agents::TASK_CHANGES);
        asks.extend(mailcraft_engine::agents::DEAL_CHANGES);
        asks.extend(mailcraft_engine::agents::TASK_HOLDS);
        for method in asks {
            let got = send(&mut c, &mut app, method, json!({"command": "view.calendar"}));
            assert_eq!(got, Some(json!({"ok": false, "error": presence::WINDOW_NEEDED})), "{method}");
        }
        assert!(c.asking.is_empty() && c.fetching.is_empty(), "no one asked");
        assert!(app.agent_decisions().is_empty());
        let read = send(&mut c, &mut app, "engine.commands", json!({})).expect("answered");
        assert_eq!(read["ok"], true, "{read}");
        let read = send(&mut c, &mut app, "agents.read", json!({"what": "accounts"})).expect("answered");
        assert_ne!(read["error"], presence::WINDOW_NEEDED, "{read}");
        // The window asks the person.
        let mut window = Channel::new(None);
        assert_eq!(send(&mut window, &mut app, "engine.execute", json!({"command": "view.calendar"})), None, "waits for the person");
        assert_eq!(window.asking.len(), 1);
        // A proposal is answered at once: what came of it is read later, its connection gone.
        let made = send(&mut window, &mut app, "engine.propose", json!({"command": "view.people"})).expect("answered at once");
        assert_eq!(made["result"]["state"], "waiting", "{made}");
        assert_eq!(window.asking.len(), 1, "nothing of it waits on the channel");
        let id = made["result"]["proposal"].clone();
        // The person allows it (its ticket the window's next after the command's).
        app.agent_decide(window.asking[0].0 + 1, true, false);
        let read = send(&mut window, &mut app, "engine.proposal", json!({"proposal": id})).expect("answered");
        assert_eq!(read["result"]["state"], "ran", "{read}");
    }

    #[test]
    fn base64_as_rfc_4648_says() {
        for (data, want) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"fooba", "Zm9vYmE="),
            (b"foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(data), want);
        }
    }

    /// Turned off, nothing of the channel stays in the data folder: no connection file, no token,
    /// and no process file beside the token. Nor does what a MailCraft that crashed left.
    #[test]
    fn the_channel_leaves_no_files_behind() {
        let dir = std::env::temp_dir().join(format!("mailcraft-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let left = |dir: &Path| {
            let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        let ctx = egui::Context::default();
        let mut c = Channel::new(Some(dir.clone()));
        c.start(&ctx);
        assert!(c.listening.is_some() && !c.failed);
        assert_eq!(left(&dir), ["agent-connection.json", "agent-control.pid", "agent-control.token"]);
        c.stop();
        assert_eq!(left(&dir), Vec::<String>::new());
        // Crashed while listening: the connection file names a port no one listens on any more.
        c.start(&ctx);
        let port = read_connection(&dir).unwrap().map(|c| c.port).unwrap();
        if let Some(l) = c.listening.take() {
            l.stop.stop();
        }
        // On Linux a program another test starts holds a copy of the closed listener until it
        // runs, and the port answers meanwhile.
        let end = Instant::now() + Duration::from_secs(10);
        while probe(port, PROBE_TIMEOUT) {
            assert!(Instant::now() < end, "the port still answers");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(left(&dir).len(), 3);
        let _ = Channel::new(Some(dir.clone()));
        assert_eq!(left(&dir), Vec::<String>::new());

        // Another MailCraft on the folder lets agents in already (it listens): its files stay as
        // they are, and this one doesn't listen.
        let theirs = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = theirs.local_addr().unwrap().port();
        let mine = Connection::new(port, dir.join(TOKEN_FILE), "MailCraft");
        write_connection(&dir, &Connection { pid: mine.pid.wrapping_add(1), ..mine }).unwrap();
        std::fs::write(dir.join(TOKEN_FILE), "theirs").unwrap();
        let mut second = Channel::new(Some(dir.clone()));
        second.start(&ctx);
        assert!(second.listening.is_none() && second.failed);
        assert_eq!(std::fs::read_to_string(dir.join(TOKEN_FILE)).unwrap(), "theirs");
        assert_eq!(read_connection(&dir).unwrap().map(|c| c.port), Some(port));
        drop(theirs);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A picture waiting has the window drawn again soon; none waiting, nothing more is asked.
    #[test]
    fn a_picture_on_its_way_keeps_the_window_drawing() {
        let ctx = egui::Context::default();
        let asked: Arc<std::sync::Mutex<Vec<Duration>>> = Arc::default();
        let noted = asked.clone();
        ctx.set_repaint_observer(move |r| noted.lock().unwrap().push(r.delay));
        let shots = AtomicUsize::new(0);
        keep_painting(&shots, &ctx);
        assert!(asked.lock().unwrap().is_empty(), "nothing waiting");
        shots.store(1, Ordering::Release);
        keep_painting(&shots, &ctx);
        assert_eq!(*asked.lock().unwrap(), [Duration::from_millis(30)], "a picture on its way");
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod mailbox_clients;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod channel_clients;
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod deal_clients;
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod moved_clients;
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod session_end_clients;
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod table_clients;
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod task_clients;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod script_clients;
