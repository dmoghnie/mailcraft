//! A Chrome port and a retained MailCraft claim socket jointly own one Chrome profile's
//! connection: the chat that claimed it reads, clicks and navigates in its HTTPS tabs, each
//! operation naming the site MailCraft approved for it.
use super::{
    frame,
    local::{self, Endpoint, Peer, respond},
};
use mailcraft_engine::model::job::{BrowserNetworkPolicy, ChromeOp};
use serde_json::{Value, json};
use std::{
    io::{self, Read},
    os::unix::net::UnixStream,
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

const TICK: Duration = Duration::from_millis(5);
const ACTION_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_PEERS: usize = 8;

fn same_secret(given: &Value, expected: &str) -> bool {
    given.as_str().is_some_and(|s| bool::from(s.as_bytes().ct_eq(expected.as_bytes())))
}

fn policy_list(value: &Value) -> Option<Vec<String>> {
    let entries = value.as_array()?;
    if entries.len() > 256 {
        return None;
    }
    entries
        .iter()
        .map(|entry| {
            let s = entry.as_str()?;
            (!s.is_empty() && s.len() <= 253 && s.is_ascii() && !s.chars().any(char::is_whitespace)).then(|| s.to_ascii_lowercase())
        })
        .collect()
}

/// The operation `request` asks for, when it is one the extension takes and no site it reaches
/// is outside the policy sent with it. Chrome checks the sites again in the tab itself.
fn permitted(request: &Value) -> Option<ChromeOp> {
    let blocked = policy_list(&request["blocked"])?;
    let allowed = match request.get("allowed") {
        Some(Value::Null) => None,
        Some(value) => Some(policy_list(value)?),
        None => return None,
    };
    let op: ChromeOp = serde_json::from_value(request["op"].clone()).ok()?;
    let op = op.checked().ok()?;
    let policy = BrowserNetworkPolicy { allowed, blocked };
    (!op.sites().iter().any(|site| policy.denies(site))).then_some(op)
}

/// A chat's name as the extension shows it: one line, at most 160 bytes.
fn label(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.trim().is_empty() && s.len() <= 160 && !s.chars().any(char::is_control))
}

/// What MailCraft is told of an action Chrome refused, by the extension's reason alone: never
/// an exception's text, which may quote the page.
fn refusal(reason: &Value) -> &'static str {
    match reason.as_str() {
        Some("paused") => "The person controls Chrome now. They return control in the MailCraft extension before you try again.",
        Some("site") => "That tab is no longer on that site, or the site is blocked. List the tabs again.",
        Some("element") => {
            "No single visible element matched, or it is one left to the person: a form's submit, a password or file field, or a link to another site, a new window or a download."
        }
        Some("access") => "Chrome's access to HTTPS sites is off. The person chooses Connect in the MailCraft extension again.",
        Some("busy") => "Chrome is busy with another action. Try again.",
        _ => "Chrome could not complete the action.",
    }
}

type Output = (Value, SyncSender<bool>);

fn send(output: &SyncSender<Output>, message: Value) -> io::Result<()> {
    let (ack, rx) = mpsc::sync_channel(1);
    output.try_send((message, ack)).map_err(|_| frame::invalid())?;
    match rx.recv_timeout(Duration::from_secs(2)) {
        Ok(true) => Ok(()),
        _ => Err(frame::invalid()),
    }
}

struct Pending {
    stream: UnixStream,
    id: u64,
    deadline: Instant,
}

fn connection_ended(stream: &mut UnixStream) -> bool {
    // After its request a connection must remain idle until the host replies or ends the lease.
    !matches!(stream.read(&mut [0u8;1]), Err(e) if e.kind()==io::ErrorKind::WouldBlock)
}

struct Grant {
    code: Option<String>,
    lease: String,
    owner: Option<UnixStream>,
    pending: Option<Pending>,
    seq: u64,
    expires: Instant,
}

impl Grant {
    fn challenge(&self, peer: &mut Peer, request: &Value) -> io::Result<()> {
        let nonce = request["nonce"]
            .as_str()
            .filter(|s| s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
            .ok_or_else(frame::invalid)?;
        if request["type"] != "challenge" {
            return Err(frame::invalid());
        }
        // Prove we are the host the user paired with before receiving any bearer secret or page data.
        let secret = match self.code.as_deref() {
            Some(code) => code.split_once('.').map(|(_, secret)| secret).ok_or_else(frame::invalid)?,
            None => &self.lease,
        };
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes());
        let tag = ring::hmac::sign(&key, nonce.as_bytes());
        let proof: String = tag.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        respond(&mut peer.stream, &json!({"ok":true,"proof":proof}))?;
        peer.challenge_complete();
        Ok(())
    }

    fn owner_closed(&mut self) -> bool {
        let Some(stream) = self.owner.as_mut() else { return false };
        // The successful claim connection stays open and never carries another message.
        connection_ended(stream)
    }

