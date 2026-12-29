//! Agents' script drafts in the window (fork issue 125). Writing, sharing and reviewing a draft
//! change the agents' store, so each is asked about first, as any change of theirs. A draft put
//! to the person to keep is shown whole, who wrote it and who reviewed it: kept, it joins the
//! plugin library with their names; not, it is marked rejected. A draft runs only as
//! `script.run` runs a script, reading; one whose text came from a message is always shown to the
//! person first, even when they let agents run scripts without asking.

use std::sync::Arc;

use serde_json::{Value, json};

use super::{AgentAnswer, AgentAsk, Outcome, Shown, agent_who, shown_text, verdict_words};
use crate::*;

type Claim = Arc<dyn Fn() -> bool + Send + Sync>;

/// The longest draft, in characters, as the agents' store bounds it.
const SOURCE_MOST: usize = 20_000;
/// The longest review notes, in bytes.
const NOTES_MOST: usize = 8192;
/// The most reviews a kept script carries, as the engine keeps them.
const REVIEWS_KEPT: usize = 64;
/// The most reviews named one by one when a draft is put to the person.
const REVIEWS_SHOWN: usize = 8;

fn invalid() -> AgentAnswer {
    AgentAnswer::Now(Err("invalid script draft parameters".into()))
}

impl MailApp {
    /// An agent's request about a script draft: see the module's documentation.
    pub(super) fn agent_script_request(&mut self, claim: Claim, method: &str, params: &Value) -> AgentAnswer {
        let Some(session) = params["session"].as_i64().filter(|id| *id > 0) else { return invalid() };
        if params["credential"].as_str().is_none_or(|token| token.len() != 36) {
            return invalid();
        }
        let positive = |key: &str| params[key].as_i64().filter(|id| *id > 0);
        match method {
            "agents.scriptWrite" => self.agent_script_write(claim, session, params),
            "agents.scriptShare" => match (positive("draft"), positive("withSession"), positive("withConversation")) {
                (Some(draft), Some(other), None) if other != session => {
                    self.agent_execute(claim, method, json!({"session":session,"draft":draft,"withSession":other}))
                }
                (Some(draft), None, Some(group)) => {
                    self.agent_execute(claim, method, json!({"session":session,"draft":draft,"withConversation":group}))
                }
                _ => invalid(),
            },
            "agents.scriptReview" => {
                let verdict = params["verdict"].as_str().filter(|v| ["keep", "change", "reject"].contains(v));
                let notes = params.get("notes").map_or(Some(""), Value::as_str).filter(|n| n.len() <= NOTES_MOST);
                match (positive("draft"), verdict, notes) {
                    (Some(draft), Some(verdict), Some(notes)) => {
                        self.agent_execute(claim, method, json!({"session":session,"draft":draft,"verdict":verdict,"notes":notes}))
                    }
                    _ => invalid(),
                }
            }
            "agents.scriptPropose" => self.agent_script_propose(claim, session, &params["draft"]),
            "agents.scriptRun" => self.agent_script_run(claim, &params["draft"], params.get("params")),
            _ => invalid(),
        }
    }

    fn agent_script_write(&mut self, claim: Claim, session: i64, params: &Value) -> AgentAnswer {
        let text = |key: &str, most: usize| params[key].as_str().filter(|s| !s.trim().is_empty() && s.chars().count() <= most);
        let (Some(name), Some(about), Some(source), Some(from_mail)) =
            (text("name", 40), text("about", 500), text("source", SOURCE_MOST), params["fromMail"].as_bool())
        else {
            return invalid();
        };
        let base = params.get("baseScript").filter(|v| !v.is_null());
        if base.is_some_and(|b| b.as_str().is_none_or(|b| self.session.kept_script_revision(b).is_none())) {
            return AgentAnswer::Now(Err("no kept script has the name baseScript gives".into()));
        }
        let label = match self.agent_gate("agents.scriptWrite", params) {
            Ok(label) => label,
            Err(e) => return AgentAnswer::Now(Err(e)),
        };
        let mut about_lines = vec![tf!("Script: {name}", name = name), about.to_string()];
        if let Some(base) = base.and_then(Value::as_str) {
            about_lines.push(tf!("Replaces the kept script {name}", name = base));
        }
        if from_mail {
            about_lines.push(tl!("Its text came from a message's content").to_string());
        }
        let shown = Shown { text: shown_text(source.to_string()), about: about_lines, open: from_mail };
        let asked = json!({"session":session,"name":name,"about":about,"params":params.get("params"),"source":source,
            "baseScript":params.get("baseScript"),"baseDraft":params.get("baseDraft"),"fromMail":from_mail});
        self.agent_ask(claim, "agents.scriptWrite", label, asked, shown)
    }

