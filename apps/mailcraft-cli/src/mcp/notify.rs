//! Telling an agent of new mail (design G, section 1; owner's decision 12): by the message's key
//! alone, which the agent reads under the access agents have, and only of the accounts they
//! read, as the window's feed (`mail_arrivals`) decides when it's read. Three ways, from that one
//! feed: `wait_for_mail`, a tool that waits for some (every client has tools);
//! `notifications/resources/updated` for a client subscribed to `mailcraft://mail/arrivals`; and,
//! with `--channel`, Claude Code's channel (`notifications/claude/channel`), one push per key.
//!
//! The last two come from a notifier thread that looks every two seconds, only while one of them
//! is on, over a control connection of its own opened only while it is and a MailCraft lets
//! agents in. It never starts MailCraft, and nothing goes past this computer: the pushes are lines
//! on this process's own stdout.
//!
//! A client given a key by any of the three is woken by mail: from then on what it asks to run
//! says so (`fromMail`), and the window asks the person every time (owner's decision 2).

use std::io::Write as _;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::*;
use craft_mcp_server::notification;

/// The tool that waits for new mail.
pub(super) const WAIT: &str = "wait_for_mail";
/// The longest `wait_for_mail` waits, in milliseconds: under the clients' own time limits.
const WAIT_MOST: u64 = 50_000;
/// How often `wait_for_mail` asks again.
const WAIT_POLL: Duration = Duration::from_secs(1);
/// How often the notifier looks, while something is watched.
const NOTIFY_POLL: Duration = Duration::from_secs(2);
/// How often the notifier sees whether it should stop, between looks.
const STOP_POLL: Duration = Duration::from_millis(100);
/// Claude Code's channel: an experimental capability, and its notification.
const CHANNEL: &str = "claude/channel";
const CHANNEL_PUSH: &str = "notifications/claude/channel";
const UPDATED: &str = "notifications/resources/updated";

/// What this connection is told of, shared by the tool worker and the notifier.
#[derive(Debug, Default)]
pub(super) struct Watch {
    /// Pushes over Claude Code's channel (`--channel`).
    pub(super) channel: bool,
    /// Subscribed to `mailcraft://mail/arrivals`.
    pub(super) arrivals: bool,
    /// Where `mailcraft://mail/arrivals` was last read to: its cursor, and when (Unix seconds).
    pub(super) read_to: Option<(String, i64)>,
    /// The client was given the key of mail that arrived.
    pub(super) woken: bool,
}

pub(super) type Shared = Arc<Mutex<Watch>>;

pub(super) fn lock(watch: &Shared) -> MutexGuard<'_, Watch> {
    watch.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the client was given the key of mail that arrived.
pub(super) fn woken(watch: &Shared) -> bool {
    lock(watch).woken
}

/// Whether a `mail_arrivals` answer gives any key.
pub(super) fn gives_keys(v: &Value) -> bool {
    v["keys"].as_array().is_some_and(|k| !k.is_empty())
}

/// The capabilities of MailCraft's own told at `initialize`: Claude Code's channel, with
/// `--channel`.
pub(super) fn experimental(watch: &Shared) -> Value {
    if lock(watch).channel { json!({CHANNEL: {}}) } else { Value::Null }
}

/// Subscribe to `uri` (or, `on` false, stop): only new mail changes of what's served.
pub(super) fn subscribe(watch: &Shared, uri: &str, on: bool) -> Result<(), String> {
    if uri != resources::ARRIVALS {
        let uri: String = uri.chars().take(80).collect();
        return Err(format!("`{uri}` isn't told of: only {} is", resources::ARRIVALS));
    }
    lock(watch).arrivals = on;
    Ok(())
}

