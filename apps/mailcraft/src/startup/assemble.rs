//! MailCraft put together once its data files are open, and taken apart in order as it ends:
//! the session's keys (chats sealed, what a data folder from another computer lacks), the
//! agents' store, the worker pool over the store, the app over them and the AI agents' control
//! channel. Nothing here draws: what only a window needs (its fonts, its title, the commands it
//! was started with) is the caller's, so a process with no window can be put together the same
//! way.

use std::path::PathBuf;
use std::sync::Arc;

use mailcraft_engine::store::Store;
use mailcraft_net::worker::{Credentials, Pool};
use mailcraft_ui_egui::{Backend, MailApp};

use crate::desktop::{self, Desktop, PoolBackend, start::Made};
use crate::platform::secrets::{self, Keychain};

/// What MailCraft is put together with, besides its data files.
pub(crate) struct Parts {
    /// What the session is made with when opening the data files made none.
    pub(crate) made: Made,
    /// The data folder MailCraft runs on (none: the agents' store and control channel aren't
    /// started).
    pub(crate) root: Option<PathBuf>,
    /// The desktop's services as the caller has them; the data files' folder, a move carried
    /// out, portable or not and the data folder are filled in here.
    pub(crate) desktop: Desktop,
    /// The settings (`ui.json`) as they were read at start.
    pub(crate) saved_ui: Option<serde_json::Value>,
    /// What went wrong reading them, to be said.
    pub(crate) settings_trouble: Option<mailcraft_ui_egui::SettingsTrouble>,
    /// `--light` (false) or `--dark` (true), over the settings.
    pub(crate) theme: Option<bool>,
    /// The organisation's profile, and its logo's bytes (issue #245).
    pub(crate) organisation: (mailcraft_engine::policy::Organisation, Option<Vec<u8>>),
    /// Listen for MailCraft's Chrome extension in the data folder: the window's, never the
    /// sample mailbox's (it mustn't take the person's real Chrome) or work in the background's
    /// (no one is there to allow it).
    pub(crate) chrome: bool,
}

/// MailCraft put together: the app, and the AI agents' ways in.
pub(crate) struct Assembled {
    pub(crate) app: MailApp,
    /// AI agents' control channel, while the user lets them in (issue #255).
    pub(crate) agents: desktop::agents::Channel,
    /// The agents' store, where this system has one.
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    pub(crate) agent_events: Option<desktop::agents::store::Events>,
}

