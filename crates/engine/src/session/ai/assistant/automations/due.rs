//! Automations run: those due on their schedule as the window's tick comes (each frame, each
//! CLI run), once for the latest of the times that came (`schedule.rs`); those whose search
//! matches mail arriving, as it arrives, up to [`RUNS_A_DAY_MOST`] times a day; and the person
//! told of each run as it ends: what it answered, the changes it proposes, or why it failed.
//! How each ended is kept with it ([`RunEnd`]), so its history outlasts its chat.

use std::cmp::Reverse;

use mailcraft_model::{AiRole, MessageKey, Summary, dates};
use serde::Serialize;

use super::super::exchange::SendOptions;
use super::super::looking::said;
use super::super::{CONTEXT_ITEMS_MOST, ContextItem, RunState};
use super::place::Place;
use super::schedule::Due;
use super::{Automation, AutomationRun, AutomationWhen, RunEnd, RunSkip};
use crate::blueprints::Only;
use crate::{CmdError, Session};

/// How long after its moment a one-time run begins before it's said to be late.
const LATE_SAID: i64 = 10 * 60;
/// The most times one runs as mail arrives in a day: past it, it waits for the next day.
const RUNS_A_DAY_MOST: u32 = 24;
/// The most messages that arrived one run is given (the newest).
const MESSAGES_MOST: usize = CONTEXT_ITEMS_MOST;
/// The longest an answer told of is, in characters.
const TOLD_MOST: usize = 200;
/// Keep the latest attempt and up to 63 older ones per automation.
const PREVIOUS_MOST: usize = 63;
/// The longest line kept of why a run failed, in characters.
const WHY_MOST: usize = 200;

/// What sets a run off.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Start<'a> {
    /// The mail that arrived.
    pub(super) arrived: &'a [MessageKey],
    /// The time of its schedule it runs for; none: mail arrived, or the person ran it now.
    pub(super) slot: Option<i64>,
    /// How many earlier times of its schedule came unrun.
    pub(super) missed: u32,
}

/// A run that ended, for the window to tell the person of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationReport {
    /// The automation's name.
    pub name: String,
    /// The chat it ran in.
    pub chat: Option<String>,
    pub said: ReportSaid,
    /// How many changes it made under the person's Always allow.
    pub made: usize,
    /// How many changes it proposed wait for the person.
    pub waiting: usize,
    /// The changes it proposed that wait for the person, as its notification tells of them,
    /// each with whether the notification may approve it (`notice.rs`).
    pub proposals: Vec<super::ReportProposal>,
    /// How many earlier times of its schedule came unrun (MailCraft was closed): it ran once
    /// for all of them.
    pub missed: u32,
    /// The moment a one-time automation was set for, where it began late.
    pub late_for: Option<i64>,
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "text")]
pub enum ReportSaid {
    /// It answered: the start of its answer.
    Answered(String),
    /// It proposes this many changes, waiting for the person.
    Proposes(usize),
    /// It couldn't begin, or stopped: why.
    Failed(String),
}

/// How a run ended, for its report.
struct Ended {
    said: ReportSaid,
    /// How many changes it made under Always allow.
    made: usize,
    proposals: Vec<super::ReportProposal>,
}

impl Ended {
    /// It couldn't begin, or stopped: why.
    fn failed(why: String) -> Ended {
        Ended { said: ReportSaid::Failed(why), made: 0, proposals: Vec::new() }
    }
}

/// What the model is told as a run begins: what set it off (`notes`: what was missed, how late
/// it is, each a sentence), how to go about it, and the job.
fn said_for(a: &Automation, start: &Start<'_>, notes: &str) -> String {
    let how = match (!start.arrived.is_empty(), start.slot.is_some()) {
        (true, _) => "run by itself as mail arrived: the mail pointed at",
        (false, true) => "run by itself at its time",
        (false, false) => "run now as the person asked",
    };
    format!(
        "(The automation “{}”, {how}.{notes} The person may not be watching: don't ask them anything. Do what it says with your tools, propose every change it needs at once, for the person to approve later, and end with a short report of what you found and what you proposed.)\n\n{}",
        a.name, a.job
    )
}

