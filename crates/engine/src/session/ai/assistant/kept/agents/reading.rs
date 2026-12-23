//! What the Agents board reads of each agent ([`Session::agent_boxes`], `agent.list`): where it
//! stands, its instances (the chats that are it in operation) counted by how each stands, the
//! decisions waiting for the person, its triggers with their next run and how the last went,
//! the model it asks and what its replies cost today. Read from what's kept; nothing is asked.
//!
//! An instance stands as the conversations' switcher says a chat does: waiting on the person
//! (a change to approve, or a page a script handed them), running, failed, or done. A helper is
//! part of its parent's instance: listed, never counted.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::super::super::automations::{Automation, AutomationRun, AutomationWhen, RunEnd, RunSkip};
use super::super::super::{AutomationOrigin, Chat, ChatHead, TraceEnd};
use crate::Session;
use crate::blueprints::{ASSISTANT_ID, Agent, AgentOrigin};

/// The longest line of why a run failed, or what an agent is for, in characters.
const LINE_MOST: usize = 300;

/// Where an agent stands, in the order the board puts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentState {
    /// A decision of the person's waits in one of its conversations.
    NeedsYou,
    /// One of its conversations is at work.
    Working,
    /// What it did last failed.
    Failed,
    Idle,
    /// It's turned off, or every trigger it has is.
    Paused,
}

/// How one conversation of an agent stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstanceStanding {
    /// It waits on the person.
    Waiting,
    Running,
    Failed,
    /// It answered, stopped, or was never asked: earlier work.
    Done,
}

/// A conversation of an agent: one instance of it in operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInstance {
    pub chat: String,
    pub standing: InstanceStanding,
    /// When it last changed (Unix seconds).
    pub updated: i64,
    /// What started it, where an automation or an open loop did.
    pub origin: Option<AutomationOrigin>,
    /// A helper's chat: its parent's, by id. Part of that instance, not counted as one.
    pub parent: Option<String>,
    /// Sealed with a key this computer's keychain hasn't.
    pub locked: bool,
}

/// How a trigger's run went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "n")]
pub enum RunSaid {
    /// Still at work.
    Running,
    Answered,
    /// It proposes this many changes, waiting for the person.
    Proposed(usize),
    /// It couldn't begin, or its model failed.
    Failed,
    /// Its chat was deleted since, and how it ended wasn't kept: nothing more is known.
    Gone,
    /// It didn't run: why.
    Skipped(RunSkip),
}

/// A trigger's run, as its agent's box says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRun {
    /// When it began, or the time of its schedule it ran for.
    pub at: i64,
    pub chat: Option<String>,
    pub said: RunSaid,
    /// Why it failed, in a line, where that's known.
    pub why: String,
    /// The `rev` its agent had then (0: before there were agents).
    pub rev: u32,
    /// How many earlier times of its schedule came unrun before it.
    pub missed: u32,
    /// What its replies cost, in millionths, once it ended and where its model has prices.
    pub cost: u64,
}

/// What starts an agent without the person: an automation, shown as its trigger.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTrigger {
    /// The automation's name.
    pub name: String,
    pub when: AutomationWhen,
    pub off: bool,
    /// When its schedule runs it next.
    pub next: Option<i64>,
    pub last: Option<AgentRun>,
}

/// An agent as the board shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentBox {
    pub agent: Agent,
    /// What it's for, in a line: as the person said, else what its one trigger does.
    pub purpose: String,
    pub state: AgentState,
    /// Its conversations by how each stands (helpers not counted).
    pub running: usize,
    pub waiting: usize,
    pub done: usize,
    /// The decisions waiting for the person in them, as far as they're read: one a
    /// conversation at least.
    pub decisions: usize,
    /// Its conversations, the newest first, helpers among them.
    pub instances: Vec<AgentInstance>,
    pub triggers: Vec<AgentTrigger>,
    /// The soonest of its triggers' next runs.
    pub next_run: Option<i64>,
    /// A trigger of it that's on runs as mail arrives.
    pub on_arrival: bool,
    /// Its triggers' newest run.
    pub last: Option<AgentRun>,
    /// The model profile it asks now, by id: none where none is set up, or none it names may
    /// be asked.
    pub profile: Option<String>,
    /// What its replies that began today cost, in millionths, where its model's prices are
    /// known.
    pub cost_today: Option<u64>,
    /// Made for a plugin's automation, and the plugin is turned off: it doesn't run.
    pub plugin_off: bool,
    /// When it last did something (its newest conversation's change, or its making).
    pub updated: i64,
}

