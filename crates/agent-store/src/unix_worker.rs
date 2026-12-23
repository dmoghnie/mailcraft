//! The helper owns the PostgreSQL process. Its private socket closes even if the desktop is killed.
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::backup::current;

mod meanings;
mod statements;

pub const ARGUMENT: &str = "--serve-agent-store";
const LIMIT: usize = 4 * 1024 * 1024;
/// How long a request's answer is waited for.
const ANSWER_WAIT: Duration = Duration::from_secs(120);
/// The window showed where the folders `{"folders":[…]}`, set aside for a new store, are kept.
pub const SHOWN: &str = "local.afreshShown";
/// The most folders named in one [`SHOWN`].
const SHOWN_MOST: usize = 64;

/// The folders a [`SHOWN`] request names: only strings, and only so many.
fn shown(args: &Value) -> Vec<std::path::PathBuf> {
    let folders = args["folders"].as_array().map(Vec::as_slice).unwrap_or_default();
    folders.iter().filter_map(Value::as_str).take(SHOWN_MOST).map(std::path::PathBuf::from).collect()
}

fn receive(stream: &mut BufReader<UnixStream>) -> io::Result<Option<Value>> {
    receive_more(stream, &mut Vec::new())
}

/// [`receive`], into `line`: what was read of a message before a wait for the rest ran out
/// stays there, and the next call goes on from it.
fn receive_more(stream: &mut BufReader<UnixStream>, line: &mut Vec<u8>) -> io::Result<Option<Value>> {
    let room = (LIMIT + 1).saturating_sub(line.len());
    let size = stream.take(room as u64).read_until(b'\n', line)?;
    if size == 0 && line.is_empty() {
        return Ok(None);
    }
    if line.len() > LIMIT || line.last() != Some(&b'\n') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    serde_json::from_slice(line).map(Some).map_err(Into::into)
}

fn send(stream: &mut UnixStream, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() >= LIMIT {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    stream.write_all(&bytes)?;
    stream.write_all(b"\n")
}

/// A committed change the helper reports: its row ID, and a channel message's channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notified {
    Event(i64),
    Message(i64),
    Channel { channel: i64, message: i64 },
}

impl Notified {
    /// `event 5`, `message 7` or `channel 9 3` (the message, then its channel).
    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split(' ');
        let kind = words.next()?;
        let mut id = || words.next().and_then(|w| w.parse::<i64>().ok()).filter(|n| *n > 0);
        let notified = match kind {
            "event" => Self::Event(id()?),
            "message" => Self::Message(id()?),
            "channel" => {
                let message = id()?;
                Self::Channel { channel: id()?, message }
            }
            _ => return None,
        };
        words.next().is_none().then_some(notified)
    }
}

/// A request the store refused, with the reason it gives: for the scratch tables' statements,
/// which limit or rule, or PostgreSQL's own message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// What to do with a statement's answer, once it comes.
pub type Answer = Box<dyn FnOnce(io::Result<Value>) + Send>;

/// The statements sent and not answered yet, by ID. Closed once the notice stream ends: nothing
/// more can be answered then, and whatever waited is told so.
#[derive(Default)]
struct Waiting {
    answers: Mutex<std::collections::HashMap<u64, Answer>>,
    closed: AtomicBool,
}

impl Waiting {
    fn take(&self, id: u64) -> Option<Answer> {
        self.answers.lock().ok()?.remove(&id)
    }

    fn close(&self) {
        self.closed.store(true, Ordering::Release);
        let answers = self.answers.lock().map(|mut answers| std::mem::take(&mut *answers)).unwrap_or_default();
        for (_, answer) in answers {
            answer(Err(io::ErrorKind::UnexpectedEof.into()));
        }
    }
}

/// A reply as the caller takes it: its value, or the error it names.
fn outcome(reply: Value) -> io::Result<Value> {
    if reply["error"] == "refused" {
        Err(io::Error::other(Refused(reply["message"].as_str().unwrap_or("The request was refused.").chars().take(4096).collect())))
    } else if reply["error"] == "quota" {
        Err(io::ErrorKind::StorageFull.into())
    } else if reply["error"] == "unavailable" {
        Err(io::ErrorKind::ResourceBusy.into())
    } else if let Some(refusal) = reply["error"].as_str().and_then(crate::Refusal::from_code) {
        Err(io::Error::other(refusal))
    } else if reply["error"] == crate::Damaged::CODE {
        Err(io::Error::other(crate::Damaged))
    } else if reply.get("error").is_some() {
        Err(io::ErrorKind::PermissionDenied.into())
    } else {
        Ok(reply)
    }
}