/// `wait_for_mail`'s definition, as MCP lists it.
pub(super) fn tool() -> Value {
    let output = json!({"type": "object", "properties": {
        "cursor": {"type": "string"}, "keys": {"type": "array", "items": {"type": "string"}},
        "reset": {"type": "boolean"}, "live": {"type": "boolean"}, "more": {"type": "boolean"}, "note": {"type": "string"},
    }, "required": ["keys", "reset", "live", "more"], "additionalProperties": false});
    json!({
        "name": WAIT,
        "title": "Wait for new mail",
        "description": "The keys of the messages that came into an Inbox after `cursor` (none: from now), oldest first, waiting up to waitMs (at most 50000) for some. Read each with read_message. Pass the answer's cursor back next time. `reset` says some may be missing (MailCraft started again): `since` (Unix seconds) then finds what the Inboxes hold that came after that time. Only while MailCraft or its background agent runs (`live`); with it closed, only `since` finds any, at once.",
        "inputSchema": {"type": "object", "properties": {
            "cursor": {"type": "string", "maxLength": 48, "description": "The cursor an answer gave."},
            "since": {"type": "integer", "description": "Unix seconds: what came after it, where the cursor can't be followed."},
            "limit": {"type": "integer", "minimum": 1, "maximum": 50, "description": "The most keys given (50)."},
            "waitMs": {"type": "integer", "minimum": 0, "maximum": WAIT_MOST, "description": "How long to wait for new mail, in milliseconds (none: answer at once)."}
        }, "additionalProperties": false},
        "outputSchema": output,
        "annotations": {"title": "Wait for new mail", "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
    })
}

impl MailTools {
    /// `wait_for_mail`: `mail_arrivals` asked again every second till it gives keys, `waitMs`
    /// passed, the client cancelled, or MailCraft isn't running to tell of any.
    pub(super) fn wait_for_mail(&mut self, args: &Value) -> Result<Value, String> {
        let wait = Duration::from_millis(args.get("waitMs").and_then(Value::as_u64).unwrap_or(0).min(WAIT_MOST));
        let mut ask = json!({});
        for name in ["cursor", "since", "limit"] {
            if let Some(v) = args.get(name).filter(|v| !v.is_null()) {
                ask[name] = v.clone();
            }
        }
        let start = std::time::Instant::now();
        loop {
            let v = self.run("mail_arrivals", &ask)?;
            if gives_keys(&v) {
                lock(&self.watch).woken = true;
                return Ok(v);
            }
            let waited = start.elapsed() + WAIT_POLL > wait;
            if v["live"] != true || waited || self.cancelled.load(Ordering::Acquire) {
                return Ok(v);
            }
            std::thread::sleep(WAIT_POLL);
            // On from where this answer stands.
            if let Some(cursor) = v.get("cursor").filter(|c| c.is_string()) {
                ask["cursor"] = cursor.clone();
            }
        }
    }
}

/// Where a notification line goes: this process's stdout, a line at a time.
pub(super) type Sink = Arc<dyn Fn(&str) + Send + Sync>;

/// What tells a subscribed client, or Claude Code's channel, of new mail.
pub(super) struct Notifier {
    root: PathBuf,
    watch: Shared,
    sink: Sink,
    link: Option<WindowLink>,
    /// Where the feed was last read to, and when (Unix seconds).
    seen: Option<(String, i64)>,
}

impl Notifier {
    pub(super) fn new(root: PathBuf, watch: Shared, sink: Sink) -> Notifier {
        Notifier { root, watch, sink, link: None, seen: None }
    }

    /// One look: nothing asked, and the connection let go of, while nothing is watched or no
    /// MailCraft lets agents in.
    pub(super) fn tick(&mut self) {
        let (subscribed, channel) = {
            let w = lock(&self.watch);
            (w.arrivals, w.channel)
        };
        if !subscribed && !channel {
            (self.link, self.seen) = (None, None);
            return;
        }
        let Ok(Some(c)) = linked(&self.root, &mut self.link) else {
            self.link = None;
            return;
        };
        let args = match &self.seen {
            Some((cursor, at)) => json!({"cursor": cursor, "since": at}),
            None => json!({}),
        };
        let now = crate::clock().now;
        let asked = MailTools::ask_window(c, &AtomicBool::new(false), "agents.read", json!({"tool": "mail_arrivals", "args": args}));
        let Ok(v) = asked else {
            self.link = None;
            return;
        };
        let before = std::mem::replace(&mut self.seen, v["cursor"].as_str().map(|c| (c.to_string(), now)));
        // The first look finds where the feed stands: what comes after it is new.
        if before.is_none() || !gives_keys(&v) {
            return;
        }
        let keys: Vec<&str> = v["keys"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        {
            let mut w = lock(&self.watch);
            // A client that subscribed before reading reads these.
            if w.arrivals && w.read_to.is_none() {
                w.read_to = before;
            }
            w.woken |= w.channel;
        }
        if subscribed {
            (self.sink)(&notification(UPDATED, json!({"uri": resources::ARRIVALS})));
        }
        if channel {
            for key in keys {
                (self.sink)(&notification(CHANNEL_PUSH, json!({"content": format!("New mail: {key}"), "meta": {"key": key}})));
            }
        }
    }
}

/// Start the notifier of the connection `watch` is of, for MailCraft on `root`, until `stop`.
pub(super) fn start(root: PathBuf, watch: Shared, sink: Sink, stop: Arc<AtomicBool>) {
    let started = std::thread::Builder::new().name("mcp-notify".into()).spawn(move || {
        let mut notifier = Notifier::new(root, watch, sink);
        while !stop.load(Ordering::Acquire) {
            notifier.tick();
            let mut slept = Duration::ZERO;
            while slept < NOTIFY_POLL && !stop.load(Ordering::Acquire) {
                std::thread::sleep(STOP_POLL);
                slept += STOP_POLL;
            }
        }
    });
    if let Err(e) = started {
        errln!("mailcraft-cli mcp: new mail can't be told of as it comes ({e}); wait_for_mail still waits for it");
    }
}
