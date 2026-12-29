//! Proposals (design G, section 4): a command an agent asks for without waiting on the answer.
//! `engine.propose` checks it as `engine.execute` does, runs it at once where Always allow covers
//! it, and else puts it to the person, answering at once with its id. The agent reads what came
//! of it later (`engine.proposal`, `engine.proposals`) or takes it back (`engine.withdraw`); its
//! connection may close meanwhile. At most [`PROPOSALS_MOST`] wait at once, each up to a day;
//! what came of the last [`DECIDED_MOST`] is kept a day, while the window is open (an id it
//! doesn't know answers `gone`). The gate is checked again every frame and as the person allows
//! it, and a result is withheld while an account is kept from agents, as for a command. Each is
//! said in a notification as it comes, with Approve only where Undo puts the change back (owner
//! decision 7); it waits in the asking window, or, put off with Later, in File › Options › AI
//! agents and as a row of Waiting for you that leads back to that window (fork issue 185: no
//! way to allow it from the row), where one that ended unanswered meanwhile is said so.

use std::collections::VecDeque;

use super::*;

/// The control methods of proposals.
pub(crate) const METHODS: [&str; 4] = ["engine.propose", "engine.proposal", "engine.proposals", "engine.withdraw"];
/// The most proposals waiting for the person at once.
pub(crate) const PROPOSALS_MOST: usize = 32;
/// The most decided proposals kept.
const DECIDED_MOST: usize = 256;
/// How long a proposal waits, and how long what came of it is kept, in seconds.
pub(crate) const KEPT_SECONDS: i64 = 24 * 3600;
/// The longest proposal id read.
const ID_MOST: usize = 40;

/// Where a proposal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProposalState {
    /// Waiting for the person.
    Waiting,
    /// Allowed, and its server's answer awaited.
    Running,
    Ran,
    Denied,
    /// It couldn't run: refused as things changed, or it failed.
    Failed,
    /// Nobody answered it within a day.
    Expired,
    /// The agent took it back.
    Withdrawn,
}

impl ProposalState {
    /// As the agent reads it.
    pub fn code(self) -> &'static str {
        match self {
            ProposalState::Waiting => "waiting",
            ProposalState::Running => "running",
            ProposalState::Ran => "ran",
            ProposalState::Denied => "denied",
            ProposalState::Failed => "failed",
            ProposalState::Expired => "expired",
            ProposalState::Withdrawn => "withdrawn",
        }
    }
}

/// A proposal not decided yet: the ask it is, under its ticket.
#[derive(Clone, Debug)]
struct Open {
    id: String,
    ticket: u64,
    command: String,
    at: i64,
}

/// What came of a proposal, and when.
#[derive(Clone, Debug)]
struct Decided {
    id: String,
    command: String,
    state: ProposalState,
    answer: Result<Value, String>,
    at: i64,
}

/// The proposals agents made while this window is open.
#[derive(Default)]
pub struct Proposals {
    /// When the first was made (the session's clock): every id carries it, so one from an
    /// earlier window is never taken for one of this.
    epoch: Option<i64>,
    next: u64,
    open: Vec<Open>,
    decided: VecDeque<Decided>,
    /// The tickets the person denied, till their answer is taken.
    denied: Vec<u64>,
    /// Proposals not said in a notification yet.
    unsaid: Vec<u64>,
    /// The proposals the person put off with Later, by id: one that ends unanswered (expired,
    /// or taken back by its agent) is said so in Waiting for you until it's put away.
    put_off: Vec<String>,
}

impl Proposals {
    /// The person denied the proposal under `ticket`.
    pub(super) fn denied(&mut self, ticket: u64) {
        self.denied.push(ticket);
    }

