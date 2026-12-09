//! Whether the local browsers are ready, checked on a thread of its own: asking an endpoint can
//! wait up to its timeout, which the pool's thread mustn't.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use mailcraft_model::job::{BROWSER_CHECK_SECONDS, BrowserReadiness, BrowserTarget};

use super::*;
use crate::http::browser::readiness::{CHECKED_MOST, check_each};
use crate::stream::stop::Stop;

impl Pool {
    pub(super) fn check_browsers(&self, id: u64, targets: Vec<BrowserTarget>) {
        let sink = self.sink.clone();
        let spawned = spawn("browser-check", move || {
            let states = checked_within(&targets, Duration::from_secs(BROWSER_CHECK_SECONDS));
            sink.emit(Event::Ai { done: AiDone::BrowsersChecked { id, states } });
        });
        // Nothing found is still an answer, so the engine stops waiting for one.
        if spawned.is_err() {
            self.sink.emit(Event::Ai { done: AiDone::BrowsersChecked { id, states: Vec::new() } });
        }
    }
}

/// What a check of `targets` finds within `within`, in their order. The asking goes on a thread
/// of its own, let go once the time is up: a service at an endpoint answering a byte at a time
/// would keep it reading for hours, and the engine would wait as long. An endpoint not found
/// in time, or not reached at all (the asking couldn't start, or ended early), is said not to
/// answer.
pub(super) fn checked_within(targets: &[BrowserTarget], within: Duration) -> Vec<(BrowserTarget, BrowserReadiness)> {
    let (send, found) = mpsc::channel();
    let stop = Stop::default();
    let asking = stop.clone();
    let looked = targets.to_vec();
    let started = spawn("browser-check-asking", move || {
        check_each(&looked, &asking, |target, state| {
            // The wait may be over already; what came late is let go.
            let _ = send.send((target, state));
        });
    });
    let mut states: Vec<(BrowserTarget, BrowserReadiness)> = Vec::new();
    if started.is_ok() {
        let until = Instant::now().checked_add(within).unwrap_or_else(Instant::now);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            // Done (every target sent) or out of time, the wait ends.
            match found.recv_timeout(left) {
                Ok(state) => states.push(state),
                Err(_) => break,
            }
        }
    }
    stop.stop();
    targets
        .iter()
        .take(CHECKED_MOST)
        .filter_map(|target| match states.iter().find(|(t, _)| t == target) {
            Some((_, state)) => Some((target.clone(), *state)),
            None => matches!(target, BrowserTarget::Endpoint(_)).then(|| (target.clone(), BrowserReadiness::NotAnswering)),
        })
        .collect()
}
