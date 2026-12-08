//! Agents' statements on their scratch tables, run apart from the helper's other requests.
//!
//! A statement can hold its connection for its time limit and more (logging in, the grace
//! before it is ended, waiting for its server process to go): about 17 seconds at most. The
//! helper answers its other requests one at a time, so a statement run among them would hold
//! every other agent, and the window's own storage page, for that long. Statements go to a
//! thread of their own instead, and their answers come back on the notice stream, as
//! `reply <id> <answer>` lines, while the helper goes on answering everything else.
use crate::PGlite;
use crate::desktop_queries::tables;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};

/// How many statements may wait for the statement thread, beside the one it runs.
pub const WAITING: usize = 4;

/// The notice stream, shared by the helper's notices and the statements' answers, a line at a time.
pub type Output = Arc<Mutex<UnixStream>>;

struct Job {
    id: u64,
    session: i64,
    method: String,
    args: Value,
}

pub struct Statements {
    jobs: SyncSender<Job>,
    /// The sessions with a statement waiting or running: one each at a time.
    busy: Arc<Mutex<HashSet<i64>>>,
}

fn refused(message: impl Into<String>) -> Value {
    json!({"error":"refused","message":message.into()})
}

/// Write one line to the notice stream. It starts with a line break of its own, so nothing
/// another writer left half-written (a test harness's progress) runs into it.
pub fn publish(output: &Output, line: &str) -> io::Result<()> {
    let mut stream = output.lock().map_err(|_| io::Error::other("notice stream unavailable"))?;
    stream.write_all(format!("\n{line}\n").as_bytes())?;
    stream.flush()
}

/// What a statement's answer says, on one line: the answer, or a refusal if it is too long.
fn reply_line(id: u64, reply: &Value) -> String {
    let line = format!("reply {id} {reply}");
    if line.len() < super::LIMIT {
        return line;
    }
    format!("reply {id} {}", refused("The answer is too large to send: select fewer rows or smaller columns."))
}

impl Statements {
    pub fn start(db: PGlite, output: Output) -> io::Result<Self> {
        let (jobs, waiting) = sync_channel::<Job>(WAITING);
        let busy = Arc::new(Mutex::new(HashSet::new()));
        let done = busy.clone();
        std::thread::Builder::new().name("agent-store-statements".into()).spawn(move || {
            for job in waiting {
                let reply = match pollster::block_on(tables::call(&db, &job.method, &job.args)) {
                    Some(Ok(value)) => json!({"value":value}),
                    Some(Err(message)) => refused(message),
                    None => json!({"error":true}),
                };
                if let Ok(mut busy) = done.lock() {
                    busy.remove(&job.session);
                }
                if publish(&output, &reply_line(job.id, &reply)).is_err() {
                    break;
                }
            }
        })?;
        Ok(Self { jobs, busy })
    }

    /// Take a statement to run, answered later as `reply <id> …`: `{"value":{"queued":id}}` now,
    /// or a refusal at once, saying why (the session's credential, its statement still running,
    /// or too many waiting).
    pub async fn offer(&self, db: &PGlite, id: u64, method: &str, args: Value) -> Value {
        let session = match tables::admit(db, &args).await {
            Ok(session) => session,
            Err(message) => return refused(message),
        };
        let Ok(mut busy) = self.busy.lock() else { return refused("Agent storage is unavailable.") };
        if !busy.insert(session) {
            return refused("This session's previous statement hasn't been answered yet: wait for its answer, then send the next.");
        }
        match self.jobs.try_send(Job { id, session, method: method.to_owned(), args }) {
            Ok(()) => json!({"value":{"queued":id}}),
            Err(error) => {
                busy.remove(&session);
                match error {
                    TrySendError::Full(_) => refused(format!(
                        "Other agents' statements are running, with {WAITING} more waiting, the most that wait: try again in a few seconds."
                    )),
                    TrySendError::Disconnected(_) => refused("Agent storage is unavailable."),
                }
            }
        }
    }
}
