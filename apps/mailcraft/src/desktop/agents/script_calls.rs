//! Kept scripts' calls to the agents' store (fork issue 136). The engine queues each
//! `agents(method, args)` a kept script makes; here each goes the way the same call from an MCP
//! client goes: a read straight to the store, a change asked about in the window first and sent
//! to the store once the person allows it ([`Channel::answer_decided`]). A script acts as a
//! session of its own, made on its first call (agent `script`, run the script's name) and asked
//! about first, as an MCP client's `agents.sessionCreate` is: it adds a session every agent sees,
//! so a script that only reads still doesn't make one unasked, nor while agents may not run
//! commands. Its credential is never given to the script or the model: it's held here, and kept
//! in the system keychain under the script's own id ([`keychain`]), so after a restart the script
//! is the same session, owning the channels it made and the tasks it offered. One read back is
//! checked with the store before it's used: one the store no longer takes (the person ended it,
//! or the store started again) is dropped, said once, and a new one made. Deleting the script, or
//! ending its session in File › Info, takes it out of the keychain. Each answer goes back to the
//! engine, and a call no script waits for any more is taken back.
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use craft_control::{ControlRequest, Ticket};
use mailcraft_engine::ScriptStoreCall;
use mailcraft_net::worker::Credentials;

use super::*;

pub(super) mod keychain;
use keychain::{Held, Keychain};

/// The agent name a kept script's session goes by; its run is the script's name.
const SCRIPT_AGENT: &str = "script";
/// What a call of a script deleted as it waited for its session is answered.
const SCRIPT_GONE: &str = "the script was deleted";
/// The most sessions ended waiting for the keychain to be read.
const ENDED_MOST: usize = 64;

/// A call sent on, and how its answer comes.
struct Sent {
    id: u64,
    ticket: Arc<Ticket>,
    answer: Receiver<Value>,
}

/// The sessions kept in the keychain, as far as they've been read.
#[derive(Default)]
enum Kept {
    /// Not read yet: they are when a script first calls, or the person first ends a session.
    #[default]
    Unread,
    /// Being read on the keychain's thread.
    Reading(Receiver<Vec<(String, Option<Held>)>>),
    /// Read, or there's no keychain to read.
    Read,
}

/// The kept scripts' sessions and their calls on their way.
#[derive(Default)]
pub(super) struct ScriptCalls {
    /// Each kept script's session, by the script's own id ([`ScriptStoreCall::key`]).
    sessions: HashMap<String, Held>,
    /// The sessions read from the keychain not used yet, by the script's own id: each is checked
    /// with the store first (`None`: the entry was damaged).
    restored: HashMap<String, Option<Held>>,
    /// Where the sessions are kept past a restart; none: they last while MailCraft is open.
    keychain: Option<Keychain>,
    kept: Kept,
    /// Sessions the person ended before the keychain was read.
    ended: Vec<i64>,
    /// Sessions being made (asked about, then sent to the store), by the script's own id.
    creating: Vec<Creating>,
    /// Sessions read from the keychain being checked with the store.
    checking: Vec<Checking>,
    /// Calls waiting for their script's session to be made.
    waiting: Vec<ScriptStoreCall>,
    /// Calls sent on, waiting for the store's answer or the person's.
    sent: Vec<Sent>,
}

/// A script's session being made: asked about in the window, then sent to the store.
struct Creating {
    key: String,
    ticket: Arc<Ticket>,
    answer: Receiver<Value>,
}

/// A script's session read from the keychain, asked of the store: does it still take it?
struct Checking {
    key: String,
    script: String,
    held: Held,
    ticket: Arc<Ticket>,
    answer: Receiver<Value>,
}

/// A reply as the control channel words it: its result, or its error.
fn answered(v: &Value) -> Result<Value, String> {
    if v["ok"] == true { Ok(v["result"].clone()) } else { Err(v["error"].as_str().unwrap_or("Agent storage unavailable").to_string()) }
}

impl ScriptCalls {
    /// Whether calls are on their way: the window keeps looking for their answers.
    pub(super) fn busy(&self) -> bool {
        !(self.creating.is_empty() && self.checking.is_empty() && self.waiting.is_empty() && self.sent.is_empty())
            || matches!(self.kept, Kept::Reading(_))
    }

