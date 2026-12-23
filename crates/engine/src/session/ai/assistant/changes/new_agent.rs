//! `propose_agent`: an agent MailCraft's AI proposes in a chat (issue #236), made only once the
//! person approves its card, and then with **nothing granted**: no folder, secret, MCP server,
//! web, Chrome or sending. Grants are the person's alone to give, in the agent's editor. It
//! reads at most the accounts whose mail is already in the chat that proposed it, so a chat
//! can't hand an agent mail its own model was never given. It may come with a schedule (cron's
//! five fields) and the job done on it, kept as the agent's one trigger.
//!
//! Never proposed in a run arriving mail started (an agent stays, and works on what comes
//! after), nor by a helper; never made unasked, whatever Always allow holds: making one isn't
//! put back by Undo. The card says all of it, its instructions whole: what's approved is seen.

use std::collections::BTreeSet;

use mailcraft_model::dates::cron::Cron;
use mailcraft_model::{AiTool, Part, Phrase, phrase};
use serde_json::{Value, json};

use super::Change;
use crate::Session;
use crate::blueprints::{self, ABOUT_MOST, AGENTS_MOST, NAME_MOST, Only};
use crate::session::ai::assistant::kept::AgentEdit;
use crate::session::ai::assistant::looking::said;
use crate::session::ai::assistant::{Automation, Chat};

/// The tool's name.
pub(in crate::session::ai::assistant) const PROPOSE_AGENT: &str = "propose_agent";
/// The longest instructions an agent is proposed with, in characters: what a card can show
/// whole. The person may write more in its editor.
const PROPOSED_INSTRUCTIONS_MOST: usize = 2000;
/// The longest job its schedule is proposed with, in characters.
const PROPOSED_JOB_MOST: usize = 1000;
/// The most accounts it's proposed to read.
const ACCOUNTS_MOST: usize = 16;
/// Why a chat begun by arriving mail proposes no agent.
const BY_MAIL: &str = "a chat begun by arriving mail doesn't propose agents: an agent stays, and works on what comes after. Say what agent would help in the report instead";
/// Why a helper proposes none.
const BY_HELPER: &str = "a helper doesn't propose agents: say what agent would help in your answer instead";

/// Whether what tool `tool` proposes is approved on its own card, never with others (Approve
/// all, several ticked in the review inbox): a loop's message, and an agent to be made.
pub(crate) fn approved_alone(tool: &str) -> bool {
    tool == PROPOSE_AGENT || mailcraft_model::loops::APPROVED_ALONE.contains(&tool)
}

/// An agent as a chat proposed it.
pub(in crate::session::ai::assistant) struct ProposedAgent {
    pub(super) name: String,
    pub(super) about: String,
    pub(super) instructions: String,
    /// The accounts whose mail it reads: among those in the chat that proposed it.
    pub(super) accounts: BTreeSet<String>,
    /// The job done on a schedule, and the schedule (cron's five fields).
    pub(super) schedule: Option<(String, String)>,
    /// The chat that proposed it.
    pub(super) chat: String,
}

