//! Search by meaning's requests (`local.meaning…`), answered apart from the helper's others.
//!
//! An exact search reads every vector of an account, and a pass adds them by the batch: either
//! can take a while on a large mailbox. The helper answers its other requests one at a time, so
//! one of these among them would hold every agent, and the window's own storage page, as long.
//! They go to a thread of their own instead, in the order sent (a pass's additions before the
//! search after them), and their answers come back on the notice stream, as `reply <id> <answer>`
//! lines, while the helper goes on answering everything else.
use super::statements::{Output, publish};
use crate::PGlite;
use crate::desktop_queries::meanings::{self, Failure};
use serde_json::{Value, json};
use std::io;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};

/// How many requests may wait for the thread, beside the one it answers: a pass's and a few
/// searches'. More are told to ask again (the store is busy), never queued without end.
pub const WAITING: usize = 8;

struct Job {
    id: u64,
    method: String,
    args: Value,
}

pub struct Meanings {
    jobs: SyncSender<Job>,
}

/// An answer as the helper sends it: a refusal with its reason, a full store as the scratch
/// quota's (`quota`), one that can't answer now as `unavailable`, and a failure as any other.
pub fn reply(answer: Result<Value, Failure>) -> Value {
    match answer {
        Ok(value) => json!({"value":value}),
        Err(Failure::Refused(why)) => json!({"error":"refused","message":why}),
        Err(Failure::Full) => json!({"error":"quota"}),
        Err(Failure::Unavailable) => json!({"error":"unavailable"}),
        Err(Failure::Failed) => json!({"error":true}),
    }
}

/// An answer on one line, which the bounds of every request keep under the line limit: the
/// longest, a page of identities, is under half a megabyte.
fn reply_line(id: u64, reply: &Value) -> String {
    let line = format!("reply {id} {reply}");
    if line.len() < super::LIMIT {
        return line;
    }
    format!("reply {id} {}", json!({"error":true}))
}

impl Meanings {
    pub fn start(db: PGlite, output: Output) -> io::Result<Self> {
        let (jobs, waiting) = sync_channel::<Job>(WAITING);
        std::thread::Builder::new().name("agent-store-meanings".into()).spawn(move || {
            for job in waiting {
                let answer = pollster::block_on(meanings::call(&db, &job.method, &job.args));
                let answer = answer.unwrap_or(Err(Failure::Refused("Unknown search by meaning method")));
                if publish(&output, &reply_line(job.id, &reply(answer))).is_err() {
                    break;
                }
            }
        })?;
        Ok(Self { jobs })
    }

    /// Take a request to answer, answered later as `reply <id> …`: `{"value":{"queued":id}}` now,
    /// or `unavailable` at once when too many wait or the thread has stopped.
    pub fn offer(&self, id: u64, method: &str, args: Value) -> Value {
        match self.jobs.try_send(Job { id, method: method.to_owned(), args }) {
            Ok(()) => json!({"value":{"queued":id}}),
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => reply(Err(Failure::Unavailable)),
        }
    }
}

#[cfg(test)]
mod tests;