    /// The session of the script whose own id is `key` let go, here and in the keychain.
    fn forget(&mut self, key: &str) {
        self.sessions.remove(key);
        self.restored.remove(key);
        if let Some(keychain) = &self.keychain {
            keychain.forget(key);
        }
    }

    /// The kept script's whose session is `session`, if one is: let go, here and in the keychain.
    pub(super) fn forget_session(&mut self, session: i64) {
        let held = self.sessions.iter().filter(|(_, h)| h.0 == session).map(|(k, _)| k.clone());
        let restored = self.restored.iter().filter(|(_, h)| h.as_ref().is_some_and(|h| h.0 == session)).map(|(k, _)| k.clone());
        let keys: Vec<String> = held.chain(restored).collect();
        for key in keys {
            self.forget(&key);
        }
    }
}

impl Channel {
    /// Keep the kept scripts' sessions in `keys` (the system keychain) past a restart.
    pub(crate) fn keep_script_sessions(&mut self, keys: Arc<dyn Credentials>) {
        self.scripts.keychain = Keychain::start(keys);
    }

    /// Each frame: the kept scripts' new calls taken from the engine and sent on, the sessions
    /// made, and the answers come given back to the engine.
    pub(super) fn follow_scripts(&mut self, app: &mut MailApp, store: Option<&store::Events>) {
        app.session.set_agent_store(store.is_some());
        let new = app.session.take_script_store_calls();
        self.scripts.waiting.extend(new);
        self.scripts.waiting.retain(|c| app.session.script_store_waits(c.id));
        self.scripts_gone(app);
        self.read_kept(app);
        self.sessions_checked(app);
        self.sessions_made(app);
        for call in std::mem::take(&mut self.scripts.waiting) {
            self.script_call(app, store, call);
        }
        let mut sent = Vec::with_capacity(self.scripts.sent.len());
        for s in std::mem::take(&mut self.scripts.sent) {
            match s.answer.try_recv() {
                Ok(v) => app.session.script_store_came(s.id, answered(&v)),
                Err(TryRecvError::Disconnected) => app.session.script_store_came(s.id, Err("Agent storage stopped".into())),
                // No script waits for it any more: taken back, from the window too.
                Err(TryRecvError::Empty) if !app.session.script_store_waits(s.id) => {
                    s.ticket.cancel();
                }
                Err(TryRecvError::Empty) => sent.push(s),
            }
        }
        self.scripts.sent = sent;
    }

    /// The sessions of the scripts deleted, and those the person ended in File › Info, forgotten.
    fn scripts_gone(&mut self, app: &mut MailApp) {
        for key in app.session.take_scripts_gone() {
            self.scripts.forget(&key);
            // One being made or checked for it is taken back: it would be kept for no script.
            let (theirs, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.scripts.creating).into_iter().partition(|c| c.key == key);
            self.scripts.creating = others;
            for c in theirs {
                c.ticket.cancel();
            }
            let (theirs, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.scripts.checking).into_iter().partition(|c| c.key == key);
            self.scripts.checking = others;
            for c in theirs {
                c.ticket.cancel();
            }
            // And the calls waiting for it end, or the next would make it again, for no script.
            self.fail_waiting(app, &key, SCRIPT_GONE);
        }
        let ended = app.take_ended_agent_sessions();
        let room = ENDED_MOST.saturating_sub(self.scripts.ended.len());
        self.scripts.ended.extend(ended.into_iter().take(room));
        if matches!(self.scripts.kept, Kept::Read) {
            for session in std::mem::take(&mut self.scripts.ended) {
                self.scripts.forget_session(session);
            }
        }
    }