/// `reply <id> <answer>`: a statement's answer on the notice stream.
fn answer_line(line: &str) -> Option<(u64, Value)> {
    let (id, reply) = line.strip_prefix("reply ")?.split_once(' ')?;
    Some((id.parse().ok()?, serde_json::from_str(reply).ok()?))
}

pub struct Client {
    child: Child,
    reader: BufReader<UnixStream>,
    notifications: UnixStream,
    waiting: Arc<Waiting>,
    next: u64,
}

impl Client {
    pub fn open(exe: &Path, cluster: &Path, _: Option<&AtomicBool>) -> io::Result<Self> {
        let mut command = Command::new(exe);
        command.arg(ARGUMENT).arg(cluster);
        // Its PostgreSQL runtime where the system doesn't clear it (fork issue 237).
        crate::runtime::keep(&mut command, exe);
        Self::spawn(command)
    }

    pub fn spawn(mut command: Command) -> io::Result<Self> {
        // An inherited socket pair grants exactly this app access to the helper. There is no listening port or pathname.
        let (parent, worker) = UnixStream::pair()?;
        parent.set_read_timeout(Some(ANSWER_WAIT))?;
        parent.set_write_timeout(Some(Duration::from_secs(30)))?;
        let (notifications, publisher) = UnixStream::pair()?;
        let child = command.stdin(Stdio::from(OwnedFd::from(worker))).stdout(Stdio::from(OwnedFd::from(publisher))).spawn()?;
        Ok(Self { child, reader: BufReader::new(parent), notifications, waiting: Arc::default(), next: 1 })
    }