impl AgentBox {
    /// The conversations counted as its instances: every one but helpers.
    pub fn counted(&self) -> impl Iterator<Item = &AgentInstance> {
        self.instances.iter().filter(|i| i.parent.is_none())
    }
}

/// The first line of `text`, cut short.
fn first_line(text: &str) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().chars().take(LINE_MOST).collect()
}

impl Session {
    /// How the chat listed as `head` stands: the one reading the board's counts and its lists
    /// share.
    pub fn instance_standing(&self, head: &ChatHead, handoffs: &HashSet<&str>) -> InstanceStanding {
        let chat = self.ai.assistant.chats.get(&head.id);
        if head.waits_on_you.unwrap_or_else(|| chat.is_some_and(Chat::waits_on_person)) || handoffs.contains(head.id.as_str()) {
            return InstanceStanding::Waiting;
        }
        if self.assistant_busy(&head.id) {
            return InstanceStanding::Running;
        }
        match self.latest_chat_trace(&head.id).map(|t| t.end) {
            Some(TraceEnd::Failed | TraceEnd::ContextFull | TraceEnd::ProviderContextFull) => InstanceStanding::Failed,
            Some(TraceEnd::Stopped | TraceEnd::Left | TraceEnd::Limit | TraceEnd::Answered) => InstanceStanding::Done,
            Some(TraceEnd::Going) | None if chat.is_some_and(|c| c.error.is_some()) => InstanceStanding::Failed,
            Some(TraceEnd::Going) | None => InstanceStanding::Done,
        }
    }

    /// How `run` of an automation went, as far as what's read says.
    fn agent_run(&self, run: &AutomationRun, handoffs: &HashSet<&str>) -> AgentRun {
        let at = run.scheduled_for.unwrap_or(run.at);
        let made = |said, why: String| AgentRun { at, chat: run.chat.clone(), said, why, rev: run.rev, missed: run.missed, cost: run.cost };
        if let Some(RunEnd::Skipped { why }) = &run.ended {
            return made(RunSaid::Skipped(*why), String::new());
        }
        if let Some(why) = &run.error {
            return made(RunSaid::Failed, first_line(why));
        }
        let head = run.chat.as_deref().and_then(|c| self.ai.assistant.heads.iter().find(|h| h.id == c));
        // Its chat is gone: what was kept with the run says how it ended.
        let Some(head) = head else {
            return match &run.ended {
                Some(RunEnd::Answered) => made(RunSaid::Answered, String::new()),
                Some(RunEnd::Proposed { n }) => made(RunSaid::Proposed(*n), String::new()),
                Some(RunEnd::Failed { why }) => made(RunSaid::Failed, first_line(why)),
                Some(RunEnd::Skipped { .. }) | None => made(RunSaid::Gone, String::new()),
            };
        };
        let chat = self.ai.assistant.chats.get(&head.id);
        match self.instance_standing(head, handoffs) {
            InstanceStanding::Running => made(RunSaid::Running, String::new()),
            InstanceStanding::Waiting => made(RunSaid::Proposed(chat.map_or(1, |c| c.proposals().len().max(1))), String::new()),
            InstanceStanding::Failed => made(RunSaid::Failed, chat.and_then(|c| c.error.as_deref()).map(first_line).unwrap_or_default()),
            InstanceStanding::Done => made(RunSaid::Answered, String::new()),
        }
    }

    /// Automation `a` as its agent's trigger.
    fn agent_trigger(&self, a: &Automation, handoffs: &HashSet<&str>) -> AgentTrigger {
        AgentTrigger {
            name: a.name.clone(),
            when: a.when.clone(),
            off: a.off,
            next: self.automation_next_run(a),
            last: a.last.as_ref().map(|run| self.agent_run(run, handoffs)),
        }
    }