/// Put MailCraft together over what the data files `opened` with. `dressed` runs on the app as
/// soon as it's made, before its settings are restored (the window's title and fonts).
pub(crate) fn assemble(ctx: &egui::Context, opened: desktop::boot::Opened, parts: Parts, dressed: impl FnOnce(&mut MailApp)) -> Assembled {
    let Parts { made, root, desktop, saved_ui, settings_trouble, theme, organisation: (organisation, org_logo), chrome } = parts;
    let desktop::boot::Opened { store, session: made_session, moved } = opened;
    // The store opened with: the plain cache when folders from before couldn't come
    // into data files, none if opening failed altogether.
    let desktop_data = store.as_ref().and_then(Store::data_files_dir);
    let app_portable = made.portable;
    let app_sample = made.sample;
    let mut session = made_session.unwrap_or_else(|| desktop::start::session(None, made));
    let mut kept_elsewhere = (Vec::new(), Vec::new(), 0);
    // The agents' store, started before the pool so search by meaning's vectors are
    // kept there from the first pass (the pool keeps them in files where it isn't).
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    let agent_events = root.as_deref().and_then(|dir| desktop::agents::store::Events::start(dir, ctx.clone()));
    // Where kept scripts' agent sessions are kept past a restart: the passwords' keychain.
    let mut script_keys: Option<Arc<dyn Credentials>> = None;
    let backend: Box<dyn Backend> = match store {
        Some(store) => {
            // Portable: passwords and sign-ins in memory, and in this computer's keychain
            // only for the accounts the user asked to have kept here (issue #260).
            let creds: Arc<dyn Credentials> =
                if app_portable { Arc::new(secrets::Remembering::new(Arc::new(Keychain::PORTABLE))) } else { secrets::kept(app_sample) };
            // The assistant's chats sealed with a key in the keychain (gap 41); a
            // portable copy keeps no keys, so its chats stay plain.
            if !app_portable {
                session.lock_chats_with(Arc::new(desktop::start::chat_keys::ChatKeys(Arc::clone(&creds))));
            }
            // A data folder from another computer: what this keychain lacks (issue 128).
            kept_elsewhere = desktop::start::moved_in::kept_elsewhere(&mut session, creds.as_ref(), root.as_deref());
            script_keys = Some(Arc::clone(&creds));
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            let meanings = agent_events.as_ref().map(|events| {
                let meanings = Arc::new(events.meanings());
                desktop::agents::forget_removed_accounts(meanings.clone(), &store);
                meanings
            });
            let mut pool = Pool::new(store, creds);
            // The open window's connection for agents and its key, and what work in the
            // background is doing and noted for the window: never in a backup.
            pool.leave_out_of_backups(&[
                craft_control::agents::CONNECTION_FILE,
                craft_control::agents::TOKEN_FILE,
                crate::platform::background_agent::status::FILE,
                crate::platform::background_agent::proposals::FILE,
            ]);
            #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
            let pool = {
                let mut pool = pool;
                if let Some(meanings) = meanings {
                    pool.set_meanings(meanings);
                }
                pool
            };
            #[cfg(target_os = "macos")]
            let pool = {
                let mut pool = pool;
                if let (true, Some(data)) = (chrome && !app_sample, root.as_deref()) {
                    listen_for_chrome(&mut pool, data);
                }
                pool
            };
            #[cfg(not(target_os = "macos"))]
            let _ = chrome;
            let ctx = ctx.clone();
            pool.set_waker(Arc::new(move || mailcraft_ui_egui::wake(&ctx)));
            Box::new(PoolBackend(pool))
        }
        None => Box::new(mailcraft_ui_egui::NullBackend),
    };
    let mut app =
        MailApp::new(session, backend, Box::new(Desktop { data: desktop_data, moved, portable: app_portable, root: root.clone(), ..desktop }));
    dressed(&mut app);
    // The settings the window opened with (nothing writes them until MailCraft runs).
    if let Some(v) = &saved_ui {
        app.restore_state(v);
    }
    if let Some(trouble) = settings_trouble {
        app.settings_trouble(trouble);
    }
    if theme.is_some() {
        app.ui.dark = theme;
    }
    // The organisation's profile over the settings, before any start-up command.
    app.set_organisation(organisation, org_logo);
    app.kept_elsewhere(kept_elsewhere.0, kept_elsewhere.1, kept_elsewhere.2);
    // What AI agents did the last times is given to the window, and what they do now kept (issue #553).
    let agents = desktop::agents::Channel::new(root).with_script_keys(script_keys).keeps_record(&mut app);
    Assembled {
        app,
        agents,
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        agent_events,
    }
}

/// MailCraft's Chrome extension finds it on the socket in data folder `data`, its host where
/// MailCraft's installers put it beside this executable. Without it, Chrome can't connect.
#[cfg(target_os = "macos")]
fn listen_for_chrome(pool: &mut Pool, data: &std::path::Path) {
    let hosts = std::env::current_exe().map(|exe| mailcraft_net::worker::chrome_host_paths(&exe)).unwrap_or_default();
    if let Err(e) = pool.listen_for_chrome(data, hosts) {
        log::warn!("Chrome can't connect to MailCraft: its socket couldn't be opened ({e})");
    }
}

