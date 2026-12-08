//! Kept scripts' calls to the agents' store (fork issue 136). The engine queues each
//! `agents(method, args)` a kept script makes; here each goes the way the same call from an MCP
//! client goes: a read straight to the store, a change asked about in the window first and sent
//! to the store once the person allows it ([`Channel::answer_decided`]). A script acts as a
//! session of its own, made on its first call (agent `script`, run the script's name) and asked
//! about first, as an MCP client's `agents.sessionCreate` is: it adds a session every agent sees,
//! so a script that only reads still doesn't make one unasked, nor while agents may not run
//! commands. Its credential is kept here, in memory, and never given to the script or the model.
//! Each answer goes back to the engine, and a call no script waits for any more is taken back.
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use craft_control::{ControlRequest, Ticket};
use mailcraft_engine::ScriptStoreCall;

use super::*;

/// The agent name a kept script's session goes by; its run is the script's name.
const SCRIPT_AGENT: &str = "script";

/// A store session's ID and its credential.
type Held = (i64, String);

/// A call sent on, and how its answer comes.
struct Sent {
    id: u64,
    ticket: Arc<Ticket>,
    answer: Receiver<Value>,
}

/// The kept scripts' sessions and their calls on their way.
#[derive(Default)]
pub(super) struct ScriptCalls {
    /// Each kept script's session, by the script's name.
    sessions: HashMap<String, Held>,
    /// Sessions being made (asked about, then sent to the store), by the script's name.
    creating: Vec<Creating>,
    /// Calls waiting for their script's session to be made.
    waiting: Vec<ScriptStoreCall>,
    /// Calls sent on, waiting for the store's answer or the person's.
    sent: Vec<Sent>,
}

/// A script's session being made: asked about in the window, then sent to the store.
struct Creating {
    script: String,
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
        !(self.creating.is_empty() && self.waiting.is_empty() && self.sent.is_empty())
    }
}

impl Channel {
    /// Each frame: the kept scripts' new calls taken from the engine and sent on, the sessions
    /// made, and the answers come given back to the engine.
    pub(super) fn follow_scripts(&mut self, app: &mut MailApp, store: Option<&store::Events>) {
        app.session.set_agent_store(store.is_some());
        let new = app.session.take_script_store_calls();
        self.scripts.waiting.extend(new);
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

    /// The sessions being made that the store answered for: kept, or the calls waiting on them
    /// told why not. One no call waits for any more (its chats stopped) is taken back, from the
    /// window too.
    fn sessions_made(&mut self, app: &mut MailApp) {
        self.scripts.waiting.retain(|c| app.session.script_store_waits(c.id));
        for Creating { script: name, ticket, answer } in std::mem::take(&mut self.scripts.creating) {
            let made = match answer.try_recv() {
                Ok(v) => answered(&v).and_then(|v| match (v["session"].as_i64(), v["credential"].as_str()) {
                    (Some(session), Some(credential)) => Ok((session, credential.to_string())),
                    _ => Err("Agent storage unavailable".into()),
                }),
                Err(TryRecvError::Disconnected) => Err("Agent storage stopped".into()),
                Err(TryRecvError::Empty) if !self.scripts.waiting.iter().any(|c| c.script == name) => {
                    ticket.cancel();
                    continue;
                }
                Err(TryRecvError::Empty) => {
                    self.scripts.creating.push(Creating { script: name, ticket, answer });
                    continue;
                }
            };
            match made {
                Ok(held) => {
                    self.scripts.sessions.insert(name, held);
                }
                Err(why) => {
                    let (theirs, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.scripts.waiting).into_iter().partition(|c| c.script == name);
                    self.scripts.waiting = others;
                    for call in theirs {
                        app.session.script_store_came(call.id, Err(why.clone()));
                    }
                }
            }
        }
    }

    /// Send `call` on as its script's session, made first when it has none; or say why not.
    fn script_call(&mut self, app: &mut MailApp, store: Option<&store::Events>, call: ScriptStoreCall) {
        let Some(store) = store else {
            app.session.script_store_came(call.id, Err(STORE_MISSING.into()));
            return;
        };
        if !app.session.prefs.agents {
            app.session.script_store_came(call.id, Err(mailcraft_ui_egui::AGENTS_OFF.into()));
            return;
        }
        let Some((session, credential)) = self.scripts.sessions.get(&call.script).cloned() else {
            if !self.scripts.creating.iter().any(|c| c.script == call.script) {
                let (req, answer) = ControlRequest::new("agents.sessionCreate", json!({"agent": SCRIPT_AGENT, "run": call.script}));
                self.scripts.creating.push(Creating { script: call.script.clone(), ticket: Arc::clone(&req.ticket), answer });
                self.ask(app, req, &call.script);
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
