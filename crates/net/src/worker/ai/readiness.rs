//! Whether the local browsers are ready, checked on a thread of its own: asking an endpoint can
//! wait up to its timeout, which the pool's thread mustn't.

use super::*;

impl Pool {
    pub(super) fn check_browsers(&self, id: u64, targets: Vec<mailcraft_model::job::BrowserTarget>) {
        let sink = self.sink.clone();
        let spawned = spawn("browser-check", move || {
            let states = crate::http::browser::readiness::check(&targets);
            sink.emit(Event::Ai { done: AiDone::BrowsersChecked { id, states } });
        });
        // Nothing found is still an answer, so the engine stops waiting for one.
        if spawned.is_err() {
            self.sink.emit(Event::Ai { done: AiDone::BrowsersChecked { id, states: Vec::new() } });
        }
    }
}
