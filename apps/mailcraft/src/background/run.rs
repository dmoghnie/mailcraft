//! The background process working: MailCraft put together as the window is (`startup/assemble.rs`)
//! over a bare egui context, with no window, fonts or GPU; then pass after pass of the window's
//! own logic (`MailApp::logic`: mail taken in, `Session::tick`'s timers, automations, waiting
//! work, backups when away), with the agents' store followed and the settings kept, until it's
//! asked to let the data folder go (a window or the CLI starting), to end (turned off, or the
//! system's signal), or its passes keep failing.
//!
//! The AI agents' control channel is served here while agents are let in, its connection file in
//! the data folder as the window's is: their reads are answered, and what needs the person is
//! answered "window needed" at once (`mailcraft-cli mcp` then starts the window, which takes
//! over and asks).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use mailcraft_net::instance::presence;
use mailcraft_ui_egui::{MailApp, Services};

use super::waking::Waker;
use crate::desktop::launch::Launch;
use crate::desktop::{self, Desktop, start::Made};
use crate::platform::background_agent::opening::Opening;
use crate::platform::background_agent::status::{self, Mode, Status};
use crate::startup::{self, args::Handed, single_instance};

/// How many failed passes within [`PANICS_WITHIN`] end the process, to start again a minute
/// later (`Ended::Restart`).
const PANICS_MOST: usize = 3;
const PANICS_WITHIN: Duration = Duration::from_secs(600);
/// How often the settings are written while it works, when they've changed (the window's own).
const KEEP_STATE_EVERY: Duration = Duration::from_secs(5);
/// A pass that took longer than this is logged (how long, never what it did).
const PASS_SLOW: Duration = Duration::from_secs(1);
/// How long it waits for the data files to open (a big one not closed properly is checked).
const OPEN_WAIT: Duration = Duration::from_secs(3600);
/// From the moment it begins to let the data folder go, how long its waits may take before it
/// seals the data files: the agents' store stopped, an import paused, a backup stopped, and then
/// messages being sent waited for as long as is left. The window starting waits
/// [`presence::YIELD_WAIT`] for it, and the system's signal to end (signing out) gives it the
/// login agent's `ExitTimeOut` (30 s): what's left after this seals, writes and ends. A message
/// still being sent past it is left in the Outbox, as a window closing after its own wait leaves
/// one.
pub(super) const LET_GO_BY: Duration = Duration::from_secs(20);
/// The longest the agents' store is waited for as it stops (its helper's PostgreSQL shutting
/// down), first: with an import paused and a backup stopped after it (10 and 5 s at most), what's
/// left of [`presence::YIELD_WAIT`] seals the data files. A helper slower than that is left to end
/// by itself; the window opens the agents' store again once it has.
pub(super) const AGENTS_STOP_MOST: Duration = Duration::from_secs(10);

/// What asks the working process for its next pass, and to end: made before it begins, so the
/// system's signal to end is heard while its data files open too (wave 2's reviewer: it was
/// listened for only once they had, and a signal meanwhile ended it with them unsealed).
#[derive(Clone, Default)]
pub(super) struct Asking {
    pub(super) waker: Arc<Waker>,
    /// The system asked it to end (a signal).
    pub(super) stop: Arc<AtomicBool>,
}

impl Asking {
    /// The system's signal to end (signing out, launchd letting the agent go) stops it as being
    /// turned off does, and wakes it.
    pub(super) fn stop_on_signals(&self) {
        let (stop, waker) = (Arc::clone(&self.stop), Arc::clone(&self.waker));
        super::signals::on_end(move || {
            stop.store(true, Ordering::Release);
            waker.ask(Duration::ZERO);
        });
    }

