//! The web for MailCraft's AI in the pool: a search, its key read from the keychain here under
//! the provider's own name (the engine never holds it), and a page fetched. Each takes one of
//! the [`ASKING_MOST`] places and ends by [`WEB_SECONDS`] at the latest, its connection shut
//! then, or once stopped ([`AiWork::Cancel`]).

use std::sync::mpsc;

use super::*;
use mailcraft_model::{WebFetch, WebSearch};

/// The longest a search or a page fetch takes, redirects and all.
const WEB_SECONDS: u64 = 60;

impl Pool {
    pub(super) fn web_search(&self, id: u64, search: WebSearch) {
        let creds = self.creds.clone();
        self.on_the_web(
            id,
            "web-search",
            |id, result| AiDone::WebSearched { id, result },
            move |stop| {
                let label = search.provider.label();
                let key = creds.get_key(search.provider.key_name()).ok_or_else(|| format!("no key is kept for {label}: add it in AI settings"))?;
                crate::http::web::search(&search, &key, stop)
            },
        );
    }

    pub(super) fn web_fetch(&self, id: u64, fetch: WebFetch) {
        self.on_the_web(id, "web-fetch", |id, result| AiDone::WebFetched { id, result }, move |stop| crate::http::web::fetch(&fetch, stop));
    }

    /// `work` on a thread of its own, answered by `done` once it ends, is stopped, or takes
    /// longer than [`WEB_SECONDS`]; at once, with why, when every place is taken.
    fn on_the_web<T: Send + 'static>(
        &self,
        id: u64,
        name: &'static str,
        done: fn(u64, std::result::Result<T, String>) -> AiDone,
        work: impl FnOnce(&crate::ai::Stop) -> std::result::Result<T, String> + Send + 'static,
    ) {
        let Some(slot) = Asking::take(&self.asking, ASKING_MOST) else {
            self.sink
                .emit(Event::Ai { done: done(id, Err(format!("MailCraft is already waiting for {ASKING_MOST} answers; try again once one comes"))) });
            return;
        };
        let stop = crate::ai::Stop::default();
        lock(&self.stops).insert(id, stop.clone());
        let (sink, stops) = (self.sink.clone(), self.stops.clone());
        let spawned = spawn(name, move || {
            let (send, recv) = mpsc::sync_channel(1);
            let running = stop.clone();
            let started = spawn(name, move || {
                let _slot = slot;
                let result = work(&running);
                let result = if running.stopped() { Err(crate::stream::stop::STOPPED.to_string()) } else { result };
                let _ = send.send(result);
            });
            let result = match started {
                Ok(()) => recv.recv_timeout(std::time::Duration::from_secs(WEB_SECONDS)).unwrap_or_else(|_| {
                    stop.stop();
                    Err(format!("no answer came in {WEB_SECONDS} seconds"))
                }),
                Err(e) => Err(e.to_string()),
            };
            lock(&stops).remove(&id);
            sink.emit(Event::Ai { done: done(id, result) });
        });
        if let Err(e) = spawned {
            lock(&self.stops).remove(&id);
            self.sink.emit(Event::Ai { done: done(id, Err(e.to_string())) });
        }
    }
}