/// How a run that ended is kept: never what it answered, which stays in its chat.
fn run_end(said: &ReportSaid) -> RunEnd {
    match said {
        ReportSaid::Answered(_) => RunEnd::Answered,
        ReportSaid::Proposes(n) => RunEnd::Proposed { n: *n },
        ReportSaid::Failed(why) => RunEnd::Failed { why: first_line(why).chars().take(WHY_MOST).collect() },
    }
}

/// The first line of `text`, cut short.
fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let mut told: String = line.chars().take(TOLD_MOST).collect();
    if line.chars().count() > TOLD_MOST {
        told.push('…');
    }
    told
}

impl Session {
    /// The automations due on their schedule run, once each whatever was missed, and the runs
    /// that ended told of.
    pub(crate) fn automations_due(&mut self) {
        // Each automation has its agent before it runs (the first time: the migration).
        self.agents_load();
        let due: Vec<(String, Due)> = self
            .ai
            .assistant
            .automations
            .list()
            .iter()
            .filter(|a| !a.off && !self.agent_paused(a))
            .filter_map(|a| Some((a.name.clone(), self.automation_due(a)?)))
            .collect();
        for (name, due) in due {
            match due {
                Due::Run { slot, missed } => {
                    if let Err(e) = self.automation_begin(&name, Start { arrived: &[], slot: Some(slot), missed }) {
                        log::info!("an automation couldn't run at its time: {e}");
                    }
                }
                // Kept as skipped, once: its next time is looked for from now.
                Due::TooLate { slot, missed } => {
                    let run = AutomationRun {
                        at: self.clock.now,
                        scheduled_for: Some(slot),
                        told: true,
                        ended: Some(RunEnd::Skipped { why: RunSkip::TooLate }),
                        missed,
                        ..AutomationRun::default()
                    };
                    self.automation_ran(&name, run, Some(self.clock.now));
                }
            }
        }
        self.automations_told();
    }

    /// Mail that arrived in an Inbox (what its rules left there): each automation it matches runs,
    /// given the newest of it.
    pub(crate) fn automations_arrived(&mut self, arrived: &[Summary]) {
        if arrived.is_empty() {
            return;
        }
        self.agents_load();
        let on: Vec<(String, String, Option<String>, Only<String>)> = self
            .ai
            .assistant
            .automations
            .list()
            .iter()
            .filter(|a| !a.off && !self.agent_paused(a))
            .filter_map(|a| match &a.when {
                AutomationWhen::Arrives { query, account } => Some((a.name.clone(), query.clone(), account.clone(), self.agent_reads(a))),
                AutomationWhen::Daily { .. } | AutomationWhen::Cron { .. } | AutomationWhen::Once { .. } => None,
            })
            .collect();
        for (name, query, account, reads) in on {
            let Ok(scope) = self.plugin_scope(mailcraft_store::plugins::Resources::Automations, &name) else { continue };
            let theirs: Vec<Summary> = arrived
                .iter()
                .filter(|m| scope.as_ref().is_none_or(|s| s.permits_account(&m.key.account)))
                // Mail of an account its agent doesn't read starts no run of it.
                .filter(|m| reads.has(&m.key.account))
                .filter(|m| account.as_ref().is_none_or(|a| *a == m.key.account))
                .cloned()
                .collect();
            let mut matched = self.arrived_matching(&query, &theirs);
            if matched.is_empty() {
                continue;
            }
            if !self.automation_may_run(&name) {
                log::info!("an automation ran as often as it may today, as mail arrived: it waits for tomorrow");
                continue;
            }
            matched.sort_by_key(|m| Reverse(m.date));
            let keys: Vec<MessageKey> = matched.into_iter().take(MESSAGES_MOST).map(|m| m.key.clone()).collect();
            if let Err(e) = self.automation_begin(&name, Start { arrived: &keys, slot: None, missed: 0 }) {
                log::info!("an automation couldn't run as mail arrived: {e}");
            }
        }
    }