    fn request(&mut self, mut stream: UnixStream, request: Value, output: &SyncSender<Output>) -> io::Result<bool> {
        let reject = |stream: &mut UnixStream, reason: &str| {
            let _ = respond(stream, &json!({"ok":false,"error":reason}));
            Ok(true)
        };
        if request["type"] == "claim" {
            let Some(label) = label(&request["chat"]) else {
                return reject(&mut stream, "invalid chat");
            };
            if !self.code.as_ref().is_some_and(|code| same_secret(&request["code"], code)) {
                return reject(&mut stream, "pairing unavailable");
            }
            // Consume before any writes: an interrupted claim can never be replayed.
            self.code = None;
            send(output, json!({"type":"attached","chat":label}))?;
            respond(&mut stream, &json!({"ok":true,"lease":self.lease}))?;
            self.owner = Some(stream);
            return Ok(true);
        }
        if self.owner_closed() {
            return Ok(false);
        }
        if self.owner.is_none() || !same_secret(&request["lease"], &self.lease) {
            return reject(&mut stream, "Chrome connection unavailable");
        }
        if request["type"] == "disconnect" {
            let _ = respond(&mut stream, &json!({"ok":true}));
            return Ok(false);
        }
        if request["type"] == "label" {
            // The connection moved to another chat in MailCraft: Chrome names that one now.
            let Some(label) = label(&request["chat"]) else {
                return reject(&mut stream, "invalid chat");
            };
            send(output, json!({"type":"attached","chat":label}))?;
            let _ = respond(&mut stream, &json!({"ok":true}));
            return Ok(true);
        }
        let Some(op) = (request["type"] == "action").then(|| permitted(&request)).flatten() else {
            return reject(&mut stream, "action unavailable in Chrome");
        };
        if self.pending.is_some() {
            return reject(&mut stream, "a Chrome action is already in progress");
        }
        self.seq = self.seq.checked_add(1).ok_or_else(frame::invalid)?;
        send(output, json!({"type":"action","id":self.seq,"op":op,"allowed":request["allowed"],"blocked":request["blocked"]}))?;
        self.pending = Some(Pending { stream, id: self.seq, deadline: Instant::now() + ACTION_TIMEOUT });
        Ok(true)
    }

    fn chrome(&mut self, value: Value) -> io::Result<bool> {
        if value["type"] == "disconnect" {
            return Ok(false);
        }
        if value["type"] != "reply" || self.pending.as_ref().is_none_or(|p| Some(p.id) != value["id"].as_u64()) {
            return Err(frame::invalid());
        }
        let mut call = self.pending.take().ok_or_else(frame::invalid)?;
        let reply = match (value["ok"].as_bool(), value.get("result")) {
            (Some(true), Some(result)) => json!({"ok":true,"result":result}),
            (Some(false), _) => json!({"ok":false,"error":refusal(&value["reason"])}),
            _ => return Err(frame::invalid()),
        };
        respond(&mut call.stream, &reply)?;
        Ok(true)
    }
}

fn service(endpoint: &Endpoint, grant: &mut Grant, input: &Receiver<Value>, output: &SyncSender<Output>) -> io::Result<()> {
    let mut peers: Vec<Peer> = Vec::new();
    loop {
        if grant.owner_closed()
            || grant.code.is_some() && Instant::now() >= grant.expires
            || grant.pending.as_mut().is_some_and(|p| Instant::now() >= p.deadline || connection_ended(&mut p.stream))
        {
            break;
        }
        match input.recv_timeout(TICK) {
            Ok(value) => {
                if grant.owner_closed() || !grant.chrome(value)? {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if peers.len() < MAX_PEERS {
            match endpoint.listener.accept() {
                Ok((stream, _)) => peers.push(Peer::new(stream)?),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
        }
        for i in (0..peers.len()).rev() {
            match peers[i].request() {
                Ok(Some(request)) if !peers[i].challenged => {
                    if grant.challenge(&mut peers[i], &request).is_err() {
                        peers.swap_remove(i);
                    }
                }
                Ok(Some(request)) => {
                    if !grant.request(peers.swap_remove(i).stream, request, output)? {
                        return Ok(());
                    }
                }
                Err(_) => {
                    peers.swap_remove(i);
                }
                Ok(None) => {}
            }
        }
    }
    Ok(())
}

pub(super) fn run() -> io::Result<()> {
    let (tx, input) = mpsc::sync_channel(4);
    std::thread::Builder::new().name("chrome-input".into()).spawn(move || {
        let mut stdin = io::stdin().lock();
        while let Ok(Some(value)) = frame::read(&mut stdin) {
            if tx.send(value).is_err() {
                break;
            }
        }
    })?;
    let (output, rx) = mpsc::sync_channel::<Output>(1);
    std::thread::Builder::new().name("chrome-output".into()).spawn(move || {
        let mut stdout = io::stdout().lock();
        while let Ok((value, ack)) = rx.recv() {
            let ok = frame::write(&mut stdout, &value).is_ok();
            let _ = ack.send(ok);
            if !ok {
                break;
            }
        }
    })?;
    let offer = input.recv_timeout(Duration::from_secs(30)).map_err(|_| frame::invalid())?;
    if offer != json!({"type":"offer"}) {
        return Err(frame::invalid());
    }
    let locator = local::secret()?;
    let endpoint = Endpoint::new(&locator)?;
    let code = format!("{locator}.{}", local::secret()?);
    let mut grant = Grant {
        code: Some(code.clone()),
        lease: local::secret()?,
        owner: None,
        pending: None,
        seq: 0,
        expires: Instant::now() + Duration::from_secs(120),
    };
    send(&output, json!({"type":"offered","code":code}))?;
    let result = service(&endpoint, &mut grant, &input, &output);
    if let Some(mut p) = grant.pending.take() {
        let _ = respond(&mut p.stream, &json!({"ok":false,"error":"Chrome disconnected"}));
    }
    let _ = send(&output, json!({"type":"disconnected"}));
    result
}
