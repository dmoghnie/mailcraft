//! `propose_agent`: an agent MailCraft's AI proposes in a chat (issue #236), made only once the
//! person approves its card, and then with **nothing granted**: no folder, secret, MCP server,
//! web, Chrome or sending. Grants are the person's alone to give, in the agent's editor. It
//! reads at most the accounts whose mail is already in the chat that proposed it, so a chat
//! can't hand an agent mail its own model was never given. It may come with a schedule (cron's
//! five fields) and the job done on it, kept as the agent's one trigger.
//!
//! Never proposed in a run arriving mail started (an agent stays, and works on what comes
//! after), nor by a helper; never made unasked, whatever Always allow holds: making one isn't
//! put back by Undo. Its line says all of it, its instructions whole, and its card in the
//! window shows each part ([`AgentProposal`]): what's approved is seen.
//!
//! The person may look at it in the agent's editor first, filled in with what was proposed,
//! and save it from there with what they changed and granted: `agent.save` naming the
//! proposal settles its card ([`Session::agent_proposal_reviewed`]), and its schedule is kept
//! as the card's Approve would have kept it.

use std::collections::BTreeSet;

use mailcraft_model::dates::cron::Cron;
use mailcraft_model::{AiTool, Part, Phrase, phrase};
use serde_json::{Value, json};

use super::Change;
use crate::Session;
use crate::blueprints::{self, ABOUT_MOST, AGENTS_MOST, Agent, NAME_MOST, Only};
use crate::session::ai::assistant::kept::AgentEdit;
use crate::session::ai::assistant::looking::said;
use crate::session::ai::assistant::{Automation, Chat, RunState};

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
pub fn approved_alone(tool: &str) -> bool {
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

/// An agent proposed, as its call gave it, for its card to show part by part: read from what
/// the model wrote, so each text is cut to what a proposal may hold. What's made is checked
/// again as it's approved; this is only what's shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentProposal {
    pub name: String,
    /// What it's for, in a line; none said: empty.
    pub about: String,
    pub instructions: String,
    /// The accounts whose mail it would read, by id.
    pub accounts: Vec<String>,
    /// Where it would run by itself: the job, and the schedule (cron's five fields).
    pub schedule: Option<(String, String)>,
}

impl AgentProposal {
    /// What `input`, a `propose_agent` call's, proposes: none where it names no agent.
    pub fn read(input: &Value) -> Option<AgentProposal> {
        let text = |v: &Value, k: &str, most: usize| -> String {
            v.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().chars().take(most).collect()
        };
        let name = text(input, "name", NAME_MOST);
        if name.is_empty() {
            return None;
        }
        let accounts = input.get("accounts").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let schedule = input.get("schedule").filter(|v| v.is_object()).map(|v| {
            let cron = text(v, "cron", mailcraft_model::dates::cron::CRON_MOST);
            (text(v, "job", PROPOSED_JOB_MOST), cron.split_ascii_whitespace().collect::<Vec<_>>().join(" "))
        });
        Some(AgentProposal {
            name,
            about: text(input, "about", ABOUT_MOST),
            instructions: text(input, "instructions", PROPOSED_INSTRUCTIONS_MOST),
            accounts: accounts.iter().filter_map(Value::as_str).take(ACCOUNTS_MOST).map(|id| id.trim().chars().take(64).collect()).collect(),
            schedule,
        })
    }
}

impl Chat {
    /// The agent its call `call` proposed (`propose_agent`), for its card: none for any other
    /// call, or one that names no agent.
    pub fn proposed_agent(&self, call: &str) -> Option<AgentProposal> {
        let run = self.run(call).filter(|r| r.tool == PROPOSE_AGENT)?;
        // A script's proposal keeps its own input; the model's is its call's.
        let own = || self.turns.iter().flat_map(|t| &t.turn.calls).find(|c| c.id == call).map(|c| &c.input);
        let input = if run.input.is_null() { own() } else { Some(&run.input) };
        AgentProposal::read(input?)
    }
}

/// The tool, as the model is told it.
pub(in crate::session::ai::assistant) fn tool() -> AiTool {
    AiTool {
        name: PROPOSE_AGENT.into(),
        description: "Propose a new agent, which may run on a schedule: a standing definition (its name, what it's for, its instructions, the accounts it reads). Only when the person asks for an agent, or for a job done regularly. Nothing is made until they approve. Approved, it's made with nothing granted (no folders, secrets, servers, web, Chrome or sending), so write instructions that work by reading mail and proposing changes. It reads at most the accounts whose mail is already in this chat.".into(),
        schema: json!({"type": "object", "properties": {
            "name": {"type": "string", "description": "Its name, each agent's own", "maxLength": NAME_MOST},
            "about": {"type": "string", "description": "What it's for, in one line", "maxLength": ABOUT_MOST},
            "instructions": {"type": "string", "description": "What its model is told in every conversation; the person reads it all", "maxLength": PROPOSED_INSTRUCTIONS_MOST},
            "accounts": {"type": "array", "items": {"type": "string"}, "maxItems": ACCOUNTS_MOST, "description": "The accounts it reads (ids), among those whose mail is in this chat"},
            "schedule": {"type": "object", "properties": {
                "cron": {"type": "string", "description": "Cron's five fields, in the person's time"},
                "job": {"type": "string", "description": "What it does at each of those times", "maxLength": PROPOSED_JOB_MOST}}, "required": ["cron", "job"]}},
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

    /// The person made `agent` in its editor from the proposal `call` of chat `chat_id` (its
    /// card's Review first): the card is settled as done, the agent says it came from it, and
    /// the schedule proposed is kept as its trigger, as approving the card would have. Nothing
    /// where no such proposal waits.
    pub(in crate::session::ai::assistant) fn agent_proposal_reviewed(&mut self, agent: &Agent, chat_id: &str, call: &str) {
        let Ok(chat) = self.assistant_chat(chat_id).map(|c| c.clone()) else { return };
        let Some(proposed) = chat.proposals().into_iter().find(|c| c.id == call && c.name == PROPOSE_AGENT) else { return };
        self.agent_from_card(&agent.id, chat_id);
        let mut done = format!(
            "Done: the person made agent “{}” themselves from this proposal, in its editor, changing and granting what they chose. Don't propose it again.",
            agent.name
        );
        if let Some(given) = proposed.input.get("schedule").filter(|v| !v.is_null()) {
            let kept = self.proposed_schedule(given, &agent.name).and_then(|(job, expr)| {
                self.automation_save(Automation::on_schedule(agent.name.clone(), job, expr), None, Some(&agent.id)).map_err(|e| said(&e))
            });
            match kept {
                Ok(_) => done.push_str(" Its schedule is kept as its trigger."),
                Err(why) => done.push_str(&format!(" Its schedule wasn't kept ({why}): they can add it in its editor.")),
            }
        }
        if let Err(e) = self.assistant_settle(chat_id, call, RunState::Done, done) {
            log::info!("a proposed agent's card couldn't be settled: {e}");
        }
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
