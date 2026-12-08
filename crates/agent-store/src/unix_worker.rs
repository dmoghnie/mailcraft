//! The helper owns the PostgreSQL process. Its private socket closes even if the desktop is killed.
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub const ARGUMENT: &str = "--serve-agent-store";
const LIMIT: usize = 4 * 1024 * 1024;

fn receive(stream: &mut BufReader<UnixStream>) -> io::Result<Option<Value>> {
    let mut line = Vec::new();
    let size = stream.take((LIMIT + 1) as u64).read_until(b'\n', &mut line)?;
    if size == 0 {
        return Ok(None);
    }
    if size > LIMIT || line.last() != Some(&b'\n') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    serde_json::from_slice(&line).map(Some).map_err(Into::into)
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

pub struct Client {
    child: Child,
    reader: BufReader<UnixStream>,
    notifications: UnixStream,
}

impl Client {
    pub fn open(exe: &Path, cluster: &Path, _: Option<&AtomicBool>) -> io::Result<Self> {
        let mut command = Command::new(exe);
        command.arg(ARGUMENT).arg(cluster);
        Self::spawn(command)
    }

    pub fn spawn(mut command: Command) -> io::Result<Self> {
        // An inherited socket pair grants exactly this app access to the helper. There is no listening port or pathname.
        let (parent, worker) = UnixStream::pair()?;
        parent.set_read_timeout(Some(Duration::from_secs(120)))?;
        parent.set_write_timeout(Some(Duration::from_secs(30)))?;
        let (notifications, publisher) = UnixStream::pair()?;
        let child = command.stdin(Stdio::from(OwnedFd::from(worker))).stdout(Stdio::from(OwnedFd::from(publisher))).spawn()?;
        Ok(Self { child, reader: BufReader::new(parent), notifications })
    }

    /// Committed notifications are pushed independently of requests, including when the app is idle.
    pub fn listen(&mut self, mut notify: impl FnMut(Notified) + Send + 'static) -> io::Result<()> {
        let pipe = self.notifications.try_clone()?;
        std::thread::Builder::new().name("agent-store-notices".into()).spawn(move || {
            let mut stream = BufReader::new(pipe);
            let mut record = Vec::with_capacity(32);
            loop {
                record.clear();
                match (&mut stream).take(256).read_until(b'\n', &mut record) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if record.last() != Some(&b'\n') => break,
                    _ => {}
                }
                let Ok(text) = std::str::from_utf8(&record) else { break };
                if let Some(notified) = Notified::parse(text.trim_end()) {
                    notify(notified);
                }
            }
        })?;
        Ok(())
    }

    pub fn shutdown_handle(&self) -> io::Result<UnixStream> {
        self.reader.get_ref().try_clone()
    }

    pub fn call(&mut self, method: &str, args: &Value) -> io::Result<Value> {
        send(self.reader.get_mut(), &json!({"method":method,"args":args}))?;
        let reply = receive(&mut self.reader)?.ok_or(io::ErrorKind::UnexpectedEof)?;
        if reply["error"] == "quota" {
            Err(io::ErrorKind::StorageFull.into())
        } else if let Some(refusal) = reply["error"].as_str().and_then(crate::Refusal::from_code) {
            Err(io::Error::other(refusal))
        } else if reply.get("error").is_some() {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            Ok(reply)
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
    if first["method"] != "local.ready" || !cluster.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    pollster::block_on(async {
        let mut lifetime = publisher.try_clone()?;
        let db = match crate::open_desktop(cluster, executable).await {
            Ok(db) => db,
            Err(error) => {
                // Say why, when it is a reason the window can explain; the store then stays off.
                if let Some(refusal) = crate::refusal(&error) {
                    let _ = send(reader.get_mut(), &json!({"error":refusal.code()}));
                }
                return Err(io::Error::other(error));
            }
        };
        // The notification socket is full duplex. Its unused read direction reports owner death
        // independently of requests, including a backup or query waiting for a database lock.
        let owned = db.clone();
        let closer = match std::thread::Builder::new().name("agent-store-owner".into()).spawn(move || {
            let _ = lifetime.read(&mut [0]);
            let _ = lifetime.shutdown(Shutdown::Both);
            pollster::block_on(owned.close()).map_err(io::Error::other)
        }) {
            Ok(closer) => closer,
            Err(error) => {
                let _ = db.close().await;
                return Err(error);
            }
        };
        let result = async {
            let notices = crate::desktop_queries::subscribe(&db).await.map_err(io::Error::other)?;
            let mut output = publisher.try_clone()?;
            std::thread::Builder::new().name("agent-store-publish".into()).spawn(move || {
                // Start a fresh record even if the test harness wrote a partial progress line.
                if writeln!(output).is_err() {
                    return;
                }
                for (kind, id, channel) in notices {
                    let written = match channel {
                        Some(channel) => writeln!(output, "{kind} {id} {channel}"),
                        None => writeln!(output, "{kind} {id}"),
                    };
                    if written.and_then(|()| output.flush()).is_err() {
                        break;
                    }
                }
            })?;
            send(reader.get_mut(), &json!({"value":null}))?;
            while let Some(request) = receive(&mut reader)? {
                let method = request["method"].as_str().ok_or(io::ErrorKind::InvalidData)?;
                let result = crate::desktop_queries::call(&db, method, &request["args"]).await;
                let reply = match result {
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
}