    /// Whether the agent automation `a` is a trigger of is paused: none of its triggers run by
    /// themselves then (Run now still does, by the person's hand).
    fn agent_paused(&self, a: &Automation) -> bool {
        a.agent.as_deref().and_then(|id| self.agent(id)).is_some_and(|agent| agent.off)
    }

    /// The accounts whose mail the agent of automation `a` reads.
    pub(super) fn agent_reads(&self, a: &Automation) -> Only<String> {
        a.agent.as_deref().and_then(|id| self.agent(id)).map_or(Only::All, |agent| agent.accounts)
    }

    /// Whether automation `name` may run once more as mail arrives today: counted if so.
    fn automation_may_run(&mut self, name: &str) -> bool {
        let today = self.clock.local_day(self.clock.now);
        let runs = self.ai.assistant.automations.runs.entry(name.to_string()).or_insert((today, 0));
        if runs.0 != today {
            *runs = (today, 0);
        }
        if runs.1 >= RUNS_A_DAY_MOST {
            return false;
        }
        runs.1 = runs.1.saturating_add(1);
        true
    }

    /// Automation `name` run now (`automation.run`): the id of the chat it runs in.
    pub(in crate::session::ai::assistant) fn automation_run(&mut self, name: &str) -> Result<String, CmdError> {
        let chat = self.automation_begin(name, Start::default())?;
        chat.ok_or_else(|| CmdError::Failed("it didn't run".into()))
    }

    /// What a run of `a` set off by `start` is told beside its job: how many of its times were
    /// missed, and how late a one-time run is.
    fn start_notes(&self, a: &Automation, start: &Start<'_>, replaced: bool) -> String {
        let mut notes = String::new();
        match start.missed {
            0 => {}
            1 => notes.push_str(" One earlier run of it was missed while MailCraft was closed: this run stands for it too."),
            n => notes.push_str(&format!(" {n} earlier runs of it were missed while MailCraft was closed: this one run stands for them all.")),
        }
        if let Some(at) = self.late_for(a, start.slot) {
            notes.push_str(&format!(" It was set for {}, and MailCraft was closed then: say so in your report.", dates::full_time(at, &self.clock)));
        }
        if replaced {
            notes.push_str(" This is a new standing conversation: the one before is full, or was deleted.");
        }
        notes
    }

    /// The moment the one-time automation `a` was set for, where a run for `slot` begins late.
    fn late_for(&self, a: &Automation, slot: Option<i64>) -> Option<i64> {
        let at = slot.filter(|_| matches!(a.when, AutomationWhen::Once { .. }))?;
        (self.clock.now.saturating_sub(at) > LATE_SAID).then_some(at)
    }

    /// Automation `name` begun as `start` says, in a chat of its own or its agent's standing
    /// conversation: the chat's id, or why it couldn't begin (kept as its last run, and told
    /// of). `None` for a run on its schedule that's skipped, which is kept too: its search
    /// found nothing new, or its standing conversation waits on the person.
    fn automation_begin(&mut self, name: &str, start: Start<'_>) -> Result<Option<String>, CmdError> {
        self.agents_load();
        let a = self.automation_named(name)?;
        // Its run is an instance of its agent, under the definition that agent has now.
        let agent = a.agent.clone().filter(|id| self.agent(id).is_some());
        let rev = agent.as_deref().and_then(|id| self.agent(id)).map_or(0, |x| x.rev);
        let blank = AutomationRun { at: self.clock.now, scheduled_for: start.slot, rev, missed: start.missed, ..AutomationRun::default() };
        let skipped = |why: RunSkip| AutomationRun { told: true, ended: Some(RunEnd::Skipped { why }), ..blank.clone() };
        if start.slot.is_some() && self.nothing_matched(&a) {
            self.automation_ran(name, skipped(RunSkip::NothingMatched), start.slot);
            return Ok(None);
        }
        let place = match self.run_place(&a, agent.as_deref(), !start.arrived.is_empty()) {
            // Run by the person's hand, they're told where to decide; a one-time run waits
            // for them, and runs then.
            Ok(Place::Waits(_)) if start.slot.is_none() => {
                return Err(CmdError::Disabled("its conversation waits for your decision: decide there, then run it".into()));
            }
            Ok(Place::Waits(_)) if matches!(a.when, AutomationWhen::Once { .. }) => return Ok(None),
            Ok(Place::Waits(why)) => {
                self.automation_ran(name, skipped(why), start.slot);
                return Ok(None);
            }
            other => other,
        };
        let context: Vec<ContextItem> = start.arrived.iter().map(|k| ContextItem::Message { id: k.to_id() }).collect();
        let replaced = matches!(place, Ok(Place::Standing { replaced: true, .. }));
        let text = said_for(&a, &start, &self.start_notes(&a, &start, replaced));
        let (kept_chat, sent) = match place {
            Ok(place) => self.run_said(&a, agent, place, &text, &context, &start),
            Err(e) => (None, Err(e)),
        };
        let run = AutomationRun { chat: kept_chat, error: sent.as_ref().err().map(said), messages: context.len(), ..blank };
        self.automation_ran(name, run, start.slot);
        sent.map(Some)
    }

