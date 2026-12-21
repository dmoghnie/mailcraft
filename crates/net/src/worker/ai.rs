//! MailCraft's own AI in the pool: a model asked on a thread of its own, its key read from the
//! keychain there (the engine never holds it), and keys kept or forgotten.

use super::routing::spawn;
use super::*;
use mailcraft_model::{AiDone, AiEndpoint, AiWork};

mod browser;
#[cfg(target_os = "macos")]
mod chrome;
#[cfg(target_os = "macos")]
pub(super) use chrome::ChromeTabs;
#[cfg(target_os = "macos")]
pub use chrome::chrome_host_paths;

/// The socket MailCraft listens on for its Chrome extension's native host, in data folder
/// `data`: in a folder only this user may enter.
pub fn chrome_socket(data: &std::path::Path) -> std::path::PathBuf {
    data.join("chrome").join("chrome.sock")
}
mod meaning;
mod readiness;
pub use meaning::{FileMeanings, MeaningVectors, Nearby, NearestAsk, VectorsError, VectorsState};
pub(super) use meaning::{FilesTaken, Passes as MeaningPasses};
mod script_http;
mod script_secrets;
mod web;
pub(super) use browser::BrowserWorkers;
#[cfg(test)]
mod tests;

/// At most this many questions wait for a model at once: past that, one is answered at once
/// with why. Each waits on a thread of its own for up to [`crate::ai::THINKING`], so a command
/// run in a loop can't start threads without end.
pub(crate) const ASKING_MOST: usize = 4;
/// How often a streamed answer's growth is sent on: often enough to read as it's written, not
/// an event for every word.
const PART_EVERY: std::time::Duration = std::time::Duration::from_millis(80);

/// One of the [`ASKING_MOST`] places of the pool's `asking`; given back when dropped, whatever
/// ends the wait.
struct Asking(Arc<AtomicUsize>);

