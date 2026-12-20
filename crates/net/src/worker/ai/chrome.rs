//! Chrome connections are held by the worker pool and never exposed to script arguments or
//! persisted: each is one Chrome profile's, paired with one chat.
use super::{AiDone, Arc, AtomicBool, Duration, Event, HashMap, Mutex, Ordering, Sink, lock, spawn};
use mailcraft_model::job::{BrowserNetworkPolicy, BrowserResult, ChromeOp, Secret};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

const CLOSED: &str = "Chrome is disconnected.";
const LIMIT: u64 = 256 * 1024;
struct Link {
    path: PathBuf,
    lease: Secret,
    watch: UnixStream,
    busy: AtomicBool,
}
#[derive(Default)]
pub(in crate::worker) struct ChromeTabs {
    links: Arc<Mutex<HashMap<u64, Option<Arc<Link>>>>>,
}

fn hex(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn socket(path: &std::path::Path, timeout: Duration) -> Result<UnixStream, String> {
    let uid = nix::unistd::geteuid();
    let directory = std::fs::symlink_metadata(path.parent().ok_or(CLOSED)?).map_err(|_| CLOSED)?;
    if !directory.is_dir() || directory.uid() != uid.as_raw() || directory.mode() & 0o077 != 0 {
        return Err(CLOSED.into());
    }
    let stream = UnixStream::connect(path).map_err(|_| CLOSED.to_owned())?;
    if nix::unistd::getpeereid(&stream).map_err(|_| CLOSED)?.0 != uid {
        return Err(CLOSED.into());
    }
    stream.set_read_timeout(Some(timeout)).and_then(|()| stream.set_write_timeout(Some(timeout))).map_err(|_| CLOSED.to_owned())?;
    Ok(stream)
}
fn exchange(stream: &mut UnixStream, value: Value) -> Result<Value, String> {
    serde_json::to_writer(&mut *stream, &value).map_err(|_| CLOSED.to_owned())?;
    stream.write_all(b"\n").map_err(|_| CLOSED.to_owned())?;
    let mut bytes = Vec::new();
    BufReader::new(stream).take(LIMIT + 1).read_until(b'\n', &mut bytes).map_err(|_| CLOSED.to_owned())?;
    if bytes.len() as u64 > LIMIT || bytes.last() != Some(&b'\n') {
        return Err(CLOSED.into());
    }
    let reply: Value = serde_json::from_slice(&bytes).map_err(|_| CLOSED.to_owned())?;
    if reply["ok"] != true {
        return Err(reply["error"].as_str().unwrap_or("Chrome refused the request.").chars().take(180).collect());
    }
    Ok(reply)
}

/// A public socket locator can outlive the original host. Require proof on this connection
/// before sending either the pairing secret or a job containing script data.
fn authenticate(stream: &mut UnixStream, secret: &str) -> Result<(), String> {
    let mut random = [0_u8; 16];
    SystemRandom::new().fill(&mut random).map_err(|_| CLOSED)?;
    let nonce: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let reply = exchange(stream, json!({"type":"challenge","nonce":nonce}))?;
    let proof = reply["proof"].as_str().filter(|p| p.len() == 64 && p.is_ascii()).ok_or(CLOSED)?;
    let mut bytes = [0_u8; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&proof[i * 2..i * 2 + 2], 16).map_err(|_| CLOSED)?;
    }
    hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()), nonce.as_bytes(), &bytes).map_err(|_| CLOSED.into())
}

impl ChromeTabs {
    pub(super) fn connect(&self, sink: &Sink, binding: u64, chat: String, code: Secret) {
        let mut links = lock(&self.links);
        if links.len() >= 8 || links.contains_key(&binding) {
            return sink.emit(Event::Ai { done: AiDone::ChromeConnection { binding, connected: false } });
        }
        links.insert(binding, None);
        drop(links);
        let registry = Arc::downgrade(&self.links);
        let events = sink.clone();
        let started = spawn("chrome-share", move || {
            let handshake = || -> Result<(UnixStream, Arc<Link>), String> {
                let (id, key) = code.0.split_once('.').filter(|(id, key)| hex(id) && hex(key)).ok_or(CLOSED)?;
                let path = PathBuf::from(format!("/tmp/mailcraft-chrome-{id}/tab.sock"));
                let mut stream = socket(&path, Duration::from_secs(5))?;
                authenticate(&mut stream, key)?;
                let reply = exchange(&mut stream, json!({"type":"claim","code":format!("{id}.{key}"),"chat":chat}))?;
                let lease = Secret(reply["lease"].as_str().filter(|v| hex(v)).ok_or(CLOSED)?.into());
                stream.set_read_timeout(None).map_err(|_| CLOSED)?;
                let watch = stream.try_clone().map_err(|_| CLOSED)?;
                Ok((stream, Arc::new(Link { path, lease, watch, busy: AtomicBool::new(false) })))
            };
            if let Ok((mut stream, link)) = handshake() {
                let Some(links) = registry.upgrade() else { return };
                let mut slots = lock(&links);
                let Some(slot) = slots.get_mut(&binding) else { return };
                *slot = Some(link);
                drop(slots);
                drop(links);
                events.emit(Event::Ai { done: AiDone::ChromeConnection { binding, connected: true } });
                let _ = stream.read(&mut [0_u8; 1]);
            }
            if let Some(links) = registry.upgrade() {
                lock(&links).remove(&binding);
            }
            events.emit(Event::Ai { done: AiDone::ChromeConnection { binding, connected: false } });
        });
        if started.is_err() {
            self.disconnect(binding);
            sink.emit(Event::Ai { done: AiDone::ChromeConnection { binding, connected: false } });
        }
    }

