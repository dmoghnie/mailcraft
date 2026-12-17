//! Work in the background (design H): `mailcraft --background`, which the system starts as the
//! person signs in once they've turned it on (`platform/background_agent.rs`), checks mail, runs
//! automations, wakes waiting work and keeps the agents' store, with no window. Nothing runs
//! anywhere but this computer, and it talks only to the person's own servers and models.
//!
//! One process writes to a data folder at a time (`mailcraft_net::instance::presence`): it works
//! only while no window (nor the CLI) has the data folder (`run.rs`), lets it go when one starts,
//! and waits, holding nothing, until it's gone (`standby.rs`); then it works again. A window
//! closed by mistake and opened again within the grace period isn't fought over.
//!
//! What it's doing is in `background.json` in the data folder (`background_agent/status.rs`),
//! for the window's Options; its log is `mailcraft-background.log` there, beside the window's.
//! What it can't do without the person (a password asked for, a change an automation proposes)
//! waits for the window.

use std::path::Path;

use mailcraft_net::instance::presence::{self, BackgroundStart};

use crate::desktop::launch::Launch;
use crate::platform::background_agent;

mod power;
mod run;
mod signals;
mod standby;
#[cfg(test)]
mod tests;
mod waking;

/// The option the waiting process is started with.
const STANDBY: &str = "--standby";
/// With [`STANDBY`]: its passes kept failing, so it waits a minute before it looks.
const BACKOFF: &str = "--backoff";
/// Its log's name in the data folder.
const LOG: &str = "mailcraft-background.log";

/// `mailcraft --background`, as the system starts it: works or waits for as long as it may, then
/// the exit code. On a Mac it returns only to end: working and waiting go on in this same
/// process, replaced each time.
pub(crate) fn main(launch: &Launch) -> i32 {
    let place = background_agent::Place {
        portable: launch.portable.dir.is_some(),
        sample: launch.sample,
        root: launch.root.as_deref(),
        chosen: launch.chosen,
    };
    let Some(root) = launch.root.as_deref() else {
        crate::say("background work: there's no data folder (the system names no place for it)");
        return 1;
    };
    // Ended without an error: the system doesn't start it again, round and round.
    if let Some(why) = place.not_offered() {
        crate::say(&format!("background work: not here: {why}"));
        return 0;
    }
    if launch.has(STANDBY) {
        return standby::wait_then_work(root, launch.has(BACKOFF));
    }
    let lease = match presence::background_start(root) {
        Ok(BackgroundStart::Active(lease)) => lease,
        // The window (or the CLI) has the data folder.
        Ok(BackgroundStart::Standby) => return standby::go_on_as(standby::Next::Standby { backoff: false }),
        Ok(BackgroundStart::Busy) => {
            crate::say("background work: it works on this data folder already");
            return 0;
        }
        Err(e) => {
            crate::say(&format!("background work: {e}"));
            return 1;
        }
    };
    start_logging(root, launch.has("--log"));
    #[cfg(target_os = "macos")]
    crate::platform::notifications::claim();
    // The system's signal to end is listened for before the data files open: heard meanwhile, it
    // ends the process once they have, sealed.
    let asking = run::Asking::default();
    asking.stop_on_signals();
    let mut working = match run::begin(launch, root, lease, asking.clone(), true) {
        Ok(run::Begun::Working(w)) => w,
        // Asked to end meanwhile: it ends, rather than waiting on.
        Ok(run::Begun::Window) if asking.stopped() => return 0,
        Ok(run::Begun::Window) => return standby::go_on_as(standby::Next::Standby { backoff: false }),
        Err(e) => {
            crate::say(&format!("background work: {e}"));
            return 1;
        }
    };
    working.follow_power();
    let ended = working.work();
    working.shut_down(ended);
    // `working` stays until the process ends or is replaced: its lock goes with it, last.
    match ended {
        run::Ended::Quit => 0,
        run::Ended::Yield => standby::go_on_as(standby::Next::Standby { backoff: false }),
        run::Ended::Restart => standby::go_on_as(standby::Next::Standby { backoff: true }),
    }
}

/// Its log (`mailcraft-background.log`), and every panic in it by where it happened.
fn start_logging(root: &Path, echo: bool) {
    if let Some(path) = mailcraft_net::logfile::start_as(Some(root), LOG, echo) {
        log::info!("{} working in the background; log at {}", crate::startup::args::version_line(), path.display());
    }
    mailcraft_net::logfile::log_panics();
}