    /// The sessions kept in the keychain read, once a script first calls or the person first
    /// ends a session; then those ended meanwhile forgotten.
    fn read_kept(&mut self, app: &mut MailApp) {
        let scripts = &mut self.scripts;
        match &scripts.kept {
            Kept::Unread if !scripts.waiting.is_empty() || !scripts.ended.is_empty() => {
                let keys = app.session.kept_script_keys().into_iter().map(|(_, key)| key).collect();
                scripts.kept = match scripts.keychain.as_ref().and_then(|k| k.load(keys)) {
                    Some(reading) => Kept::Reading(reading),
                    None => Kept::Read,
                };
            }
            Kept::Reading(reading) => match reading.try_recv() {
                Ok(found) => {
                    scripts.restored.extend(found);
                    scripts.kept = Kept::Read;
                }
                Err(TryRecvError::Disconnected) => scripts.kept = Kept::Read,
                Err(TryRecvError::Empty) => {}
            },
            _ => {}
        }
        if matches!(scripts.kept, Kept::Read) {
            for session in std::mem::take(&mut scripts.ended) {
                scripts.forget_session(session);
            }
        }
    }

    /// The sessions read from the keychain that the store answered for: used from now on, or,
    /// no longer taken, dropped and said once (the calls waiting on them then make a new one).
    /// One the store couldn't be asked about stays kept, the calls waiting on it told why.
    fn sessions_checked(&mut self, app: &mut MailApp) {
        for Checking { key, script, held, ticket, answer } in std::mem::take(&mut self.scripts.checking) {
            let came = match answer.try_recv() {
                Ok(v) => answered(&v),
                Err(TryRecvError::Disconnected) => Err("Agent storage stopped".into()),
                Err(TryRecvError::Empty) if !self.scripts.waiting.iter().any(|c| c.key == key) => {
                    ticket.cancel();
                    self.scripts.restored.insert(key, Some(held));
                    continue;
                }
                Err(TryRecvError::Empty) => {
                    self.scripts.checking.push(Checking { key, script, held, ticket, answer });
                    continue;
                }
            };
            match came {
                Ok(v) if v["sessions"].as_array().is_some_and(|rows| rows.iter().any(|r| r["session"].as_i64() == Some(held.0))) => {
                    self.scripts.sessions.insert(key, held);
                }
                Ok(_) => self.renewed(app, &key, &script),
                Err(why) => {
                    self.scripts.restored.insert(key.clone(), Some(held));
                    self.fail_waiting(app, &key, &why);
                }
            }
        }
    }

    /// The session kept for the script named `script` (own id `key`) no longer works: dropped,
    /// and said, once; its calls make a new one.
    fn renewed(&mut self, app: &mut MailApp, key: &str, script: &str) {
        self.scripts.forget(key);
        app.agent_script_session_renewed(script);
    }

    /// The calls waiting for the session of the script whose own id is `key` told `why` not.
    fn fail_waiting(&mut self, app: &mut MailApp, key: &str, why: &str) {
        let (theirs, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.scripts.waiting).into_iter().partition(|c| c.key == key);
        self.scripts.waiting = others;
        for call in theirs {
            app.session.script_store_came(call.id, Err(why.to_owned()));
        }
    }

    /// The sessions being made that the store answered for: kept, here and in the keychain, or
    /// the calls waiting on them told why not. One no call waits for any more (its chats
    /// stopped) is taken back, from the window too.
    fn sessions_made(&mut self, app: &mut MailApp) {
        for Creating { key, ticket, answer } in std::mem::take(&mut self.scripts.creating) {
            let made = match answer.try_recv() {
                Ok(v) => answered(&v).and_then(|v| match (v["session"].as_i64(), v["credential"].as_str()) {
                    (Some(session), Some(credential)) => Ok((session, credential.to_string())),
                    _ => Err("Agent storage unavailable".into()),
                }),
                Err(TryRecvError::Disconnected) => Err("Agent storage stopped".into()),
                Err(TryRecvError::Empty) if !self.scripts.waiting.iter().any(|c| c.key == key) => {
                    ticket.cancel();
                    continue;
                }
                Err(TryRecvError::Empty) => {
                    self.scripts.creating.push(Creating { key, ticket, answer });
                    continue;
                }
            };
            match made {
                Ok(held) => {
                    if let Some(keychain) = &self.scripts.keychain {
                        keychain.keep(&key, &held);
                    }
                    self.scripts.sessions.insert(key, held);
                }
                Err(why) => self.fail_waiting(app, &key, &why),
            }
        }
    }