    /// Whether the system asked it to end.
    pub(super) fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

/// How a start went.
pub(super) enum Begun {
    /// It works on the data folder.
    Working(Box<Working>),
    /// A window has the data folder (one answers on its socket, or holds its lock): it waits.
    Window,
}

/// Why working ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ended {
    /// The window (or the CLI) wants the data folder: it waits on standby.
    Yield,
    /// Turned off, or the system ends it (signed out): it ends.
    Quit,
    /// Its passes keep failing: it lets everything go and starts again later.
    Restart,
}

/// MailCraft working with no window.
pub(super) struct Working {
    root: PathBuf,
    ctx: egui::Context,
    app: MailApp,
    agents: desktop::agents::Channel,
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    agent_events: Option<desktop::agents::store::Events>,
    /// Answering the window, the CLI and `--background off` (none: the socket couldn't be had;
    /// the window's lock, looked at each pass, still tells it to let go).
    server: Option<single_instance::Server>,
    settings: Option<desktop::state_writer::StateWriter>,
    waker: Arc<Waker>,
    /// The system asked it to end (a signal).
    stop: Arc<AtomicBool>,
    /// Whether the computer is on battery or in Low Power Mode, as followed by `power.rs` (none:
    /// not followed, as in tests).
    power: Option<Arc<AtomicBool>>,
    /// The passes made, counted.
    passes: Arc<AtomicU64>,
    status: Status,
    written: Instant,
    kept: Instant,
    panics: Vec<Instant>,
    /// Its lock on the data folder, held for as long as this is: last, so it's let go after
    /// everything else (a test's process goes on; the real one lets it go only by ending or
    /// being replaced). Never read but by a test.
    #[cfg_attr(not(test), allow(dead_code))]
    lease: presence::Lease,
}

/// Begin working on `root`, holding its background lock (`lease`), woken and stopped through
/// `asking`; `agents`: with the agents' store (tests start none).
pub(super) fn begin(launch: &Launch, root: &Path, lease: presence::Lease, asking: Asking, agents: bool) -> Result<Begun, String> {
    let server = match single_instance::claim(root, &Handed::default(), true) {
        single_instance::Claim::Primary(server) => {
            server.answer_as_background();
            Some(server)
        }
        single_instance::Claim::Shown => return Ok(Begun::Window),
        _ => {
            log::warn!("background work: no socket to be asked on; the window's lock is looked at instead");
            None
        }
    };
    // A window that started between this process's look at its lock and its socket asked
    // nobody: looked at again now that the socket answers.
    if presence::foreground_held(root) {
        if let Some(s) = &server {
            s.close();
        }
        return Ok(Begun::Window);
    }
    let files = launch.files();
    let mut moved = None;
    let store = launch.open_store(files.as_deref(), &mut moved);
    let ctx = egui::Context::default();
    let Asking { waker, stop } = asking;
    {
        let waker = Arc::clone(&waker);
        ctx.set_request_repaint_callback(move |info| waker.ask(info.delay));
    }
    let (now, offset) = Desktop::default().clock();
    let build_sha = option_env!("MAILCRAFT_BUILD_SHA").filter(|s| !s.trim().is_empty()).map(str::to_string);
    let made = Made { clock: mailcraft_engine::model::dates::Clock::new(now, offset), portable: false, sample: launch.sample, build_sha };
    let (_progress, opened) = {
        let made = made.clone();
        desktop::boot::open(store, Some(root.to_path_buf()), moved, move |store| desktop::start::session(store, made))
    };
    let opened = opened.recv_timeout(OPEN_WAIT).map_err(|e| format!("the data files didn't open ({e})"))?;
    let mut state_path = launch.state_path();
    let (saved_ui, writes) = state_path.as_deref().map_or((None, true), settings_at);
    if !writes {
        log::warn!("background work: the settings couldn't be read, and are left as they are for the window");
        state_path = None;
    }
    let organisation = desktop::organisation::read(None);
    let org_logo = organisation.effective(&[]).logo.as_deref().and_then(desktop::organisation::logo);
    let parts = startup::assemble::Parts {
        made,
        root: agents.then(|| root.to_path_buf()),
        desktop: Desktop {
            base: launch.base.clone(),
            clicks: desktop::notified::Clicks::waking(&ctx),
            opening: Some(Opening { exe: std::env::current_exe().unwrap_or_default(), data: launch.chosen.then(|| root.to_path_buf()) }),
            ..Default::default()
        },
        saved_ui,
        settings_trouble: None,
        theme: None,
        organisation: (organisation, org_logo),
        chrome: false,
    };
    let startup::assemble::Assembled {
        app,
        agents,
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        agent_events,
    } = startup::assemble::assemble(&ctx, opened, parts, |_| {});
    let mut app = app;
    // AI agents' reads are answered here, while agents are let in; what needs the person needs
    // the window, which `mailcraft-cli mcp` starts.
    let agents = agents.in_background();
    if let Some(s) = &server {
        s.connect(&ctx);
    }
    // What automations propose is noted for the window (`background_agent/proposals.rs`).
    app.keep_automation_reports();
    // No one is there to fill in a form an MCP server asks for: it's put aside at once.
    app.work_unattended();
    log::info!("background work: working on the data folder");
    Ok(Begun::Working(Box::new(Working {
        root: root.to_path_buf(),
        ctx,
        app,
        agents,
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        agent_events,
        server,
        settings: state_path.map(desktop::state_writer::StateWriter::new),
        waker,
        stop,
        power: None,
        passes: Arc::default(),
        status: status::begin(root, Mode::Working),
        written: Instant::now(),
        kept: Instant::now(),
        panics: Vec::new(),
        lease,
    })))
}