/// The tool, as the model is told it.
pub(in crate::session::ai::assistant) fn tool() -> AiTool {
    AiTool {
        name: PROPOSE_AGENT.into(),
        description: "Propose a new agent: a named, standing definition (what it's for, its instructions, the accounts whose mail it reads) the person can then start conversations with, and that may run by itself on a schedule. Only when the person asks for an agent, or for a job done regularly. The person approves it or not; nothing is made until they do. Approved, it's made with nothing granted (no folders, secrets, MCP servers, web, Chrome or sending): the person grants those in its editor, so write instructions that work with reading mail and proposing changes alone. It reads at most the accounts whose mail is already in this chat.".into(),
        schema: json!({"type": "object", "properties": {
            "name": {"type": "string", "description": "What it's called, each agent's own", "maxLength": NAME_MOST},
            "about": {"type": "string", "description": "What it's for, in one line", "maxLength": ABOUT_MOST},
            "instructions": {"type": "string", "description": "What its model is told in every conversation: the person reads all of it before approving", "maxLength": PROPOSED_INSTRUCTIONS_MOST},
            "accounts": {"type": "array", "items": {"type": "string"}, "maxItems": ACCOUNTS_MOST, "description": "The accounts whose mail it reads (their ids), among those whose mail is in this chat; none: it reads no mail until the person says which"},
            "schedule": {"type": "object", "description": "When it runs by itself, if it does", "properties": {
                "cron": {"type": "string", "description": "Cron's five fields, where the person is: minute, hour, day of the month, month, day of the week (\"0 9 * * 1-5\": weekdays at 09:00)"},
                "job": {"type": "string", "description": "What it does at each of those times, in words, as the person would ask it", "maxLength": PROPOSED_JOB_MOST}}, "required": ["cron", "job"]}},
            "required": ["name", "instructions"]}),
    }
}

impl Session {
    /// Whether what tool `tool` proposes is an agent to be made: only the person approves that.
    pub(crate) fn proposes_agent(tool: &str) -> bool {
        tool == PROPOSE_AGENT
    }

