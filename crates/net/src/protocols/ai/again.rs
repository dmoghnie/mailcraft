//! A question asked again when its server was busy (429, Anthropic's 529), failed on its side
//! (5xx), or didn't answer in time or cut the connection: those often pass in a moment, and a
//! task of many steps shouldn't end on one. It waits as long as the server asked (`Retry-After`,
//! or when the limit it ran into fills again: [`wait`]), or else longer each time, a little more
//! or less so questions that failed together don't all come back at once; a few times at most,
//! and never more than [`WAITED_MOST`] in all, so a server that stays busy goes to the profile's
//! fallback, then the person, soon enough. Only before any of its answer came, and stopped at
//! once when the question is.

use std::cell::Cell;
use std::io;
use std::time::{Duration, Instant};

use super::{STOPPED, Stop};
use crate::{NetError, Result};

mod wait;

pub(super) use wait::{Asked, asked};

/// A second, as the waits count it, in milliseconds: the tests' is short, the waiting itself
/// the same.
#[cfg(not(test))]
const SECOND_MS: u64 = 1_000;
#[cfg(test)]
const SECOND_MS: u64 = 20;
#[cfg(test)]
const SECOND: Duration = Duration::from_millis(SECOND_MS);
/// The most times a question is asked.
const TRIES: u32 = 4;
/// The first wait when the server didn't say: then twice as long each time.
const FIRST_WAIT: Duration = Duration::from_millis(2 * SECOND_MS);
/// The most a question waits in all, the server's asked waits included: past it, it isn't asked
/// again, and the fallback is (one that waits longer is better asked of another model).
pub(super) const WAITED_MOST: Duration = Duration::from_millis(60 * SECOND_MS);
/// How often the wait looks whether the question was stopped.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// What `ask` came to, asked again as the module says when it failed in a way that may pass
/// ([`may_pass`]) and none of its answer came yet (`came`): an answer already shown in part isn't
/// begun again. `ask` is given where to say what the server asked of a failed question
/// ([`asked`]); `seed` (the question's own, a hash of what it sends) makes each wait a little
/// more or less, without a clock. Stopped while it waits, it's stopped.
pub(super) fn retried<T>(stop: &Stop, came: &dyn Fn() -> bool, seed: u64, mut ask: impl FnMut(&Cell<Asked>) -> Result<T>) -> Result<T> {
    let mut waited = Duration::ZERO;
    let mut tried = 1;
    loop {
        let said = Cell::new(Asked::default());
        let e = match ask(&said) {
            Err(e) if may_pass(&e) && !came() && !stop.stopped() && tried < TRIES => e,
            r => return r,
        };
        let said = said.get();
        let Some(d) = next_wait(said, tried, seed).filter(|d| waited.saturating_add(*d) <= WAITED_MOST) else { return Err(e) };
        log::info!("a model's server was busy, failed or timed out: asked again in {} ms", d.as_millis());
        wait(stop, d)?;
        waited = waited.saturating_add(d);
        tried += 1;
    }
}

/// How long to wait before asking the `tried`th time again, as the server `said`: as long as it
/// asked, or else the backoff with its jitter; none when it said not to ask again.
fn next_wait(said: Asked, tried: u32, seed: u64) -> Option<Duration> {
    if said.again == Some(false) {
        return None;
    }
    if let Some(d) = said.wait {
        return Some(d);
    }
    let base = FIRST_WAIT.saturating_mul(1 << tried.saturating_sub(1).min(8));
    Some(jittered(base, seed, tried))
}

/// `d` made between three quarters and five quarters of itself, by `seed` and `tried`: the
/// same question waits the same, questions that failed together don't come back together.
fn jittered(d: Duration, seed: u64, tried: u32) -> Duration {
    let mixed = mailcraft_model::hash::fnv1a(&[seed.to_le_bytes(), u64::from(tried).to_le_bytes()].concat());
    // Thousandths of half the wait, 0 to 1000, added to three quarters of it.
    let thousandths = u32::try_from(mixed % 1001).unwrap_or(0);
    let part = (d / 2).saturating_mul(thousandths) / 1000;
    d.saturating_sub(d / 4).saturating_add(part)
}

/// Whether `e` may pass by itself: the server busy or failing ([`NetError::Later`]), or the
/// connection timed out or was cut. Not a refusal (a key, a model, a question it won't take, an
/// account's credit used up), nor a server that isn't there.
pub(super) fn may_pass(e: &NetError) -> bool {
    match e {
        NetError::Later(_) => true,
        NetError::Io(e) => {
            matches!(
                e.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted
            )
        }
        _ => false,
    }
}

/// `d` waited, unless `stop` stops the question first.
fn wait(stop: &Stop, d: Duration) -> Result<()> {
    let start = Instant::now();
    loop {
        if stop.stopped() {
            return Err(NetError::Refused(STOPPED.into()));
        }
        let left = d.saturating_sub(start.elapsed());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(LOOK_EVERY));
    }
}

#[cfg(test)]
mod tests;