    /// The run of `a` said in `place`: the chat kept as its run's, and the chat it's in or why
    /// it couldn't begin. A chat begun for it that couldn't be isn't kept: it would be empty.
    /// A standing conversation it couldn't be said in isn't its run's: that says nothing of it.
    fn run_said(
        &mut self,
        a: &Automation,
        agent: Option<String>,
        place: Place,
        text: &str,
        context: &[ContextItem],
        start: &Start<'_>,
    ) -> (Option<String>, Result<String, CmdError>) {
        let scope = match self.plugin_scope(mailcraft_store::plugins::Resources::Automations, &a.name) {
            Ok(scope) => scope,
            Err(e) => return (None, Err(e)),
        };
        let (chat, standing) = match place {
            Place::Standing { chat, .. } => (chat, true),
            Place::New | Place::Waits(_) => (self.assistant_new(&a.name, None), false),
        };
        let c = match self.assistant_chat(&chat) {
            Ok(c) => c,
            Err(e) => return (None, Err(e)),
        };
        c.plugin_scope = scope;
        c.automation = Some(a.name.clone());
        c.agent = agent;
        // Never cleared: what other people's words limit a chat to, they limit it to for good.
        let by_mail = !start.arrived.is_empty();
        c.started_by_mail |= by_mail;
        c.automation_origin = Some(if by_mail {
            crate::AutomationOrigin::MailArrival
        } else if start.slot.is_some() {
            crate::AutomationOrigin::Schedule
        } else {
            crate::AutomationOrigin::RunNow
        });
        // In its standing conversation it's said after what that's answering.
        let sent = self.assistant_send(Some(&chat), text, context, None, None, SendOptions { queue: standing, ..SendOptions::default() });
        if standing {
            return (sent.is_ok().then(|| chat.clone()), sent);
        }
        let begun = self.ai.assistant.chats.get(&chat).is_some_and(|c| !c.turns.is_empty());
        if !begun && let Err(e) = self.assistant_delete(&chat) {
            log::warn!("an automation's empty chat couldn't be deleted: {e}");
        }
        (begun.then(|| chat.clone()), sent)
    }

    /// `run` kept as automation `name`'s last, the one before it moved to its history. Its
    /// schedule is handled up to `handled`; a one-time automation that ran, or was skipped,
    /// for its moment turns itself off, and stays in the list.
    fn automation_ran(&mut self, name: &str, run: AutomationRun, handled: Option<i64>) {
        self.automation_change(name, |a| {
            let mut next = a.clone();
            if let Some(previous) = next.last.replace(run.clone()) {
                // One said in the same standing conversation while this waited its turn ended
                // with this one: it's told of once.
                let with_this = previous.chat.is_some() && previous.chat == run.chat;
                if !previous.told && !with_this {
                    next.pending_reports.push(previous.clone());
                }
                next.history.truncate(PREVIOUS_MOST - 1);
                next.history.insert(0, AutomationRun { told: previous.told || with_this, ..previous });
            }
            next.after = handled.map_or(a.after, |t| a.after.max(t));
            if handled.is_some() && matches!(a.when, AutomationWhen::Once { .. }) {
                next.off = true;
            }
            next
        });
    }