    /// The agent `propose_agent` asks for with `input`, checked: its name its own, its texts
    /// within what a card shows, its accounts among the chat's, its schedule one that reads.
    /// Why not, for the model.
    pub(super) fn agent_proposal_of(&mut self, chat: &Chat, input: &Value) -> Result<Change, String> {
        if chat.started_by_mail {
            return Err(BY_MAIL.into());
        }
        if chat.helper.is_some() {
            return Err(BY_HELPER.into());
        }
        let text = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or_default();
        let (name, about) = blueprints::checked(text("name"), text("about"))?;
        let instructions = blueprints::checked_instructions(text("instructions"))?;
        if instructions.is_empty() {
            return Err("`instructions` is required: what the agent's model is told in every conversation".into());
        }
        if instructions.chars().count() > PROPOSED_INSTRUCTIONS_MOST {
            return Err(format!(
                "`instructions`: at most {PROPOSED_INSTRUCTIONS_MOST} characters in a proposal (the person may write more in its editor)"
            ));
        }
        let agents = self.agents();
        if blueprints::name_taken(&agents, &name, None) {
            return Err(format!("an agent named {name} is kept already: propose another name"));
        }
        // The Assistant is one of them, and isn't kept.
        if agents.len() > AGENTS_MOST {
            return Err(format!("at most {AGENTS_MOST} agents are kept: the person deletes one first"));
        }
        let accounts = self.proposed_accounts(chat, input.get("accounts"))?;
        let schedule = match input.get("schedule").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => Some(self.proposed_schedule(v, &name)?),
        };
        Ok(Change::Agent(Box::new(ProposedAgent { name, about, instructions, accounts, schedule, chat: chat.id.clone() })))
    }

    /// The accounts `given` names for a proposed agent: each one whose mail is in `chat`
    /// already, and that its model may read.
    fn proposed_accounts(&self, chat: &Chat, given: Option<&Value>) -> Result<BTreeSet<String>, String> {
        let Some(given) = given.filter(|v| !v.is_null()) else { return Ok(BTreeSet::new()) };
        let ids = given.as_array().filter(|ids| ids.len() <= ACCOUNTS_MOST).ok_or("`accounts` is a list of account ids")?;
        let mut accounts = BTreeSet::new();
        for id in ids {
            let id = id.as_str().map(str::trim).filter(|id| !id.is_empty()).ok_or("`accounts` is a list of account ids")?;
            self.readable_by(chat, id)?;
            if !chat.accounts.iter().any(|a| a == id) {
                return Err(format!(
                    "no mail of account {} is in this chat: an agent is proposed to read only accounts whose mail the chat has read; the person may add others in its editor",
                    id.chars().take(64).collect::<String>()
                ));
            }
            accounts.insert(id.to_string());
        }
        Ok(accounts)
    }

    /// A proposed agent's schedule: the job, and cron's five fields that read. Its trigger
    /// takes the agent's name, so no automation is called that yet.
    fn proposed_schedule(&mut self, given: &Value, name: &str) -> Result<(String, String), String> {
        let text = |k: &str| given.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default();
        let (cron, job) = (text("cron"), text("job"));
        Cron::parse(cron).map_err(|e| format!("`schedule.cron`: {e}"))?;
        if job.is_empty() || job.chars().count() > PROPOSED_JOB_MOST {
            return Err(format!("`schedule.job`: what it does at each time, in 1 to {PROPOSED_JOB_MOST} characters"));
        }
        self.automations_load();
        if self.ai.assistant.automations.list().iter().any(|a| a.name == name) {
            return Err(format!("an automation named {name} is kept already, and its schedule would take that name: propose another name"));
        }
        Ok((job.to_string(), cron.split_ascii_whitespace().collect::<Vec<_>>().join(" ")))
    }

    /// What the card says of it: all of it, its instructions whole, so what's approved is seen.
    pub(super) fn agent_proposal_line(&self, p: &ProposedAgent) -> Phrase {
        let mut parts: Vec<Part> = vec![phrase!("Create the agent “{name}”", name = p.name.as_str()).into()];
        if !p.about.is_empty() {
            parts.push(Part::Text(p.about.clone()));
        }
        if let Some((job, cron)) = &p.schedule
            && let Ok(schedule) = Cron::parse(cron)
        {
            parts.push(phrase!("Runs: {when}, to do “{job}”", when = schedule.reading(self.clock.style), job = job.as_str()).into());
        }
        let names: Vec<String> = p.accounts.iter().map(|id| self.account(id).map_or_else(|| id.clone(), |a| a.config.name.clone())).collect();
        parts.push(if names.is_empty() { phrase!("Reads no mail").into() } else { phrase!("Reads: {accounts}", accounts = names.join(", ")).into() });
        parts.push(phrase!("No grants yet").into());
        parts.push(phrase!("Its instructions: “{text}”", text = p.instructions.as_str()).into());
        // Between dots: no words of its own, so each part is said as its kind is.
        let template = (0..parts.len()).map(|i| format!("{{p{i}}}")).collect::<Vec<_>>().join(" · ");
        Phrase { context: String::new(), template, args: parts.into_iter().enumerate().map(|(i, part)| (format!("p{i}"), part)).collect() }
    }

    /// The agent approved, made: with nothing granted, reading the accounts proposed, and its
    /// schedule kept as its trigger.
    pub(super) fn agent_proposal_made(&mut self, p: ProposedAgent) -> Result<String, String> {
        let edit = AgentEdit {
            name: Some(p.name),
            about: Some(p.about),
            instructions: Some(p.instructions),
            accounts: Some(Only::These(p.accounts)),
            ..AgentEdit::default()
        };
        let agent = self.agent_save(None, edit).map_err(|e| said(&e))?;
        self.agent_from_card(&agent.id, &p.chat);
        let granted = "with nothing granted: the person grants what it may use in its editor (Agents, its box, Edit agent)";
        let Some((job, expr)) = p.schedule else {
            return Ok(format!("Done: agent “{}” made, {granted}.", agent.name));
        };
        let trigger = Automation::on_schedule(agent.name.clone(), job, expr);
        Ok(match self.automation_save(trigger, None, Some(&agent.id)) {
            Ok(_) => format!("Done: agent “{}” made with its schedule, {granted}.", agent.name),
            Err(e) => format!(
                "Done: agent “{}” made, {granted}. Its schedule couldn't be kept ({}): the person can add it in its editor.",
                agent.name,
                said(&e)
            ),
        })
    }
}