    /// Committed notifications are pushed independently of requests, including when the app is
    /// idle; statements' answers ([`Client::call_later`]) come the same way.
    pub fn listen(&mut self, mut notify: impl FnMut(Notified) + Send + 'static) -> io::Result<()> {
        let pipe = self.notifications.try_clone()?;
        let waiting = self.waiting.clone();
        std::thread::Builder::new().name("agent-store-notices".into()).spawn(move || {
            let mut stream = BufReader::new(pipe);
            let mut record = Vec::with_capacity(32);
            loop {
                record.clear();
                match (&mut stream).take((LIMIT + 1) as u64).read_until(b'\n', &mut record) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if record.last() != Some(&b'\n') => break,
                    _ => {}
                }
                let Ok(text) = std::str::from_utf8(&record) else { break };
                let text = text.trim_end();
                if let Some((id, reply)) = answer_line(text) {
                    if let Some(answer) = waiting.take(id) {
                        answer(outcome(reply));
                    }
                } else if let Some(notified) = Notified::parse(text) {
                    notify(notified);
                }
            }
            waiting.close();
        })?;
        Ok(())
    }

    pub fn shutdown_handle(&self) -> io::Result<UnixStream> {
        self.reader.get_ref().try_clone()
    }

    pub fn call(&mut self, method: &str, args: &Value) -> io::Result<Value> {
        send(self.reader.get_mut(), &json!({"method":method,"args":args}))?;
        outcome(receive(&mut self.reader)?.ok_or(io::ErrorKind::UnexpectedEof)?)
    }

    /// Ask the helper to start the store (`local.ready`, `local.carryOn`) and wait for its
    /// answer however long that takes. Making a store, unpacking its database program again or
    /// carrying on from a backup takes minutes on a busy computer; a helper given up on at a
    /// fixed wait had only to be started over, and the wait was taken for a store that can't
    /// open (fork issue 237). Each `patience` without an answer, `still` is asked whether to go
    /// on waiting, and can say so to the person; a helper that ended is an error at once.
    pub fn start(&mut self, first: &str, patience: Duration, mut still: impl FnMut() -> bool) -> io::Result<Value> {
        self.reader.get_ref().set_read_timeout(Some(patience))?;
        let answer = self.first_answer(first, &mut still);
        // The requests after it wait as they did.
        self.reader.get_ref().set_read_timeout(Some(ANSWER_WAIT))?;
        answer
    }

    fn first_answer(&mut self, first: &str, still: &mut impl FnMut() -> bool) -> io::Result<Value> {
        send(self.reader.get_mut(), &json!({"method":first,"args":Value::Null}))?;
        let mut line = Vec::new();
        loop {
            match receive_more(&mut self.reader, &mut line) {
                Ok(reply) => return outcome(reply.ok_or(io::ErrorKind::UnexpectedEof)?),
                Err(waited) if matches!(waited.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    if !still() {
                        return Err(waited);
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Send a statement (`agents.sqlQuery`, `agents.sqlExecute`) without waiting for it: the
    /// helper runs it apart from its other requests, and `answer` is given its answer when it
    /// comes on the notice stream ([`Client::listen`] must be running), or the reason it was
    /// refused at once. Only the connection's failure is returned, `answer` told of it too.
    pub fn call_later(&mut self, method: &str, args: &Value, answer: Answer) -> io::Result<()> {
        let id = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        match self.waiting.answers.lock() {
            Ok(mut answers) => {
                answers.insert(id, answer);
            }
            Err(_) => {
                answer(Err(io::ErrorKind::BrokenPipe.into()));
                return Err(io::ErrorKind::BrokenPipe.into());
            }
        }
        // The notice stream ended before this answer was waited for: none will come.
        if self.waiting.closed.load(Ordering::Acquire) {
            if let Some(answer) = self.waiting.take(id) {
                answer(Err(io::ErrorKind::UnexpectedEof.into()));
            }
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let sent = send(self.reader.get_mut(), &json!({"method":method,"args":args,"id":id}))
            .and_then(|()| receive(&mut self.reader)?.ok_or_else(|| io::ErrorKind::UnexpectedEof.into()));
        match sent {
            Ok(reply) => {
                if let Err(refused) = outcome(reply)
                    && let Some(answer) = self.waiting.take(id)
                {
                    answer(Err(refused));
                }
                Ok(())
            }
            Err(error) => {
                if let Some(answer) = self.waiting.take(id) {
                    answer(Err(error.kind().into()));
                }
                Err(error)
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // Release a blocked publisher even if the UI has paused its notification consumer.
        let _ = self.notifications.shutdown(Shutdown::Both);
        let _ = self.reader.get_ref().shutdown(Shutdown::Both);
        // The owner closes PostgreSQL and waits for it. Killing the owner here could strand its child.
        let _ = self.child.wait();
    }
}

pub fn serve(cluster: &Path, executable: &Path) -> io::Result<()> {
    let channel = UnixStream::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    channel.peer_addr()?;
    let publisher = UnixStream::from(std::io::stdout().as_fd().try_clone_to_owned()?);
    publisher.peer_addr()?;
    let mut reader = BufReader::new(channel);
    // Require a request before creating anything on disk. Startup may be cancelled before the first call.
    let Some(first) = receive(&mut reader)? else { return Ok(()) };
    // `local.carryOn`: the person asked to carry on from the store's backup after it was refused.
    let carry_on = match first["method"].as_str() {
        Some("local.ready") => false,
        Some("local.carryOn") => true,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    if !cluster.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // Its runtime folder stays while this helper runs; those no helper uses go.
    let _runtime = crate::runtime::hold();
    pollster::block_on(async {
        let mut lifetime = publisher.try_clone()?;
        let opened = if carry_on {
            current::carry_on(cluster, executable).await.map_err(crate::Failed::own)
        } else {
            current::try_open(cluster, executable).await
        };
        let (db, opened) = match opened {
            Ok(opened) => opened,
            Err(failed) => {
                // Say why, when it is a reason the window can explain; the store then stays off.
                // Without a word (the computer's failures, the runtime's, a store still open
                // elsewhere) nothing says the store's files can't be used, and no backup is
                // offered for them.
                if let Some(refusal) = crate::refusal(&failed.error) {
                    let _ = send(reader.get_mut(), &json!({"error":refusal.code()}));
                } else if failed.damaged {
                    let _ = send(reader.get_mut(), &json!({"error":crate::Damaged::CODE}));
                }
                return Err(io::Error::other(failed.error));
            }
        };
        // A copy of the data folder taken from now on carries on from the backup, not from
        // these files.
        if current::mark_open(cluster).is_err() {
            eprintln!("agent store: its open marker couldn't be written");
        }
        let keeper = std::sync::Arc::new(current::Keeper::new(cluster));
        // The backup couldn't be brought up to date: each reply says so, for the window to tell.
        let behind = std::sync::Arc::new(AtomicBool::new(false));
        let (stop_keeping, stopped) = std::sync::mpsc::channel::<()>();
        let kept = (keeper.clone(), db.clone(), behind.clone());
        let keeping = match std::thread::Builder::new().name("agent-store-backup".into()).spawn(move || {
            let (keeper, db, behind) = kept;
            loop {
                // The store's maintenance pass, at start and before each backup.
                drop_expired_tables(&db);
                let result = pollster::block_on(keeper.keep(&db));
                behind.store(result.is_err(), Ordering::Release);
                if let Err(error) = result {
                    eprintln!("agent store: its backup couldn't be brought up to date ({})", kind(&error));
                }
                if !matches!(stopped.recv_timeout(current::EVERY), Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
                    break;
                }
            }
        }) {
            Ok(keeping) => keeping,
            Err(error) => {
                let _ = db.close().await;
                return Err(error);
            }
        };
        // The notification socket is full duplex. Its unused read direction reports owner death
        // independently of requests, including a backup or query waiting for a database lock.
        let owned = db.clone();
        let closed_at = cluster.to_path_buf();
        let closer = match std::thread::Builder::new().name("agent-store-owner".into()).spawn(move || {
            let _ = lifetime.read(&mut [0]);
            let _ = lifetime.shutdown(Shutdown::Both);
            drop(stop_keeping);
            let _ = keeping.join();
            // The last backup, as MailCraft quits, then the store closes properly.
            if let Err(error) = pollster::block_on(keeper.keep(&owned)) {
                eprintln!("agent store: its backup couldn't be taken at quit ({})", kind(&error));
            }
            pollster::block_on(owned.close()).map_err(io::Error::other)?;
            current::mark_closed(&closed_at);
            Ok(())
        }) {
            Ok(closer) => closer,
            Err(error) => {
                let _ = db.close().await;
                return Err(error);
            }
        };
        let result = async {
            let notices = crate::desktop_queries::subscribe(&db).await.map_err(io::Error::other)?;
            let output: statements::Output = Arc::new(Mutex::new(publisher.try_clone()?));
            let notified = output.clone();
            std::thread::Builder::new().name("agent-store-publish".into()).spawn(move || {
                for (kind, id, channel) in notices {
                    let line = match channel {
                        Some(channel) => format!("{kind} {id} {channel}"),
                        None => format!("{kind} {id}"),
                    };
                    if statements::publish(&notified, &line).is_err() {
                        break;
                    }
                }
            })?;
            let statements = statements::Statements::start(db.clone(), output.clone())?;
            let searches = meanings::Meanings::start(db.clone(), output)?;
            // When the backup it carried on from was made: read from the backup before the keeper
            // replaced it.
            let mut ready = match &opened {
                current::Opened::AsItWas | current::Opened::Afresh { .. } => json!({"fromBackup":false,"setAside":false}),
                current::Opened::FromBackup { aside, made } => json!({"fromBackup":true,"setAside":aside.is_some(),"made":made}),
            };
            // Where each folder set aside for a new store is kept, for the window to say, until
            // it says it did (`local.afreshShown`): again at every start till then.
            let owed = current::afresh::owed(cluster).iter().map(|aside| aside.to_string_lossy().into_owned()).collect::<Vec<_>>();
            if let Some(fields) = ready.as_object_mut()
                && !owed.is_empty()
            {
                fields.insert("afresh".into(), json!(owed));
            }
            send(reader.get_mut(), &json!({ "value": ready }))?;
            while let Some(request) = receive(&mut reader)? {
                let method = request["method"].as_str().ok_or(io::ErrorKind::InvalidData)?;
                if method == SHOWN {
                    let shown = shown(&request["args"]);
                    let reply = match current::afresh::acknowledge(cluster, &shown) {
                        Ok(()) => json!({"value":true}),
                        Err(_) => json!({"error":true}),
                    };
                    send(reader.get_mut(), &reply)?;
                    continue;
                }
                // A statement runs apart, answered on the notice stream; the requests after it
                // are answered meanwhile.
                if let Some(id) = request["id"].as_u64()
                    && crate::desktop_queries::tables::STATEMENTS.contains(&method)
                {
                    let reply = statements.offer(&db, id, method, request["args"].clone()).await;
                    send(reader.get_mut(), &reply)?;
                    continue;
                }
                // So does search by meaning's, sent with an ID: a search reads every vector of an
                // account. Sent without one, it is answered here, in turn.
                if let Some(id) = request["id"].as_u64()
                    && crate::desktop_queries::meanings::METHODS.contains(&method)
                {
                    send(reader.get_mut(), &searches.offer(id, method, request["args"].clone()))?;
                    continue;
                }
                if let Some(answer) = crate::desktop_queries::meanings::call(&db, method, &request["args"]).await {
                    send(reader.get_mut(), &meanings::reply(answer))?;
                    continue;
                }
                if let Some(answer) = crate::desktop_queries::tables::call(&db, method, &request["args"]).await {
                    let reply = match answer {
                        Ok(value) => json!({"value":value}),
                        Err(message) => json!({"error":"refused","message":message}),
                    };
                    send(reader.get_mut(), &reply)?;
                    continue;
                }
                let result = crate::desktop_queries::call(&db, method, &request["args"]).await;
                let reply = match result {
                    Ok(value) if behind.load(Ordering::Acquire) => json!({"value":value,"backupBehind":true}),
                    Ok(value) => json!({"value":value}),
                    Err(crate::scratch::QUOTA_EXCEEDED) => json!({"error":"quota"}),
                    Err(_) => json!({"error":true}),
                };
                send(reader.get_mut(), &reply)?;
            }
            Ok(())
        }
        .await;
        let _ = publisher.shutdown(Shutdown::Both);
        let closed = closer.join().map_err(|_| io::Error::other("database shutdown failed"))?;
        result.and(closed)
    })
}

/// Drop the scratch tables of the sessions that ended long enough ago and that the person doesn't
/// keep. Logged by how many, never by the tables' or sessions' names.
fn drop_expired_tables(db: &crate::PGlite) {
    match pollster::block_on(crate::scratch::tables::drop_expired(db, std::time::SystemTime::now())) {
        Ok(0) => {}
        Ok(count) => eprintln!("agent store: the scratch tables of {count} ended sessions were dropped"),
        Err(error) => eprintln!("agent store: ended sessions' scratch tables couldn't be dropped ({})", kind(&error)),
    }
}

/// What kind of failure it was, without its text (which may name a path or a value).
fn kind(error: &crate::StoreError) -> &'static str {
    match error {
        crate::StoreError::Io(_) => "a file couldn't be read or written",
        crate::StoreError::Protocol(_) => "it was refused",
        _ => "the database failed",
    }
}

#[cfg(test)]
mod tests {
    use super::Notified;

    #[test]
    fn notices_read_back_as_written() {
        assert_eq!(Notified::parse("event 5"), Some(Notified::Event(5)));
        assert_eq!(Notified::parse("message 7"), Some(Notified::Message(7)));
        assert_eq!(Notified::parse("channel 9 3"), Some(Notified::Channel { channel: 3, message: 9 }));
        for bad in ["", "event", "event 0", "message -1", "channel 9", "channel 9 3 1", "event 5 1", "other 5"] {
            assert_eq!(Notified::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_statements_answer_reads_back_apart_from_the_notices() {
        use super::answer_line;
        use serde_json::json;
        assert_eq!(answer_line(r#"reply 7 {"value":{"rows":[["a b"]]}}"#), Some((7, json!({"value":{"rows":[["a b"]]}}))));
        for bad in ["reply", "reply 7", "reply x {}", "reply -1 {}", "reply 7 {", "event 5"] {
            assert_eq!(answer_line(bad), None, "{bad}");
            assert_eq!(Notified::parse(bad).is_some(), bad == "event 5");
        }
    }
}