impl Asking {
    /// A place of `asking`'s, where fewer than `most` are taken.
    fn take(asking: &Arc<AtomicUsize>, most: usize) -> Option<Asking> {
        // A loop of its own: `fetch_update` is deprecated in newer Rust (as `try_update`, which the
        // version MailCraft builds with lacks).
        let mut n = asking.load(Ordering::Acquire);
        loop {
            if n >= most {
                return None;
            }
            match asking.compare_exchange_weak(n, n + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(Asking(asking.clone())),
                Err(now) => n = now,
            }
        }
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Pool {
    /// Listen for MailCraft's Chrome extension (its native host) on the socket in data folder
    /// `data`, taking only this user's process running one of `hosts` ([`chrome_host_paths`]).
    /// Never for the sample mailbox: its window mustn't take the person's real Chrome.
    #[cfg(target_os = "macos")]
    pub fn listen_for_chrome(&mut self, data: &std::path::Path, hosts: Vec<std::path::PathBuf>) -> std::io::Result<()> {
        self.chrome_tabs.listen(&self.sink, data, hosts)
    }

    pub(super) fn ai(&self, work: AiWork) {
        match work {
            AiWork::Ask { id, endpoint, key, chat, stream } => {
                let failed = |error: String| Event::Ai { done: AiDone::Answered { id, answer: None, error: Some(error) } };
                let Some(slot) = Asking::take(&self.asking, ASKING_MOST) else {
                    return self.sink.emit(failed(format!("MailCraft is already waiting for {ASKING_MOST} answers; ask again once one comes")));
                };
                let stop = crate::ai::Stop::default();
                lock(&self.stops).insert(id, stop.clone());
                let (sink, creds, stops) = (self.sink.clone(), self.creds.clone(), self.stops.clone());
                let spawned = spawn("mail-ai", move || {
                    let _slot = slot;
                    let began = std::time::Instant::now();
                    let kept = key.as_deref().map(|name| creds.get_key(name));
                    let done = match kept {
                        Some(None) => AiDone::Answered { id, answer: None, error: Some("no key is kept for this model".into()) },
                        Some(k) if stream => answered(id, streamed(&sink, id, &endpoint, k.as_deref(), &chat, &stop)),
                        Some(k) => answered(id, crate::ai::ask_stoppable(&endpoint, k.as_deref(), &chat, &stop)),
                        None if stream => answered(id, streamed(&sink, id, &endpoint, None, &chat, &stop)),
                        None => answered(id, crate::ai::ask_stoppable(&endpoint, None, &chat, &stop)),
                    };
                    lock(&stops).remove(&id);
                    let done = timed(done, began.elapsed());
                    sink.emit(Event::Ai { done });
                });
                if let Err(e) = spawned {
                    lock(&self.stops).remove(&id);
                    self.sink.emit(failed(e.to_string()));
                }
            }
            // Stopped: its connection shut, the wait ends and gives its place back.
            AiWork::Browser { id, run, endpoint, blocked, allowed, keep_open, action, remaining_ms } => self.browsers.submit(
                &self.sink,
                run,
                endpoint,
                mailcraft_model::job::BrowserNetworkPolicy { blocked, allowed },
                browser::Call::new(id, action, remaining_ms, keep_open),
            ),
            #[cfg(target_os = "macos")]
            AiWork::ChromeAccept { request, binding, chat } => self.chrome_tabs.accept(&self.sink, request, binding, chat),
            #[cfg(target_os = "macos")]
            AiWork::ChromeRefuse { request } => self.chrome_tabs.refuse(request),
            #[cfg(target_os = "macos")]
            AiWork::ChromeLabel { binding, chat } => self.chrome_tabs.label(binding, chat),
            #[cfg(target_os = "macos")]
            AiWork::ChromeDisconnect { binding } => self.chrome_tabs.disconnect(binding),
            #[cfg(target_os = "macos")]
            AiWork::ChromeAction { id, binding, op, blocked, allowed, forms, remaining_ms } => {
                let policy = mailcraft_model::job::BrowserNetworkPolicy { blocked, allowed };
                self.chrome_tabs.action(&self.sink, id, binding, op, policy, forms, remaining_ms)
            }
            #[cfg(not(target_os = "macos"))]
            AiWork::ChromeAccept { binding, .. } | AiWork::ChromeDisconnect { binding } => {
                self.sink.emit(Event::Ai { done: AiDone::ChromeConnection { binding, connected: false } })
            }
            #[cfg(not(target_os = "macos"))]
            AiWork::ChromeLabel { .. } | AiWork::ChromeRefuse { .. } => {}
            #[cfg(not(target_os = "macos"))]
            AiWork::ChromeAction { id, .. } => self.sink.emit(Event::Ai {
                done: AiDone::Browser { id, result: mailcraft_model::job::BrowserResult(Err("Chrome control is unavailable".into())) },
            }),
            AiWork::CloseBrowser { run } => self.browsers.close(run),
            AiWork::CheckBrowsers { id, targets } => self.check_browsers(id, targets),
            AiWork::ScriptHttp { id, request, hosts } => self.script_http(id, request, hosts),
            AiWork::WebSearch { id, search } => self.web_search(id, search),
            AiWork::WebFetch { id, fetch } => self.web_fetch(id, fetch),
            AiWork::Cancel { id } => {
                if let Some(stop) = lock(&self.stops).remove(&id) {
                    stop.stop();
                }
            }
            AiWork::Embed { id, endpoint, key, texts } => {
                let failed = |error: String| Event::Ai { done: AiDone::Embedded { id, vectors: Vec::new(), error: Some(error) } };
                let Some(slot) = Asking::take(&self.asking, ASKING_MOST) else {
                    return self.sink.emit(failed(format!("MailCraft is already waiting for {ASKING_MOST} answers; embed again once one comes")));
                };
                let stop = crate::ai::Stop::default();
                lock(&self.stops).insert(id, stop.clone());
                let (sink, creds, stops) = (self.sink.clone(), self.creds.clone(), self.stops.clone());
                let spawned = spawn("mail-ai", move || {
                    let _slot = slot;
                    let kept = key.as_deref().map(|name| creds.get_key(name));
                    let done = match kept {
                        Some(None) => AiDone::Embedded { id, vectors: Vec::new(), error: Some("no key is kept for this model".into()) },
                        k => match crate::ai::embed_stoppable(&endpoint, k.flatten().as_deref(), &texts, &stop) {
                            Ok(vectors) => AiDone::Embedded { id, vectors, error: None },
                            Err(e) => AiDone::Embedded { id, vectors: Vec::new(), error: Some(e.to_string()) },
                        },
                    };
                    lock(&stops).remove(&id);
                    sink.emit(Event::Ai { done });
                });
                if let Err(e) = spawned {
                    lock(&self.stops).remove(&id);
                    self.sink.emit(failed(e.to_string()));
                }
            }
            AiWork::Meaning { id, account, endpoint, key, model } => self.meaning(id, account, endpoint, key, model),
            AiWork::MeaningNearest { id, model, vector, most, least, accounts } => {
                self.meaning_nearest(meaning::Search { id, model, vector, most, least, accounts })
            }
            AiWork::Limits { profile, endpoint, key } => {
                let failed = |profile: String, endpoint: AiEndpoint, error: String| Event::Ai {
                    done: AiDone::Limits { profile, endpoint, limits: None, error: Some(error) },
                };
                let (sink, creds) = (self.sink.clone(), self.creds.clone());
                let (p, e) = (profile.clone(), endpoint.clone());
                let spawned = spawn("mail-ai", move || {
                    let kept = key.as_deref().map(|name| creds.get_key(name));
                    let done = match kept {
                        Some(None) => failed(profile, endpoint, "no key is kept for this model".into()),
                        k => match crate::ai::limits(&endpoint, k.flatten().as_deref()) {
                            Ok(limits) => Event::Ai { done: AiDone::Limits { profile, endpoint, limits: Some(limits), error: None } },
                            Err(error) => failed(profile, endpoint, error.to_string()),
                        },
                    };
                    sink.emit(done);
                });
                if let Err(error) = spawned {
                    self.sink.emit(failed(p, e, error.to_string()));
                }
            }
            AiWork::SaveKey { name, key } => {
                let error = match key {
                    Some(k) if !k.0.trim().is_empty() => self.creds.set_key(&name, k.0.trim()).err(),
                    _ => {
                        self.creds.delete_key(&name);
                        None
                    }
                };
                self.sink.emit(Event::Ai { done: AiDone::KeySaved { name, error } });
            }
        }
    }
}

/// Ask with the answer streamed: what more came of it sent on as [`AiDone::Part`]s, every
/// [`PART_EVERY`] at most, and what came last with the answer itself.
fn streamed(
    sink: &Sink,
    id: u64,
    endpoint: &mailcraft_model::AiEndpoint,
    key: Option<&str>,
    chat: &mailcraft_model::AiChat,
    stop: &crate::ai::Stop,
) -> Result<mailcraft_model::AiAnswer> {
    let (mut text, mut thinking) = (String::new(), String::new());
    let mut sent = std::time::Instant::now();
    let mut on = |said: &str, thought: &str| {
        text.push_str(said);
        thinking.push_str(thought);
        if sent.elapsed() >= PART_EVERY {
            let (text, thinking) = (std::mem::take(&mut text), std::mem::take(&mut thinking));
            sink.emit(Event::Ai { done: AiDone::Part { id, text, thinking } });
            sent = std::time::Instant::now();
        }
    };
    crate::ai::ask_streamed_stoppable(endpoint, key, chat, stop, &mut on)
}

/// An answer that came, said how long it took (the trace's steps, `assistant/trace.rs`).
fn timed(done: AiDone, took: std::time::Duration) -> AiDone {
    match done {
        AiDone::Answered { id, answer: Some(a), error } => {
            let millis = Some(u64::try_from(took.as_millis()).unwrap_or(u64::MAX));
            AiDone::Answered { id, answer: Some(mailcraft_model::AiAnswer { millis, ..a }), error }
        }
        other => other,
    }
}

fn answered(id: u64, r: Result<mailcraft_model::AiAnswer>) -> AiDone {
    match r {
        Err(crate::NetError::ModelContextFull) => AiDone::ContextRejected { id },
        Ok(a) => AiDone::Answered { id, answer: Some(a), error: None },
        Err(e) => AiDone::Answered { id, answer: None, error: Some(e.to_string()) },
    }
}