    /// Every agent as the board shows it: the Assistant first, then the rest, those that need
    /// the person first, then those at work, those that failed, the idle and the paused, the
    /// newest at work first in each.
    pub fn agent_boxes(&mut self) -> Vec<AgentBox> {
        self.agents_load();
        self.assistant_load();
        // A run's outcome is in its chat: each trigger's last run's is read once, left unread.
        let last_runs: Vec<String> = self.ai.assistant.automations.list().iter().filter_map(|a| a.last.as_ref()?.chat.clone()).collect();
        for chat in &last_runs {
            let a = &self.ai.assistant;
            let unread = !a.chats.contains_key(chat) && a.heads.iter().any(|h| &h.id == chat && !h.locked);
            if unread && let Err(e) = self.assistant_chat(chat) {
                log::debug!("an automation's last run couldn't be read for its agent's box: {e}");
            }
        }
        let s: &Session = self;
        let handoffs: HashSet<&str> = s.browser_handoff_chats().collect();
        let runs = s.run_agents();
        let costs = s.ai_cost_today_by_chat();
        let mut by_agent: HashMap<String, Vec<AgentInstance>> = HashMap::new();
        let mut cost_of: HashMap<String, u64> = HashMap::new();
        for head in s.ai.assistant.heads() {
            let agent = s.agent_of_head(head, &runs, 4);
            if let Some(cost) = costs.get(head.id.as_str()) {
                let sum = cost_of.entry(agent.clone()).or_default();
                *sum = sum.saturating_add(*cost);
            }
            by_agent.entry(agent).or_default().push(AgentInstance {
                chat: head.id.clone(),
                standing: s.instance_standing(head, &handoffs),
                updated: head.updated,
                origin: head.automation_origin,
                parent: head.parent.clone(),
                locked: head.locked,
            });
        }
        let agents = std::iter::once(Agent::assistant()).chain(s.ai.assistant.agents.list.iter().cloned());
        let mut boxes: Vec<AgentBox> = agents
            .map(|agent| s.agent_box(by_agent.remove(&agent.id).unwrap_or_default(), cost_of.get(&agent.id).copied(), &handoffs, agent))
            .collect();
        // The Assistant stays first, whatever it's doing.
        if let Some(rest) = boxes.get_mut(1..) {
            rest.sort_by_key(|b| (b.state, std::cmp::Reverse(b.updated)));
        }
        boxes
    }

    fn agent_box(&self, mut instances: Vec<AgentInstance>, cost_today: Option<u64>, handoffs: &HashSet<&str>, agent: Agent) -> AgentBox {
        instances.sort_by_key(|i| std::cmp::Reverse(i.updated));
        let automations = self.ai.assistant.automations.list();
        let triggers: Vec<AgentTrigger> =
            automations.iter().filter(|a| a.agent.as_deref() == Some(agent.id.as_str())).map(|a| self.agent_trigger(a, handoffs)).collect();
        let count = |standing: &[InstanceStanding]| instances.iter().filter(|i| i.parent.is_none() && standing.contains(&i.standing)).count();
        let (running, waiting) = (count(&[InstanceStanding::Running]), count(&[InstanceStanding::Waiting]));
        let done = count(&[InstanceStanding::Done, InstanceStanding::Failed]);
        let decisions = instances
            .iter()
            .filter(|i| i.parent.is_none() && i.standing == InstanceStanding::Waiting)
            .map(|i| self.ai.assistant.chats.get(&i.chat).map_or(1, |c| c.proposals().len().max(1)))
            .sum();
        let last = triggers.iter().filter_map(|t| t.last.clone()).max_by_key(|run| run.at);
        let newest = instances.iter().find(|i| i.parent.is_none());
        let paused = agent.off || (!triggers.is_empty() && triggers.iter().all(|t| t.off));
        // What it did last failed: its newest conversation, or a run that couldn't begin since.
        let run_failed = last.as_ref().is_some_and(|run| run.said == RunSaid::Failed && newest.is_none_or(|i| run.at >= i.updated));
        let failed = run_failed || newest.is_some_and(|i| i.standing == InstanceStanding::Failed);
        let state = if waiting > 0 {
            AgentState::NeedsYou
        } else if running > 0 {
            AgentState::Working
        } else if paused {
            AgentState::Paused
        } else if failed {
            AgentState::Failed
        } else {
            AgentState::Idle
        };
        let purpose = if agent.about.is_empty() && agent.id != ASSISTANT_ID {
            match automations.iter().filter(|a| a.agent.as_deref() == Some(agent.id.as_str())).collect::<Vec<_>>().as_slice() {
                [one] => first_line(&one.job),
                _ => String::new(),
            }
        } else {
            agent.about.clone()
        };
        let asked = Chat { profile: agent.profile.clone(), ..Chat::default() };
        let plugin_off = match &agent.origin {
            AgentOrigin::Plugin { id, .. } => {
                let on = self.store.as_ref().and_then(|store| store.plugin_state(id).ok().flatten()).is_some_and(|state| state.enabled);
                !on
            }
            _ => false,
        };
        AgentBox {
            purpose,
            state,
            running,
            waiting,
            done,
            decisions,
            next_run: triggers.iter().filter(|_| !agent.off).filter_map(|t| t.next).min(),
            on_arrival: !agent.off && triggers.iter().any(|t| !t.off && matches!(t.when, AutomationWhen::Arrives { .. })),
            last,
            profile: self.assistant_model(&asked).ok().map(|p| p.id),
            cost_today,
            plugin_off,
            updated: newest.map_or(agent.updated, |i| i.updated),
            instances,
            triggers,
            agent,
        }
    }
}