    /// A draft the person let an agent write: what the agents' store records with it beside the
    /// agent's text. One that changes a kept script records that script's revision now, so a
    /// later edit of it stops the draft being kept over it; the desktop app sets `baseRevision`
    /// from this alone, never from the agent.
    pub(super) fn agent_script_written(&mut self, params: &Value) -> Result<Value, String> {
        let Some(base) = params["baseScript"].as_str() else { return Ok(json!({"baseRevision": null})) };
        let revision = self.session.kept_script_revision(base).ok_or_else(|| format!("{base} is no longer kept: nothing was written"))?;
        Ok(json!({"baseRevision": revision}))
    }

    /// A draft put to the person, as the agents' store gave it to its author: shown whole.
    fn agent_script_propose(&mut self, claim: Claim, session: i64, draft: &Value) -> AgentAnswer {
        let (Some(name), Some(source)) = (draft["name"].as_str(), draft["source"].as_str()) else { return invalid() };
        if draft["id"].as_i64().is_none_or(|id| id <= 0) || draft["author"]["session"].as_i64() != Some(session) || draft["state"] != "proposed" {
            return invalid();
        }
        // The store marked it as put to the person: refused here, it never was, and is open again.
        let label = match self.agent_gate("agents.scriptPropose", draft) {
            Ok(label) => label,
            Err(e) => {
                self.agent_script_unanswered(draft["id"].as_i64().unwrap_or_default());
                return AgentAnswer::Now(Err(e));
            }
        };
        let mut about = vec![tf!("Script: {name}", name = name)];
        about.extend(draft["about"].as_str().map(str::to_string));
        let person = |p: &Value| agent_who(p["session"].as_i64().unwrap_or_default(), p["agent"].as_str().unwrap_or_default());
        about.push(tf!("Written by {who}", who = person(&draft["author"])));
        // Those against keeping it first, so none is missed; how many more there are, said.
        let reviews = draft["reviews"].as_array().map(Vec::as_slice).unwrap_or_default();
        let rank = |r: &&Value| match r["verdict"].as_str() {
            Some("reject") => 0,
            Some("change") => 1,
            Some("keep") => 3,
            _ => 2,
        };
        let mut ordered: Vec<&Value> = reviews.iter().take(REVIEWS_KEPT).collect();
        ordered.sort_by_key(rank);
        for review in ordered.iter().take(REVIEWS_SHOWN) {
            let verdict = verdict_words(review["verdict"].as_str().unwrap_or_default());
            about.push(tf!("Reviewed by {who}: {verdict}", who = person(&review["reviewer"]), verdict = verdict));
        }
        if ordered.len() > REVIEWS_SHOWN {
            about.push(tf!("More reviews: {n}", n = ordered.len() - REVIEWS_SHOWN));
        }
        if let Some(base) = draft["baseScript"].as_str() {
            about.push(tf!("Replaces the kept script {name}", name = base));
        }
        if draft["fromMail"] == true {
            about.push(tl!("Its text came from a message's content").to_string());
        }
        let shown = Shown { text: shown_text(source.to_string()), about, open: true };
        let answer = self.agent_ask(claim, "agents.scriptPropose", label, json!({"session":session,"draft":draft}), shown);
        if matches!(answer, AgentAnswer::Now(Err(_))) {
            self.agent_script_unanswered(draft["id"].as_i64().unwrap_or_default());
        }
        answer
    }

