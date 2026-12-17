//! When the background process makes its next pass: as soon as something asks (mail came, the
//! socket was asked, a signal), but at most once every [`LEAST_GAP`]; when its work asks to be
//! looked at again later (a snooze, mail sent later), not sooner than [`DELAY_LEAST`]; and at the
//! latest after [`WAKE_EVERY`], as the window's own passes are. Between passes it sleeps: no
//! window, no drawing, nothing turning over.

use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The longest it sleeps: what comes due by the clock is looked at this often (the window's own
/// `WAKE_EVERY`).
pub(super) const WAKE_EVERY: Duration = Duration::from_secs(20);
/// The least time between two passes, however often something asks: a pass that asks for
/// another at once (as a drawn window may) doesn't keep the computer busy.
pub(super) const LEAST_GAP: Duration = Duration::from_secs(1);
/// The least wait for a pass asked for later: the system's timers for a process in the
/// background are coarse anyway.
pub(super) const DELAY_LEAST: Duration = Duration::from_secs(5);

/// What was asked since the last pass.
#[derive(Debug, Default)]
struct Asked {
    /// A pass as soon as may be.
    now: bool,
    /// A pass at this time.
    at: Option<Instant>,
}

/// Wakes the background process for its next pass.
#[derive(Debug, Default)]
pub(super) struct Waker {
    asked: Mutex<Asked>,
    moved: Condvar,
}

impl Waker {
    /// A pass asked for `after` this long (none: as soon as may be).
    pub(super) fn ask(&self, after: Duration) {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        if after.is_zero() {
            asked.now = true;
        } else if let Some(at) = Instant::now().checked_add(after) {
            asked.at = Some(asked.at.map_or(at, |was| was.min(at)));
        }
        self.moved.notify_all();
    }

    /// Sleep until the next pass is due, the last having begun at `last`; what was asked is
    /// then taken.
    pub(super) fn wait(&self, last: Instant) {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let now = Instant::now();
            let due = next(asked.now, asked.at, last);
            if now >= due {
                break;
            }
            asked = self.moved.wait_timeout(asked, due.saturating_duration_since(now)).unwrap_or_else(PoisonError::into_inner).0;
        }
        *asked = Asked::default();
    }
}

/// When the next pass is due, the last having begun at `last`: as soon as may be (`now`), at
/// `at`, or anyway after [`WAKE_EVERY`]; never within [`LEAST_GAP`] of the last.
pub(super) fn next(now: bool, at: Option<Instant>, last: Instant) -> Instant {
    let after = |d: Duration| last.checked_add(d).unwrap_or(last);
    let asked = if now { Some(after(LEAST_GAP)) } else { at.map(|at| at.max(after(DELAY_LEAST))) };
    asked.map_or(after(WAKE_EVERY), |a| a.min(after(WAKE_EVERY))).max(after(LEAST_GAP))
}