    pub(super) fn disconnect(&self, binding: u64) {
        if let Some(Some(link)) = lock(&self.links).remove(&binding) {
            let _ = link.watch.shutdown(std::net::Shutdown::Both);
        }
    }

    /// Connection `binding` moved to another chat: Chrome's extension names `chat` from now on.
    pub(super) fn label(&self, binding: u64, chat: String) {
        let Some(link) = lock(&self.links).get(&binding).cloned().flatten() else { return };
        let _ = spawn("chrome-label", move || {
            let _ = socket(&link.path, Duration::from_secs(5)).and_then(|mut stream| {
                authenticate(&mut stream, &link.lease.0)?;
                exchange(&mut stream, json!({"type":"label","lease":link.lease.0,"chat":chat}))
            });
        });
    }

    pub(super) fn action(&self, sink: &Sink, id: u64, binding: u64, op: ChromeOp, policy: BrowserNetworkPolicy, remaining_ms: u64) {
        let result = |value| Event::Ai { done: AiDone::Browser { id, result: BrowserResult(value) } };
        let Some(link) = lock(&self.links).get(&binding).cloned().flatten() else { return sink.emit(result(Err(CLOSED.into()))) };
        if op.sites().iter().any(|site| policy.denies(site)) {
            return sink.emit(result(Err("That site is blocked in AI settings.".into())));
        }
        if link.busy.swap(true, Ordering::AcqRel) {
            return sink.emit(result(Err("Chrome already has a pending action.".into())));
        }
        let events = sink.clone();
        let current = link.clone();
        let registry = Arc::downgrade(&self.links);
        let started = spawn("chrome-tab-action", move || {
            let active = || {
                registry.upgrade().is_some_and(|links| lock(&links).get(&binding).and_then(Option::as_ref).is_some_and(|l| Arc::ptr_eq(l, &current)))
            };
            let value = socket(&current.path, Duration::from_millis(remaining_ms.clamp(1, 15_000))).and_then(|mut stream| {
                authenticate(&mut stream, &current.lease.0)?;
                if !active() {
                    return Err(CLOSED.into());
                }
                let reply = exchange(
                    &mut stream,
                    json!({"type":"action","lease":current.lease.0,"op":op,"blocked":policy.blocked,"allowed":policy.allowed}),
                )?;
                reply.get("result").cloned().ok_or_else(|| CLOSED.into())
            });
            let value = if active() { value } else { Err(CLOSED.into()) };
            current.busy.store(false, Ordering::Release);
            events.emit(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(value) } });
        });
        if started.is_err() {
            link.busy.store(false, Ordering::Release);
            sink.emit(result(Err(CLOSED.into())));
        }
    }
}
impl Drop for ChromeTabs {
    fn drop(&mut self) {
        for link in lock(&self.links).values().flatten() {
            let _ = link.watch.shutdown(std::net::Shutdown::Both);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_socket_with_the_wrong_proof_never_receives_the_pairing_secret_or_action() {
        let (mut client, mut foreign) = UnixStream::pair().unwrap();
        let handle = std::thread::spawn(move || {
            let mut line = String::new();
            let mut reader = BufReader::new(foreign.try_clone().unwrap());
            reader.read_line(&mut line).unwrap();
            let first: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(first["type"], "challenge");
            assert_eq!(first.as_object().unwrap().len(), 2);
            assert!(hex(first["nonce"].as_str().unwrap()));
            foreign.write_all(b"{\"ok\":true,\"proof\":\"wrong\"}\n").unwrap();
            line.clear();
            assert_eq!(reader.read_line(&mut line).unwrap(), 0);
        });
        let operation = authenticate(&mut client, "private-key").and_then(|()| exchange(&mut client, json!({"secret":"test payload"})));
        assert!(operation.is_err());
        drop(client);
        handle.join().unwrap();
    }
}
