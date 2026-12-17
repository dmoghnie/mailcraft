//! The window taking the data folder over from work in the background (design H,
//! `mailcraft_net::instance::presence`): before anything here opens the data folder (a restore,
//! a move, the settings, the data files), the window takes its lock; a process working in the
//! background is asked to let the data folder go and waited for. It then waits on standby, and
//! works again once the window has closed. Another window (or the CLI) holding the lock is left to
//! the single-instance hand-over, as before.

use std::path::Path;

use mailcraft_net::instance::presence::{self, Background, Lease, WindowStart};

use super::args::Handed;
use super::single_instance::{self, Claim};

/// The window's lock on `root`, held for as long as the window runs: none when another window
/// or the CLI holds it, or locks can't be had (MailCraft goes on as before).
pub(crate) fn take(root: &Path) -> Option<Lease> {
    match presence::take_over(root) {
        Ok(WindowStart::Ours(lease, Background::StillThere)) => {
            crate::say("MailCraft working in the background didn't let the data folder go: its mail may be open there still");
            Some(lease)
        }
        Ok(WindowStart::Ours(lease, _)) => Some(lease),
        Ok(WindowStart::Elsewhere) => None,
        Err(e) => {
            crate::say(&format!("the data folder's lock can't be had ({e})"));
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
