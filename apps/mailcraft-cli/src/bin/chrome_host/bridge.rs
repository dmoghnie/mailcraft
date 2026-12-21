//! One Chrome profile's connection to MailCraft: Chrome's port on one side, MailCraft's socket on
//! the other. The host says hello, MailCraft asks the person, and once a chat is allowed the
//! actions MailCraft sends go to Chrome, one at a time, each checked against the policy sent
//! with it; Chrome's replies go back with only what MailCraft may be told.
use super::{files, frame, local};
use mailcraft_engine::model::job::{BrowserNetworkPolicy, CHROME_NO_ANSWER, ChromeFormPolicy, ChromeOp};
use serde_json::{Value, json};
use std::{
    io::{self, BufReader},
    os::unix::net::UnixStream,
    sync::mpsc::{self, Receiver, Sender, SyncSender},
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_millis(250);
/// How much longer than MailCraft the host waits for Chrome's answer, so MailCraft's own time
/// runs out first and says so.
const ACTION_MARGIN: Duration = Duration::from_secs(20);
/// Why the connection ended, as the extension says it: MailCraft's own words, or one of these.
const REASONS: [&str; 5] = ["denied", "expired", "replaced", "disconnected", "closed"];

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

/// The form policy `request` sends (`chrome/forms.rs`): off when it names none, nothing when it
/// isn't one. Chrome decides a form's submission by it in the page.
fn form_policy(request: &Value) -> Option<ChromeFormPolicy> {
    match request.get("forms") {
        None | Some(Value::Null) => Some(ChromeFormPolicy::default()),
        Some(value) => serde_json::from_value::<ChromeFormPolicy>(value.clone()).ok()?.checked().ok(),
    }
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

/// A chat's or profile's name as the extension shows it: one line, at most 160 bytes.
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
            "That element is one left to the person: a password or file field, a form that doesn't send over HTTPS, or a link to another site, a new window or a download (use chrome_download or chrome_upload for files)."
        }
        Some("forms_off") => {
            "Submitting forms in Chrome is off: in AI settings (Always allowed › Chrome), or for a kept script's browser(), which never submits one. The person submits it."
        }
        Some("absent") => "No element matched. Take a new page map with chrome_snapshot, or try other words.",
        Some("hidden") => {
            "The element isn't visible: it may be scrolled away in a closed menu, or the page is still loading. Use chrome_wait, or take a new page map."
        }
        Some("stale") => "That ref is from an older page map: the page changed or went to another page. Take a new snapshot with chrome_snapshot.",
        Some("covered") => "Something covers the element (an overlay or a dialog): wait for it to go with chrome_wait, or close it first.",
        // A read or a wait the page didn't answer, given up by the extension: MailCraft asks once more.
        Some("timeout") => CHROME_NO_ANSWER,
        Some("disabled") => "The element is disabled.",
        Some("not_field") => "That element isn't a text field or an editable area.",
        Some("not_select") => "That element isn't a select: click it to open its menu, then click the option.",
        Some("selector") => "That isn't a CSS selector Chrome takes.",
        Some("access") => "Chrome's access to HTTPS sites is off. The person chooses Connect in the MailCraft extension again.",
        Some("busy") => "Chrome is busy with another action. Try again.",
        Some("download") => "No download started from that link or address, or Chrome couldn't finish it.",
        Some("too_large") => "The file is over 25 MB, so MailCraft didn't take it; Chrome deleted it.",
        Some("file") => "No single file field or visible drop area matched, or the file couldn't be put there.",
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

/// What came in, from Chrome or from MailCraft; `None`: that side closed.
enum Came {
    Chrome(Option<Value>),
    MailCraft(Option<Value>),
}

/// The action Chrome works on: its number with Chrome, MailCraft's for it, until when, whether
/// it's a download, and, once read, the file Chrome downloaded (waiting for Chrome to delete it).
struct Pending {
    seq: u64,
    asked: Value,
    deadline: Instant,
    download: bool,
    collected: Option<Result<Value, &'static str>>,
}

struct Bridge {
    mailcraft: UnixStream,
    output: SyncSender<Output>,
    pending: Option<Pending>,
    seq: u64,
}

impl Bridge {
    fn reply(&self, id: &Value, reply: Value) -> io::Result<()> {
        let mut message = json!({"type":"reply","id":id});
        if let (Some(m), Some(r)) = (message.as_object_mut(), reply.as_object()) {
            m.extend(r.clone());
        }
        local::write_line(&self.mailcraft, &message)
    }

    /// A message from MailCraft: `Err` ends the connection, with why when MailCraft said.
    fn on_mailcraft(&mut self, message: Value) -> Result<(), &'static str> {
        match message["type"].as_str() {
            Some("asked") => send(&self.output, json!({"type":"asked"})).map_err(|_| "closed"),
            Some("attached") => {
                let chat = label(&message["chat"]).ok_or("closed")?;
                send(&self.output, json!({"type":"attached","chat":chat})).map_err(|_| "closed")
            }
            Some("ended") => Err(message["reason"].as_str().and_then(|r| REASONS.iter().find(|w| **w == r).copied()).unwrap_or("closed")),
            // MailCraft's own time for an action ran out (it said so itself): the action is let
            // go here too, so the next is taken, and Chrome's late answer to it is let go.
            Some("forget") => {
                self.pending.take_if(|p| p.asked == message["id"]);
                Ok(())
            }
            Some("action") if message["id"].as_u64().is_some() => {
                let id = message["id"].clone();
                let (Some(op), Some(forms)) = (permitted(&message), form_policy(&message)) else {
                    return self.reply(&id, json!({"ok":false,"error":"action unavailable in Chrome"})).map_err(|_| "closed");
                };
                if self.pending.is_some() {
                    return self.reply(&id, json!({"ok":false,"error":"a Chrome action is already in progress"})).map_err(|_| "closed");
                }
                self.seq = self.seq.checked_add(1).ok_or("closed")?;
                let (parts, sent_op) = match files::upload_parts(self.seq, &op) {
                    Some((parts, sent)) => (parts, sent),
                    None => (Vec::new(), serde_json::to_value(&op).map_err(|_| "closed")?),
                };
                for part in parts {
                    send(&self.output, part).map_err(|_| "closed")?;
                }
                let action =
                    json!({"type":"action","id":self.seq,"op":sent_op,"allowed":message["allowed"],"blocked":message["blocked"],"forms":forms});
                send(&self.output, action).map_err(|_| "closed")?;
                let wait = Duration::from_millis(op.answer_within_ms()) + ACTION_MARGIN;
                let download = matches!(op, ChromeOp::Download { .. });
                self.pending = Some(Pending { seq: self.seq, asked: id, deadline: Instant::now() + wait, download, collected: None });
                Ok(())
            }
            _ => Err("closed"),
        }
    }

    /// A message from Chrome: `Err` ends the connection.
    fn on_chrome(&mut self, message: Value) -> Result<(), &'static str> {
        match message["type"].as_str() {
            Some("disconnect") => Err("disconnected"),
            Some("removed") => {
                // Chrome deleted the file it downloaded (or couldn't): MailCraft gets it now.
                let id = message["id"].as_u64().ok_or("closed")?;
                match self.pending.take() {
                    Some(Pending { seq, asked, collected: Some(got), .. }) if seq == id => {
                        let reply = match got {
                            Ok(mut file) => {
                                file["left"] = json!(message["ok"] != true);
                                json!({"ok":true,"result":file})
                            }
                            Err(why) => json!({"ok":false,"error":why}),
                        };
                        self.reply(&asked, reply).map_err(|_| "closed")
                    }
                    // For a download that timed out: let go, as a late reply is.
                    other if id >= 1 && id <= self.seq => {
                        self.pending = other;
                        Ok(())
                    }
                    _ => Err("closed"),
                }
            }
            Some("reply") => {
                let id = message["id"].as_u64().ok_or("closed")?;
                match self.pending.take() {
                    // A download's form asked about, not submitted (`refused`), comes back as it is.
                    Some(mut call)
                        if call.seq == id
                            && call.download
                            && call.collected.is_none()
                            && message["ok"] == true
                            && message["result"].get("refused").is_none() =>
                    {
                        call.collected = Some(files::collect(&message["result"]));
                        send(&self.output, json!({"type":"collected","id":id})).map_err(|_| "closed")?;
                        self.pending = Some(call);
                        Ok(())
                    }
                    Some(call) if call.seq == id && call.collected.is_none() => {
                        let reply = match (message["ok"].as_bool(), message.get("result")) {
                            (Some(true), Some(result)) => json!({"ok":true,"result":result}),
                            (Some(false), _) => json!({"ok":false,"error":refusal(&message["reason"])}),
                            _ => return Err("closed"),
                        };
                        self.reply(&call.asked, reply).map_err(|_| "closed")
                    }
                    // An answer after its action timed out is let go; one never asked for isn't.
                    other if id >= 1 && id <= self.seq => {
                        self.pending = other;
                        Ok(())
                    }
                    _ => Err("closed"),
                }
            }
            _ => Err("closed"),
        }
    }

    /// The action Chrome hasn't answered in time is refused to MailCraft.
    fn timed_out(&mut self) -> Result<(), &'static str> {
        if let Some(call) = self.pending.take_if(|p| Instant::now() >= p.deadline) {
            return self.reply(&call.asked, json!({"ok":false,"error":CHROME_NO_ANSWER})).map_err(|_| "closed");
        }
        Ok(())
    }

    fn serve(&mut self, came: &Receiver<Came>) -> &'static str {
        loop {
            let done = match came.recv_timeout(TICK) {
                Ok(Came::MailCraft(Some(message))) => self.on_mailcraft(message),
                Ok(Came::Chrome(Some(message))) => self.on_chrome(message),
                Ok(Came::MailCraft(None)) => Err("closed"),
                Ok(Came::Chrome(None)) => Err("disconnected"),
                Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
                Err(mpsc::RecvTimeoutError::Disconnected) => Err("closed"),
            }
            .and_then(|()| self.timed_out());
            if let Err(why) = done {
                return why;
            }
        }
    }
}