/// The settings (`ui.json`) work in the background runs on, and whether it may write them. A file
/// that's there but can't be read, or doesn't hold settings, is left as it is: the window sets a
/// damaged one aside and says so as it starts (`desktop::state_writer::read`), and written over
/// from here first, with what MailCraft starts with, the person's settings would be gone unsaid.
pub(super) fn settings_at(path: &Path) -> (Option<serde_json::Value>, bool) {
    match std::fs::read(path) {
        Ok(bytes) => {
            // A byte order mark some editors save, as the window reads past it.
            let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
            match serde_json::from_slice::<serde_json::Value>(text) {
                Ok(v) if v.is_object() => (Some(v), true),
                _ => (None, false),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (None, true),
        Err(_) => (None, false),
    }
}

impl Working {
    /// Work until asked to stop: why it stopped.
    pub(super) fn work(&mut self) -> Ended {
        loop {
            let began = Instant::now();
            if let Some(ended) = self.asked() {
                return ended;
            }
            self.pass();
            if let Some(ended) = self.asked() {
                return ended;
            }
            self.waker.wait(began);
        }
    }

    /// What it's been asked: to end (a signal, or turned off), to let the data folder go (the
    /// window or the CLI asked, or holds its lock), or nothing; a run of failed passes restarts
    /// it.
    pub(super) fn asked(&mut self) -> Option<Ended> {
        let server = self.server.as_ref();
        if self.stop.load(Ordering::Acquire) || server.is_some_and(single_instance::Server::asked_to_quit) {
            return Some(Ended::Quit);
        }
        if server.is_some_and(single_instance::Server::asked_to_yield) || presence::foreground_held(&self.root) {
            return Some(Ended::Yield);
        }
        let now = Instant::now();
        self.panics.retain(|at| now.saturating_duration_since(*at) < PANICS_WITHIN);
        (self.panics.len() >= PANICS_MOST).then_some(Ended::Restart)
    }

    /// One pass of the window's logic, with nothing drawn; a panic in it is logged by where it
    /// happened (`logfile::log_panics`) and counted.
    pub(super) fn pass(&mut self) {
        let began = Instant::now();
        self.passes.fetch_add(1, Ordering::Relaxed);
        self.follow_low_power();
        let Working { ctx, app, server, agents, .. } = self;
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        let events = self.agent_events.as_ref();
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| {
                // A backup `mailcraft-cli backup` asked for, as the window takes it.
                if let Some(s) = server.as_ref() {
                    s.follow_backups(&mut app.session);
                }
                // AI agents' requests, then the agents' store's answers, as the window takes them.
                agents.follow(
                    app,
                    ctx,
                    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
                    events,
                );
                #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
                if let Some(events) = events {
                    events.follow(app);
                }
                app.logic(ctx);
            });
        }));
        if ran.is_err() {
            log::error!("background work: a pass stopped unexpectedly (the log says where)");
            self.panics.push(Instant::now());
        }
        self.keep_state(false);
        self.note_pass();
        let took = began.elapsed();
        if took > PASS_SLOW {
            log::info!("background work: a pass took {} ms", took.as_millis());
        }
    }

    /// On battery or in Low Power Mode, what's done ahead of need waits (`power.rs`).
    fn follow_low_power(&mut self) {
        let Some(low) = self.power.as_ref().map(|p| p.load(Ordering::Acquire)) else { return };
        if self.app.session.low_power() != low {
            log::info!("background work: {}", if low { "on battery or low power: what's done ahead of need waits" } else { "plugged in" });
            self.app.session.set_low_power(low);
        }
    }

    /// Where the power comes from followed, a pass asked for as it changes.
    pub(super) fn follow_power(&mut self) {
        let waker = Arc::clone(&self.waker);
        self.power = super::power::follow(move || waker.ask(Duration::ZERO));
    }

    /// The settings written when they've changed (agents and automations change them too).
    fn keep_state(&mut self, force: bool) {
        if !force && self.kept.elapsed() < KEEP_STATE_EVERY {
            return;
        }
        self.kept = Instant::now();
        if let Some(w) = &mut self.settings {
            w.keep(self.app.saved_state());
        }
    }

    /// The pass noted in the status file, at most every [`status::WRITE_EVERY`]; what automations
    /// proposed, for the window.
    fn note_pass(&mut self) {
        let now = status::now();
        let reports = self.app.take_kept_automation_reports();
        if !reports.is_empty() {
            self.status.last_automation = Some(now);
            crate::platform::background_agent::proposals::note(&self.root, &reports, now);
        }
        self.status.last_pass = Some(now);
        if self.written.elapsed() >= status::WRITE_EVERY {
            self.written = Instant::now();
            status::write(&self.root, &self.status);
        }
    }

    /// Let everything go but the lock, in the window's order as it closes: the agents' store
    /// (its PostgreSQL ended, waited for [`AGENTS_STOP_MOST`] at most), the settings written,
    /// the accounts stopped and the messages being sent waited for (within [`LET_GO_BY`] of
    /// beginning), the data files sealed, the socket closed, the log written. The lock goes as
    /// the process ends or is replaced, after everything it guards.
    pub(super) fn shut_down(&mut self, ended: Ended) {
        let sends_by = Instant::now().checked_add(LET_GO_BY);
        log::info!("background work: {ended:?}");
        // Nothing listens any more, and what agents did last is written (issue #553).
        self.agents.close(&mut self.app);
        startup::assemble::let_agents_go(
            &mut self.agents,
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            &mut self.agent_events,
            Some(AGENTS_STOP_MOST),
        );
        self.keep_state(true);
        if let Some(w) = &mut self.settings {
            w.close();
        }
        status::write(&self.root, &self.status);
        startup::assemble::seal(&mut self.app, false, sends_by);
        if let Some(s) = &self.server {
            s.close();
        }
        log::logger().flush();
    }

    /// The passes it has made, counted as it makes them (a test's look).
    #[cfg(test)]
    pub(super) fn passes(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.passes)
    }

    /// Whether it still holds its lock (a test's look).
    #[cfg(test)]
    pub(super) fn holds(&self) -> bool {
        self.lease.holds()
    }

    /// The app it works with (a test's look).
    #[cfg(test)]
    pub(super) fn app(&mut self) -> &mut MailApp {
        &mut self.app
    }
}
