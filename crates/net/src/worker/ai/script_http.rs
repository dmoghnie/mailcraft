//! A kept script's HTTPS call. Keep the worker slot until its socket (or DNS lookup)
//! returns. The caller's deadline still ends its wait if DNS stalls. The secrets it names are
//! put in here, and cleared from what comes back (`script_secrets.rs`).

use std::sync::mpsc;

use super::*;

impl Pool {
    pub(super) fn script_http(&self, id: u64, mut request: mailcraft_model::ScriptHttp, hosts: Vec<String>) {
        let failed = |reason: &str| Event::Ai { done: AiDone::ScriptHttp { id, result: Err(reason.into()) } };
        let creds = self.creds.clone();
        let Some(slot) = Asking::take(&self.asking, ASKING_MOST) else {
            self.sink.emit(failed("too many requests are already running"));
            return;
        };
        let stop = crate::ai::Stop::default();
        lock(&self.stops).insert(id, stop.clone());
        let (sink, stops) = (self.sink.clone(), self.stops.clone());
        let timeout = std::time::Duration::from_millis(request.timeout_ms.clamp(1, 120_000));
        let spawned = spawn("script-http", move || {
            let (send, recv) = mpsc::sync_channel(1);
            let running = stop.clone();
            let started = spawn("script-https", move || {
                let _slot = slot;
                // The keychain is read on this thread, as a model's key is.
                let result = super::script_secrets::put(&mut request, |key| creds.get_key(key)).and_then(|used| {
                    crate::http::script::perform(request, &hosts, &running)
                        .map_err(|e| used.clear_said(e.to_string()))
                        .and_then(|response| used.clear(response))
                });
                let _ = send.send(result);
            });
            let result = match started {
                Ok(()) => recv.recv_timeout(timeout).unwrap_or_else(|_| {
                    stop.stop();
                    Err("the script HTTP time limit was reached".into())
                }),
                Err(e) => Err(e.to_string()),
            };
            lock(&stops).remove(&id);
            sink.emit(Event::Ai { done: AiDone::ScriptHttp { id, result } });
        });
        if spawned.is_err() {
            lock(&self.stops).remove(&id);
            self.sink.emit(failed("could not start the script network worker"));
        }
    }
}
