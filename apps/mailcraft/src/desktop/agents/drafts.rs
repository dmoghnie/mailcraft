//! An agent's script draft put to the person, or run, is fetched from the agents' store first,
//! on the agent's own credential, so the window shows and acts on the draft as stored, never on
//! text the agent sends alongside. Proposing marks the draft as put to the person; running only
//! reads it. The window then asks about it as about any request of theirs.
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;
use std::time::Instant;

use craft_control::ControlRequest;
use mailcraft_ui_egui::{AgentAnswer, MailApp};
use serde_json::json;

use super::{ASK_WAIT, Channel, reply, store};

impl Channel {
    /// Ask the agents' store for the draft `req` names, on its owner's behalf: answered once
    /// the window has it ([`Channel::take_fetched`]).
    pub(super) fn fetch_draft(&mut self, app: &MailApp, req: ControlRequest, store: Option<&store::Events>) {
        let Some(store) = store else {
            reply(&req, Err("agent store unavailable".into()));
            return;
        };
        // Nothing is asked of the store for an agent the person doesn't let ask.
        if !app.session.prefs.agents || !app.session.prefs.agents_run {
            reply(&req, Err("AI agents need permission to ask to run commands".into()));
            return;
        }
        let method = if req.method == "agents.scriptPropose" { "agents.scriptPropose" } else { "agents.script" };
        let fields = json!({"session": req.params["session"], "credential": req.params["credential"], "draft": req.params["draft"]});
        let (mut inner, answer) = ControlRequest::new(method, fields);
        // The agent cancelling its request cancels the fetch with it.
        inner.ticket = Arc::clone(&req.ticket);
        store.request(inner);
        self.fetching.push((req, answer, Instant::now()));
    }

    /// The drafts the store gave since the last frame, each handed to the window with the request
    /// it was fetched for.
    pub(super) fn take_fetched(&mut self, app: &mut MailApp) {
        for (req, answer, since) in std::mem::take(&mut self.fetching) {
            let fetched = match answer.try_recv() {
                Ok(fetched) => fetched,
                Err(TryRecvError::Empty) if !req.ticket.is_cancelled() && since.elapsed() < ASK_WAIT => {
                    self.fetching.push((req, answer, since));
                    continue;
                }
                Err(_) => {
                    reply(&req, Err("the agent store didn't give the draft: nothing ran".into()));
                    continue;
                }
            };
            if fetched["ok"] != true {
                let _ = req.reply.send(fetched);
                continue;
            }
            let mut params = json!({"session": req.params["session"], "credential": req.params["credential"], "draft": fetched["result"]["draft"]});
            if let Some(given) = req.params.get("params") {
                params["params"] = given.clone();
            }
            let owner = Arc::clone(&req.ticket);
            match app.agent_request_while(&req.method, &params, move || since.elapsed() < ASK_WAIT && owner.take()) {
                AgentAnswer::Now(r) => {
                    // Marked as put to the person, and never put to them (agents turned off meanwhile).
                    if r.is_err() && req.method == "agents.scriptPropose" {
                        app.agent_script_unanswered(params["draft"]["id"].as_i64().unwrap_or_default());
                    }
                    reply(&req, r)
                }
                AgentAnswer::Asking(ticket) => self.asking.push((ticket, req, since)),
            }
        }
    }
}
