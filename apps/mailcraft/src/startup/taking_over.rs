//! The window taking the data folder over from work in the background (design H,
//! `mailcraft_net::instance::presence`): before anything here opens the data folder (a restore,
//! a move, the settings, the data files), the window takes its lock; a process working in the
//! background is asked to let the data folder go and waited for. It then waits on standby, and
//! works again once the window has closed. Another window (or the CLI) holding the lock is left to
//! the single-instance hand-over, as before.

use std::path::Path;
use std::sync::mpsc;

use mailcraft_net::instance::presence::{self, Background, Lease, WindowStart};

use super::args::Handed;
use super::single_instance::{self, Claim};

/// The window's lock on a data folder, held for as long as this is: from the start (`_held`), or,
/// another having it as the window started, taken on a thread of its own once it's let go, which
/// lets it go as `_later` is dropped. Never read: only held.
pub(crate) struct WindowLock {
    _held: Option<Lease>,
    _later: Option<mpsc::Sender<()>>,
}

impl WindowLock {
    fn held(lease: Lease) -> WindowLock {
        WindowLock { _held: Some(lease), _later: None }
    }
}

/// The window's lock on `root`, held for as long as the window runs: none where locks can't be
/// had (MailCraft goes on as before). Held by another as it starts, it's taken once let go: by
/// another window, this launch hands over and ends; by the CLI (a command, an agent's read), this
/// window would otherwise run without it, and work in the background, finding it free once the
/// CLI ended, would start again and again while the window is open.
pub(crate) fn take(root: &Path) -> Option<WindowLock> {
    match presence::take_over(root) {
        Ok(WindowStart::Ours(lease, Background::StillThere)) => {
            crate::say("MailCraft working in the background didn't let the data folder go: its mail may be open there still");
            Some(WindowLock::held(lease))
        }
        Ok(WindowStart::Ours(lease, _)) => Some(WindowLock::held(lease)),
        Ok(WindowStart::Elsewhere) => later(root),
        Err(e) => {
            crate::say(&format!("the data folder's lock can't be had ({e})"));
            None
        }
    }
}

/// The window's lock on `root` taken once whoever has it lets it go, and held until the
/// [`WindowLock`] returned is dropped (or the process ends).
fn later(root: &Path) -> Option<WindowLock> {
    let (held, dropped) = mpsc::channel::<()>();
    let root = root.to_path_buf();
    let waiting = std::thread::Builder::new().name("window-lock".into()).spawn(move || match presence::take_foreground_waiting(&root) {
        Ok(lease) => {
            log::info!("the data folder's window lock, held elsewhere as the window started, is the window's now");
            // Nothing is sent: it ends as the window lets the lock go.
            let _ = dropped.recv();
            drop(lease);
        }
        Err(e) => log::warn!("the data folder's window lock can't be waited for ({e})"),
    });
    match waiting {
        Ok(_) => Some(WindowLock { _held: None, _later: Some(held) }),
        Err(e) => {
            crate::say(&format!("the data folder's lock can't be waited for ({e})"));
            None
        }
    }
}

/// The single-instance claim on `root` (`single_instance::claim`), made again once a process
/// working in the background, reached through the socket, has let the data folder go: this
/// launch's own window opens what it was started with.
pub(crate) fn claim(root: &Path, handed: &Handed, minimised: bool) -> Claim {
    match single_instance::claim(root, handed, minimised) {
        Claim::Yielded => {
            if !presence::wait_background_free(root, presence::YIELD_WAIT) {
                crate::say("MailCraft working in the background didn't let the data folder go in time");
            }
            match single_instance::claim(root, handed, minimised) {
                Claim::Yielded => Claim::Alone,
                claim => claim,
            }
        }
        claim => claim,
    }
}
