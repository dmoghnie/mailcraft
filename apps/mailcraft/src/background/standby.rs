//! Between working and waiting, the background process replaces itself with this same program
//! (`exec`, which keeps the process the system started): every file, lock and socket it had is
//! let go with what it was, its threads end, and nothing it opened can hold the data folder from
//! the window. Waiting (`--background --standby`), it holds nothing, and waits on the window's
//! lock; once that's free and stays so for a grace period (the window closed, the CLI done), it
//! becomes the working process again.
//!
//! Windows has no `exec`: the next one is started on its own, and this one ends.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use mailcraft_net::instance::presence;

use super::{BACKOFF, STANDBY};
use crate::platform::background_agent::status::{self, Mode};

/// How long it waits before looking again after its passes kept failing.
const BACKOFF_WAIT: Duration = Duration::from_secs(60);

/// What the process becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// The working process.
    Work,
    /// The waiting one; `backoff`: a minute before it looks.
    Standby { backoff: bool },
}

/// The program at `exe` started again, as it was started (`args`, without its own options
/// that said how), to become `next`.
pub(super) fn command(exe: &Path, args: &[OsString], next: Next) -> Command {
    let mut c = Command::new(exe);
    c.args(args.iter().filter(|a| a.as_os_str() != OsStr::new(STANDBY) && a.as_os_str() != OsStr::new(BACKOFF)));
    if let Next::Standby { backoff } = next {
        c.arg(STANDBY);
        if backoff {
            c.arg(BACKOFF);
        }
    }
    c
}

/// This process replaced by `next`: returns only when it couldn't be, with the exit code.
pub(super) fn go_on_as(next: Next) -> i32 {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            crate::say(&format!("background work: its own program can't be found ({e})"));
            return 1;
        }
    };
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    log::logger().flush();
    replace(command(&exe, &args, next))
}

/// `exec`: the process goes on as `c`, with nothing of this one's open.
#[cfg(unix)]
fn replace(mut c: Command) -> i32 {
    use std::os::unix::process::CommandExt;
    let e = c.exec();
    crate::say(&format!("background work: it couldn't go on ({e})"));
    1
}

/// Started on its own, then this one ends.
#[cfg(not(unix))]
fn replace(mut c: Command) -> i32 {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        c.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    match c.spawn() {
        Ok(_) => 0,
        Err(e) => {
            crate::say(&format!("background work: it couldn't go on ({e})"));
            1
        }
    }
}

/// Wait on `root`, holding nothing (`backoff`: a minute first), until the window's lock is free
/// and stays so; then work. Returns only when it can't, with the exit code.
pub(super) fn wait_then_work(root: &Path, backoff: bool) -> i32 {
    status::begin(root, Mode::Waiting);
    if backoff {
        std::thread::sleep(BACKOFF_WAIT);
    }
    match presence::standby_until_free(root, presence::GRACE, std::thread::sleep) {
        Ok(()) => go_on_as(Next::Work),
        Err(e) => {
            crate::say(&format!("background work: the data folder's lock can't be waited on ({e})"));
            1
        }
    }
}