    /// Send `call` on as its script's session: the one kept checked first, or one made when it
    /// has none; or say why not.
    fn script_call(&mut self, app: &mut MailApp, store: Option<&store::Events>, call: ScriptStoreCall) {
        let Some(store) = store else {
            app.session.script_store_came(call.id, Err(STORE_MISSING.into()));
            return;
        };
        if !app.session.prefs.agents {
            app.session.script_store_came(call.id, Err(mailcraft_ui_egui::AGENTS_OFF.into()));
            return;
        }
        // Its session may be in the keychain: none is made before that's read.
        if !matches!(self.scripts.kept, Kept::Read) {
            self.scripts.waiting.push(call);
            return;
        }
        let Some((session, credential)) = self.scripts.sessions.get(&call.key).cloned() else {
            let on_its_way = self.scripts.creating.iter().any(|c| c.key == call.key) || self.scripts.checking.iter().any(|c| c.key == call.key);
            if !on_its_way {
                match self.scripts.restored.remove(&call.key) {
                    Some(Some(held)) => self.check(app, store, &call, held),
                    // Damaged in the keychain: as one the store no longer takes.
                    Some(None) => {
                        self.renewed(app, &call.key, &call.script);
                        self.create(app, &call);
                    }
                    None => self.create(app, &call),
                }
            }
            self.scripts.waiting.push(call);
            return;
        };
        let mut params = call.args.clone();
        let Some(fields) = params.as_object_mut() else {
            app.session.script_store_came(call.id, Err("invalid agents' store arguments".into()));
            return;
        };
        fields.insert("session".into(), json!(session));
        fields.insert("credential".into(), json!(credential));
        let (req, answer) = ControlRequest::new(call.method.as_str(), params);
        self.scripts.sent.push(Sent { id: call.id, ticket: Arc::clone(&req.ticket), answer });
        // A read, or keeping or giving back a claim, goes to the store at once, as an MCP client's.
        let Some(req) = to_store(app, req, Some(store)) else { return };
        self.ask(app, req, &call.script);
    }

    /// Ask the store whether it still takes `held`, the session `call`'s script had before: a
    /// read of the sessions its credential owns, which an ended one's owns none of.
    fn check(&mut self, app: &mut MailApp, store: &store::Events, call: &ScriptStoreCall, held: Held) {
        let params = json!({"credentials": [held.1], "search": held.0.to_string(), "limit": 1});
        let (req, answer) = ControlRequest::new("agents.sessions", params);
        let ticket = Arc::clone(&req.ticket);
        self.scripts.checking.push(Checking { key: call.key.clone(), script: call.script.clone(), held, ticket, answer });
        // A read: it goes to the store at once.
        if let Some(req) = to_store(app, req, Some(store)) {
            reply(&req, Err(STORE_MISSING.into()));
        }
    }

    /// Make a session for `call`'s script, asked about first.
    fn create(&mut self, app: &mut MailApp, call: &ScriptStoreCall) {
        let (req, answer) = ControlRequest::new("agents.sessionCreate", json!({"agent": SCRIPT_AGENT, "run": call.script}));
        self.scripts.creating.push(Creating { key: call.key.clone(), ticket: Arc::clone(&req.ticket), answer });
        self.ask(app, req, &call.script);
    }

    /// Ask the person about `req`, a change the kept script named `script` wants, as an MCP
    /// client's is asked about: sent to the store once allowed ([`Channel::answer_decided`]),
    /// refused at once while agents may not ask to run commands.
    fn ask(&mut self, app: &mut MailApp, req: ControlRequest, script: &str) {
        let since = Instant::now();
        let owner = Arc::clone(&req.ticket);
        match app.agent_request_while(&req.method, &req.params, move || since.elapsed() < ASK_WAIT && owner.take()) {
            AgentAnswer::Now(r) => reply(&req, r),
            AgentAnswer::Asking(ticket) => {
                app.agent_ask_from_script(ticket, script);
                self.asking.push((ticket, req, since));
            }
        }
    }
}