    /// The waiting proposals' tickets, oldest first.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = u64> + '_ {
        self.open.iter().map(|o| o.ticket)
    }

    fn keep(&mut self, d: Decided) {
        // Answered after all: nothing more to tell of its having been put off.
        if !matches!(d.state, ProposalState::Expired | ProposalState::Withdrawn) {
            self.put_off.retain(|id| *id != d.id);
        }
        self.decided.push_back(d);
        while self.decided.len() > DECIDED_MOST {
            self.decided.pop_front();
        }
    }

    /// The proposal under `ticket` was put off with Later.
    pub(crate) fn put_off(&mut self, ticket: u64) {
        let Some(id) = self.open.iter().find(|o| o.ticket == ticket).map(|o| o.id.clone()) else { return };
        if !self.put_off.contains(&id) {
            self.put_off.push(id);
        }
        let over = self.put_off.len().saturating_sub(PROPOSALS_MOST);
        self.put_off.drain(..over);
    }

    /// The proposals put off that ended unanswered, while there's a record of them: each one's
    /// id, its command, and whether its agent took it back (else it expired).
    pub(crate) fn ended(&self) -> impl Iterator<Item = (&str, &str, bool)> + '_ {
        self.put_off.iter().filter_map(|id| {
            let d = self.decided.iter().rev().find(|d| d.id == *id)?;
            match d.state {
                ProposalState::Expired => Some((d.id.as_str(), d.command.as_str(), false)),
                ProposalState::Withdrawn => Some((d.id.as_str(), d.command.as_str(), true)),
                _ => None,
            }
        })
    }

    /// The ended proposal `id` put away: told of no more.
    pub(crate) fn put_away(&mut self, id: &str) {
        self.put_off.retain(|p| p != id);
    }
}

/// A proposal's id as the agent gave it, when it could be one.
fn id_of(params: &Value) -> Result<&str, String> {
    params
        .get("proposal")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty() && p.len() <= ID_MOST && p.starts_with('p'))
        .ok_or_else(|| "`proposal` is a proposal's id, as engine.propose gave it".into())
}

impl MailApp {
    /// A request about proposals: `method` (one of [`METHODS`]) with `params`.
    pub(super) fn agent_proposal_request(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.proposals_take_decided();
        match method {
            "engine.propose" => self.agent_propose(params),
            "engine.proposal" => Ok(self.proposal_said(id_of(params)?)),
            "engine.proposals" => Ok(self.proposals_said()),
            "engine.withdraw" => {
                let id = id_of(params)?;
                self.proposal_withdraw(id);
                Ok(self.proposal_said(id))
            }
            other => Err(format!("unknown method `{other}`")),
        }
    }

    /// `engine.propose`: the command checked and run as `engine.execute` runs it, but never
    /// waited on; its id and where it is.
    fn agent_propose(&mut self, params: &Value) -> Result<Value, String> {
        let command = params.get("command").and_then(Value::as_str).unwrap_or_default().to_string();
        if store_action(&command).is_some() {
            return Err("use the dedicated agent tool".into());
        }
        if self.ui.agents.proposals.open.len() >= PROPOSALS_MOST {
            return Err(format!("{PROPOSALS_MOST} proposals already wait for the person: read or withdraw one first"));
        }
        let now = self.session.clock.now;
        let p = &mut self.ui.agents.proposals;
        let epoch = *p.epoch.get_or_insert(now);
        p.next = p.next.saturating_add(1);
        let id = format!("p{epoch}-{}", p.next);
        let origin = Origin { proposal: Some(id.clone()), ..Origin::of(params) };
        let inner = params.get("params").cloned().unwrap_or_else(|| json!({}));
        match self.agent_execute_as(std::sync::Arc::new(|| true), &command, inner, origin) {
            AgentAnswer::Now(Ok(result)) => {
                self.ui.agents.proposals.keep(Decided { id: id.clone(), command, state: ProposalState::Ran, answer: Ok(result), at: now });
                Ok(self.proposal_said(&id))
            }
            AgentAnswer::Now(Err(e)) => Err(e),
            AgentAnswer::Asking(ticket) => {
                let p = &mut self.ui.agents.proposals;
                p.open.push(Open { id: id.clone(), ticket, command, at: now });
                if self.ui.agents.asks.iter().any(|a| a.ticket == ticket) {
                    p.unsaid.push(ticket);
                }
                Ok(self.proposal_said(&id))
            }
        }
    }