    /// The runs that ended since last looked at, told of (once each): one whose chat was
    /// deleted, silently.
    fn automations_told(&mut self) {
        if !self.ai.assistant.automations.list().iter().any(|a| !a.pending_reports.is_empty() || a.last.as_ref().is_some_and(|r| !r.told)) {
            return;
        }
        let mut list = self.ai.assistant.automations.list().to_vec();
        let mut reports = Vec::new();
        let mut changed = false;
        for a in &mut list {
            let name = &a.name;
            let late_for = |run: &AutomationRun| {
                let at = run.scheduled_for.filter(|_| matches!(a.when, AutomationWhen::Once { .. }))?;
                (run.at.saturating_sub(at) > LATE_SAID).then_some(at)
            };
            // The run as it's kept once it ended (how, and what it cost): none while it goes on.
            let mut collect = |run: &AutomationRun| -> Option<AutomationRun> {
                let outcome = match &run.chat {
                    Some(id) => self.run_ended(id),
                    None => Some(Some(Ended::failed(run.error.clone().unwrap_or_default()))),
                }?;
                let mut kept = AutomationRun { told: true, ..run.clone() };
                if let Some(Ended { said, made, proposals }) = outcome {
                    let waiting = proposals.len();
                    kept.ended = Some(run_end(&said));
                    kept.cost = run.chat.as_deref().map_or(0, |chat| self.chat_cost_since(chat, run.at));
                    let (missed, late_for) = (run.missed, late_for(run));
                    reports.push(AutomationReport { name: name.clone(), chat: run.chat.clone(), said, made, waiting, proposals, missed, late_for });
                }
                changed = true;
                Some(kept)
            };
            let history = &mut a.history;
            a.pending_reports.retain(|run| {
                let Some(kept) = collect(run) else { return true };
                if let Some(previous) = history.iter_mut().find(|r| **r == *run) {
                    *previous = kept;
                }
                false
            });
            if let Some(last) = &mut a.last
                && !last.told
                && let Some(kept) = collect(last)
            {
                *last = kept;
            }
        }
        if changed {
            match self.automations_put(list) {
                Ok(()) => self.ai.assistant.automations.ready.extend(reports),
                Err(e) => log::warn!("automation reports couldn't be kept: {e}"),
            }
        }
    }

    /// How the run in chat `id` ended, with how many changes it made under Always allow and
    /// those that wait for the person: none while it goes on; `Some(None)` when its chat was
    /// deleted.
    fn run_ended(&mut self, id: &str) -> Option<Option<Ended>> {
        if self.ai.assistant.asking(id).is_some() {
            return None;
        }
        self.assistant_load();
        if !self.ai.assistant.heads.iter().any(|h| h.id == id) {
            return Some(None);
        }
        let chat = match self.assistant_chat(id) {
            Ok(c) => c,
            Err(e) => return Some(Some(Ended::failed(said(&e)))),
        };
        if chat.runs.iter().any(|r| r.state == RunState::Waiting) {
            return None;
        }
        let proposed = chat.proposals().len();
        let said = if proposed > 0 {
            ReportSaid::Proposes(proposed)
        } else if let Some(e) = &chat.error {
            ReportSaid::Failed(e.clone())
        } else {
            let answer = chat.turns.iter().rev().find(|t| t.turn.role == AiRole::Assistant).map(|t| first_line(&t.turn.text));
            ReportSaid::Answered(answer.unwrap_or_default())
        };
        let made = chat.runs.iter().filter(|r| r.by_always && r.state == RunState::Done).count();
        let proposals = if proposed > 0 {
            let chat = chat.clone();
            self.proposals_noticed(&chat)
        } else {
            Vec::new()
        };
        Some(Some(Ended { said, made, proposals }))
    }

    /// The runs that ended since last asked, for the window to tell of.
    pub fn take_automation_reports(&mut self) -> Vec<AutomationReport> {
        std::mem::take(&mut self.ai.assistant.automations.ready)
    }
}