/// The AI agents let go as MailCraft ends, first: its control channel's connection file and
/// token, and the agents' store's worker (its PostgreSQL child joined), waited for `within` at
/// most when given (work in the background, which the window waits for only so long).
pub(crate) fn let_agents_go(
    agents: &mut desktop::agents::Channel,
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))] agent_events: &mut Option<
        desktop::agents::store::Events,
    >,
    within: Option<std::time::Duration>,
) {
    // Agents' connection file and token go: nothing listens any more.
    agents.stop();
    // macOS exits before dropping App. Join the worker here so its PostgreSQL child
    // releases this profile before a replacement desktop tries to open it.
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    match (agent_events.take(), within) {
        (Some(events), Some(wait)) => {
            if !events.stop_within(wait) {
                log::warn!("closing: the agents' store didn't stop within {} s; left to end by itself", wait.as_secs());
            }
        }
        (events, _) => drop(events),
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64"))))]
    let _ = within;
}

/// How long MailCraft waits, as it ends, for messages being sent to be sent.
pub(crate) const SENDS_WAIT: std::time::Duration = std::time::Duration::from_secs(25);

/// How long to wait for messages being sent, at `now`: [`SENDS_WAIT`], but never past `by`
/// when MailCraft must let its data folder go by then (work in the background, which a window
/// starting waits for only so long: its stopping and pausing before this counts too).
pub(crate) fn sends_wait(by: Option<std::time::Instant>, now: std::time::Instant) -> std::time::Duration {
    by.map_or(SENDS_WAIT, |by| SENDS_WAIT.min(by.saturating_duration_since(now)))
}

/// MailCraft's data files sealed as it ends, once the agents are let go and the settings
/// written: an import paused, the messages being sent waited for (until `sends_by` at the
/// latest, when given: [`sends_wait`]), what other apps were handed cleared (`handed`: work in
/// the background hands them nothing, and leaves the window's alone), the log written.
pub(crate) fn seal(app: &mut MailApp, handed: bool, sends_by: Option<std::time::Instant>) {
    // An import running pauses: what it read is written before the data files are sealed
    // below (waited for 10 seconds at most; an import stuck longer is let go).
    app.backend.shutdown();
    let s = &app.session;
    // Ended mid-send, a message the server took would still be in the Outbox, and the next
    // MailCraft on this data folder (the window, or work in the background) would send it again.
    let wait = sends_wait(sends_by, std::time::Instant::now());
    if let Some(store) = &s.store
        && !mailcraft_net::worker::wait_for_sends(store, wait)
    {
        log::warn!("closing: a message was still being sent after {} s", wait.as_secs());
    }
    // Files handed to other apps (attachments opened, messages printed, pictures made of
    // them) go with MailCraft (issue #336); one an app still holds open stays, for later.
    if handed {
        mailcraft_engine::store::clear_scratch(handed_kept_on_close(s));
    }
    // The data files sealed, so quitting just after a write (a message marked read) or
    // during an import doesn't cost a full check of the file at the next start. Closing them
    // would, but the accounts' threads hold the store too and are let go, not waited for.
    if let Some(store) = &s.store
        && let Err(e) = store.seal_all()
    {
        log::warn!("closing: {e}");
    }
    // The lines logged are written on the log's thread: written before MailCraft ends.
    log::logger().flush();
}

/// How recently handed to another app a file is kept as MailCraft closes: one handed a moment ago
/// may not be open in its app yet ([`store::JUST_HANDED`](mailcraft_engine::store::JUST_HANDED)),
/// unless MailCraft is to leave nothing behind (issue #4: a portable copy, or an account kept
/// online only), when everything goes.
fn handed_kept_on_close(s: &mailcraft_engine::Session) -> std::time::Duration {
    if s.portable || s.accounts.iter().any(|a| a.config.keeps_online()) { std::time::Duration::ZERO } else { mailcraft_engine::store::JUST_HANDED }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailcraft_engine::Session;
    use mailcraft_engine::model::dates::Clock;

    /// Issue #336: closing clears what was handed to other apps for everyone, all but what was
    /// handed a moment ago; a portable copy leaves nothing (issue #4). Only a portable copy, or
    /// one keeping an account online only, cleared anything.
    #[test]
    fn closing_clears_what_other_apps_were_handed() {
        let mut s = Session::open(None, Clock::new(0, 0));
        assert_eq!(handed_kept_on_close(&s), mailcraft_engine::store::JUST_HANDED);
        s.portable = true;
        assert_eq!(handed_kept_on_close(&s), std::time::Duration::ZERO);
    }

    /// Put together with no window and no data files (a bare context, as a process that draws
    /// nothing has): the window's own steps run before the settings come back, `--light` or
    /// `--dark` wins over them, and with no data folder no agents' store starts.
    #[test]
    fn it_is_put_together_without_a_window() {
        let ctx = egui::Context::default();
        let opened = desktop::boot::Opened { store: None, session: None, moved: None };
        let parts = Parts {
            made: Made { clock: Clock::new(0, 0), portable: false, sample: false, build_sha: None },
            root: None,
            desktop: Desktop::default(),
            saved_ui: Some(serde_json::json!({ "dark": false, "language": "de" })),
            settings_trouble: None,
            theme: Some(true),
            organisation: (mailcraft_engine::policy::Organisation::default(), None),
            chrome: false,
        };
        let assembled = assemble(&ctx, opened, parts, |app| app.ui.language = "fr".into());
        assert_eq!(assembled.app.ui.language, "de", "the settings came back before the window's own steps");
        assert_eq!(assembled.app.ui.dark, Some(true), "--dark is over the settings");
        assert!(assembled.app.session.store.is_none());
        #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
        assert!(assembled.agent_events.is_none(), "no data folder, no agents' store");
    }
}