    /// Proposal `id` as the agent reads it: where it is, and what came of it (withheld while an
    /// account is kept from agents).
    fn proposal_said(&self, id: &str) -> Value {
        let p = &self.ui.agents.proposals;
        if let Some(o) = p.open.iter().find(|o| o.id == id) {
            let state = if self.ui.agents.asks.iter().any(|a| a.ticket == o.ticket) { ProposalState::Waiting } else { ProposalState::Running };
            return json!({"proposal": id, "command": o.command, "state": state.code(), "since": o.at});
        }
        let Some(d) = p.decided.iter().rev().find(|d| d.id == id) else {
            return json!({"proposal": id, "state": "gone",
                "error": "MailCraft has no record of this proposal: it closed since it was made, or it was decided more than a day ago"});
        };
        let mut said = json!({"proposal": id, "command": d.command, "state": d.state.code(), "at": d.at});
        match self.agent_answer(d.answer.clone()) {
            Ok(result) => said["result"] = result,
            Err(e) => said["error"] = json!(e),
        }
        said
    }

    /// Every proposal there is a record of, newest first: where each is, not what came of it.
    fn proposals_said(&self) -> Value {
        let p = &self.ui.agents.proposals;
        let open = p.open.iter().rev().map(|o| self.proposal_said(&o.id));
        let decided = p.decided.iter().rev().map(|d| json!({"proposal": d.id, "command": d.command, "state": d.state.code(), "at": d.at}));
        json!({"proposals": open.chain(decided).collect::<Vec<_>>()})
    }

    /// Proposal `id` taken back, if it still waits (one allowed already isn't).
    fn proposal_withdraw(&mut self, id: &str) {
        let Some(o) = self.ui.agents.proposals.open.iter().find(|o| o.id == id).cloned() else { return };
        if !self.ui.agents.asks.iter().any(|a| a.ticket == o.ticket) {
            return;
        }
        self.agent_withdraw(o.ticket);
        self.agent_log(&o.command, &Value::Null, Outcome::Failed("withdrawn by the agent".into()));
        self.proposal_closed(o, ProposalState::Withdrawn, Err("the agent withdrew it: nothing ran".into()));
    }

    fn proposal_closed(&mut self, o: Open, state: ProposalState, answer: Result<Value, String>) {
        let p = &mut self.ui.agents.proposals;
        p.open.retain(|x| x.ticket != o.ticket);
        p.unsaid.retain(|t| *t != o.ticket);
        let at = self.session.clock.now;
        self.ui.agents.proposals.keep(Decided { id: o.id, command: o.command, state, answer, at });
    }