fn reading(came: Sender<Came>, stream: UnixStream) -> io::Result<()> {
    std::thread::Builder::new().name("chrome-mailcraft".into()).spawn(move || {
        let mut reader = BufReader::new(stream);
        loop {
            let line = local::read_line(&mut reader).ok().flatten();
            let end = line.is_none();
            if came.send(Came::MailCraft(line)).is_err() || end {
                break;
            }
        }
    })?;
    Ok(())
}

pub(super) fn run() -> io::Result<()> {
    let (tx, came) = mpsc::channel();
    let chrome = tx.clone();
    std::thread::Builder::new().name("chrome-input".into()).spawn(move || {
        let mut stdin = io::stdin().lock();
        loop {
            let value = frame::read(&mut stdin).ok().flatten();
            let end = value.is_none();
            if chrome.send(Came::Chrome(value)).is_err() || end {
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
    let first = match came.recv_timeout(Duration::from_secs(30)) {
        Ok(Came::Chrome(Some(value))) if value["type"] == "connect" => value,
        _ => return Err(frame::invalid()),
    };
    let profile = label(&first["profile"]).unwrap_or("Chrome");
    let connected = local::socket_path().ok_or_else(frame::invalid).and_then(|path| local::connect(&path));
    let Ok(mailcraft) = connected else {
        // Nothing listens: MailCraft isn't running on this data folder.
        return send(&output, json!({"type":"disconnected","reason":"not-running"}));
    };
    local::write_line(&mailcraft, &json!({"type":"hello","profile":profile}))?;
    reading(tx, mailcraft.try_clone()?)?;
    let mut bridge = Bridge { mailcraft, output, pending: None, seq: 0 };
    let why = bridge.serve(&came);
    let _ = bridge.mailcraft.shutdown(std::net::Shutdown::Both);
    let _ = send(&bridge.output, json!({"type":"disconnected","reason":why}));
    Ok(())
}