    /// A draft run as `script.run` runs a script of an agent's own: it only reads.
    fn agent_script_run(&mut self, claim: Claim, draft: &Value, given: Option<&Value>) -> AgentAnswer {
        let (Some(name), Some(source)) = (draft["name"].as_str(), draft["source"].as_str()) else { return invalid() };
        let run = json!({"code": source, "params": given.filter(|p| p.is_object()).cloned().unwrap_or_else(|| json!({}))});
        if draft["fromMail"] != true {
            return self.agent_execute(claim, "script.run", run);
        }
        // Text from a message is shown before it runs, whatever the person always allows.
        let label = match self.agent_gate("script.run", &run) {
            Ok(label) => label,
            Err(e) => return AgentAnswer::Now(Err(e)),
        };
        let about = vec![tf!("Script: {name}", name = name), tl!("Its text came from a message's content").to_string()];
        let shown = Shown { text: shown_text(source.to_string()), about, open: true };
        self.agent_ask(claim, "script.run", label, run, shown)
    }

    /// The person's answer to a draft put to them: kept in the plugin library with its authors,
    /// or rejected. Either is recorded in the agents' store ([`MailApp::take_agent_script_settles`]).
    pub(super) fn agent_script_decide(&mut self, ask: &AgentAsk, allow: bool) -> Result<Value, String> {
        let draft = &ask.params["draft"];
        let id = draft["id"].as_i64().filter(|id| *id > 0).ok_or("invalid script draft")?;
        // Noted by the draft's id alone: its text can be a message's.
        let noted = json!({"draft": id});
        if !allow {
            self.agent_log(&ask.command, &noted, Outcome::Denied);
            self.ui.agents.script_settles.push((id, Some(false)));
            return Err("the user didn't keep the script: it is marked rejected".into());
        }
        let kept = self.agent_gate(&ask.command, &ask.params).and_then(|_| self.session.keep_agent_draft(draft).map_err(|e| e.to_string()));
        match kept {
            Ok(name) => {
                self.agent_log(&ask.command, &noted, Outcome::Allowed);
                self.ui.agents.script_settles.push((id, Some(true)));
                Ok(json!({"kept": name, "draft": id}))
            }
            Err(e) => {
                self.agent_log(&ask.command, &noted, Outcome::Failed(e.clone()));
                self.agent_script_unanswered(id);
                Err(e)
            }
        }
    }

    /// An ask that ended without the person's answer (withdrawn, expired, refused, or failed before
    /// it could be put to them): a draft put to them is open again ([`Self::agent_script_unanswered`]).
    pub(super) fn agent_script_ended(&mut self, command: &str, params: &Value) {
        if command == "agents.scriptPropose"
            && let Some(id) = params["draft"]["id"].as_i64()
        {
            self.agent_script_unanswered(id);
        }
    }

    /// The draft `draft` was put to the person and no answer of theirs will come: the agents'
    /// store opens it again (`None`), so other sessions can review it and its author propose it
    /// again. Not while another ask of it still waits, nor twice.
    pub fn agent_script_unanswered(&mut self, draft: i64) {
        let waits = self.ui.agents.asks.iter().any(|a| a.command == "agents.scriptPropose" && a.params["draft"]["id"].as_i64() == Some(draft));
        if draft > 0 && !waits && !self.ui.agents.script_settles.contains(&(draft, None)) {
            self.ui.agents.script_settles.push((draft, None));
        }
    }

    /// The drafts put to the person since the last call, for the agents' store: kept
    /// (`Some(true)`), rejected (`Some(false)`), or never answered (`None`).
    pub fn take_agent_script_settles(&mut self) -> Vec<(i64, Option<bool>)> {
        std::mem::take(&mut self.ui.agents.script_settles)
    }

    /// One the agents' store couldn't take yet: given again by the next call.
    pub fn agent_script_settle_later(&mut self, draft: i64, kept: Option<bool>) {
        self.ui.agents.script_settles.push((draft, kept));
    }
}