    /// The answers decided for proposals taken from those the control channel sends: kept as
    /// what came of each.
    pub(super) fn proposals_take_decided(&mut self) {
        let tickets: Vec<u64> = self.ui.agents.proposals.open.iter().map(|o| o.ticket).collect();
        if tickets.is_empty() {
            return;
        }
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.ui.agents.decided).into_iter().partition(|(t, _)| tickets.contains(t));
        self.ui.agents.decided = rest;
        for (ticket, answer) in mine {
            let Some(o) = self.ui.agents.proposals.open.iter().find(|o| o.ticket == ticket).cloned() else { continue };
            let denied = self.ui.agents.proposals.denied.contains(&ticket);
            self.ui.agents.proposals.denied.retain(|t| *t != ticket);
            let state = match (&answer, denied) {
                (_, true) => ProposalState::Denied,
                (Ok(_), false) => ProposalState::Ran,
                (Err(_), false) => ProposalState::Failed,
            };
            self.proposal_closed(o, state, answer);
        }
    }

    /// Every frame: what was decided kept, proposals unanswered for a day taken back, records
    /// older than a day let go, and each new proposal said in a notification.
    pub(super) fn proposals_follow(&mut self, ctx: &egui::Context) {
        self.proposals_take_decided();
        let now = self.session.clock.now;
        let stale: Vec<Open> = self.ui.agents.proposals.open.iter().filter(|o| now.saturating_sub(o.at) >= KEPT_SECONDS).cloned().collect();
        for o in stale {
            // Noted under the agent that proposed it, not the one last answered.
            let by = self.ui.agents.asks.iter().find(|a| a.ticket == o.ticket).map(|a| a.by.clone());
            if self.agent_withdraw(o.ticket) {
                self.ui.agents.by = by.unwrap_or_default();
                self.agent_log(&o.command, &Value::Null, Outcome::Failed("nobody answered it within a day".into()));
                self.proposal_closed(o, ProposalState::Expired, Err("nobody answered it within a day: nothing ran".into()));
            }
        }
        self.ui.agents.proposals.decided.retain(|d| now.saturating_sub(d.at) < KEPT_SECONDS);
        // One put off whose record is gone, and that no longer waits, is told of no more.
        let p = &mut self.ui.agents.proposals;
        let known: Vec<String> = p.open.iter().map(|o| o.id.clone()).chain(p.decided.iter().map(|d| d.id.clone())).collect();
        p.put_off.retain(|id| known.contains(id));
        for ticket in std::mem::take(&mut self.ui.agents.proposals.unsaid) {
            let Some(ask) = self.ui.agents.asks.iter().find(|a| a.ticket == ticket).cloned() else { continue };
            self.proposal_notify(ctx, &ask);
        }
    }

    /// A proposal said in a notification: Approve where Undo puts the change back, nothing of
    /// an account kept online only is in it (owner decision 7) and the notification says all of
    /// what it's about; and Open.
    fn proposal_notify(&mut self, ctx: &egui::Context, ask: &AgentAsk) {
        let (body, whole) = self.ask_said(ask, tf!("An AI agent proposes: {command}", command = tl!(ask.label)));
        let approve = whole && !ask.read_there() && self.proposal_approvable(ask.ticket);
        self.notify_agent_proposal(ctx, ask.ticket, &body, approve);
    }

    /// What a notification says of `ask`, under `heading` (what the agent wants to do): what
    /// it's about, a line each as the asking window says it, as far as the system shows a
    /// notification's text. The one policy for what agents ask and what they propose (fork
    /// issue 187): nothing of what it names where an account kept online only is in it
    /// ([`MailApp::ask_private`]). Whether it says all of it, so a button there may decide it.
    pub(super) fn ask_said(&self, ask: &AgentAsk, heading: String) -> (String, bool) {
        if self.ask_private(ask) {
            return (heading, false);
        }
        let mut body = heading;
        let mut whole = !ask.about.is_empty();
        for line in &ask.about {
            let with = body.chars().count().saturating_add(line.chars().count()).saturating_add(1);
            if with > crate::app::actions::SAID_MOST {
                whole = false;
                break;
            }
            body.push('\n');
            body.push_str(line);
        }
        (body, whole)
    }

    /// Whether `ask` names anything of an account kept online only (issue #4: the system keeps
    /// its notifications), whatever the command: the account or a message of it in its params, a
    /// task or an event of it by its uid, or what the change touches (a draft's account). Its
    /// notification then says nothing of what it names.
    pub(super) fn ask_private(&self, ask: &AgentAsk) -> bool {
        let s = &self.session;
        let online: Vec<String> = s.accounts.iter().filter(|a| a.config.keeps_online()).map(|a| a.config.id.clone()).collect();
        if online.is_empty() {
            return false;
        }
        let uid = ask.params.get("uid").and_then(Value::as_str);
        let item = uid.and_then(|u| s.find_task(u).map(|t| t.account).or_else(|| s.find_event(u).map(|(a, _)| a.to_string())));
        let touched = s.outside_change(&ask.command, &ask.params).map(|c| c.accounts).unwrap_or_default();
        mailcraft_engine::allowing::reach::hidden_in(&online, &ask.params, 0).is_some()
            || item.is_some_and(|a| online.contains(&a))
            || touched.iter().any(|a| online.contains(a))
    }

    /// Whether the proposal under `ticket` may be approved from a notification now: it still
    /// waits, may run as things are, and Undo puts its change back.
    pub(crate) fn proposal_approvable(&self, ticket: u64) -> bool {
        let Some(ask) = self.ui.agents.asks.iter().find(|a| a.ticket == ticket && a.origin.proposal.is_some()) else { return false };
        self.agent_gate(&ask.command, &ask.params).is_ok() && self.session.outside_change(&ask.command, &ask.params).is_ok()
    }

    /// The proposal under `ticket` shown in the asking window, first (a notification's Open, or
    /// File › Options › AI agents).
    pub(crate) fn proposal_show(&mut self, ticket: u64) {
        self.ui.agents.show_ask(ticket);
    }
}
