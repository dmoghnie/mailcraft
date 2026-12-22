//! Automations run: those due on their schedule as the window's tick comes (each frame, each
//! CLI run), up to [`LATE_MOST`] late, once for each time; those whose search matches mail
//! arriving, as it arrives, up to [`RUNS_A_DAY_MOST`] times a day; and the person told of each
//! run as it ends: what it answered, the changes it proposes, or why it failed.

use std::cmp::Reverse;

use mailcraft_model::{AiRole, MessageKey, Summary, dates};
use serde::Serialize;

use super::super::looking::said;
use super::super::{CONTEXT_ITEMS_MOST, ContextItem, RunState};
use super::{Automation, AutomationRun, AutomationWhen};
use crate::blueprints::Only;
use crate::{CmdError, Session};

/// How late a run on schedule may still begin (MailCraft was closed at its time).
const LATE_MOST: i64 = 4 * 3600;
/// The most times one runs as mail arrives in a day: past it, it waits for the next day.
const RUNS_A_DAY_MOST: u32 = 24;
/// The most messages that arrived one run is given (the newest).
const MESSAGES_MOST: usize = CONTEXT_ITEMS_MOST;
/// The longest an answer told of is, in characters.
const TOLD_MOST: usize = 200;
/// Keep the latest attempt and up to 63 older ones per automation.
const PREVIOUS_MOST: usize = 63;
/// The days after today a schedule's next run is looked for: its own day next week at the
/// latest.
const WEEK_DAYS: i64 = 7;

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

/// What the model is told as a run begins: what set it off, how to go about it, and the job.
fn said_for(a: &Automation, scheduled: bool, arrived: bool) -> String {
    let how = match (arrived, scheduled) {
        (true, _) => "run by itself as mail arrived: the mail pointed at",
        (false, true) => "run by itself at its time",
        (false, false) => "run now as the person asked",
    };
    format!(
        "(The automation “{}”, {how}. The person may not be watching: don't ask them anything. Do what it says with your tools, propose every change it needs at once, for the person to approve later, and end with a short report of what you found and what you proposed.)\n\n{}",
        a.name, a.job
    )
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
    /// The automations due on their schedule run, and the runs that ended told of.
    pub(crate) fn automations_due(&mut self) {
        // Each automation has its agent before it runs (the first time: the migration).
        self.agents_load();
        let now = self.clock.now;
        let today = self.clock.local_day(now);
        let due: Vec<(String, i64)> = self
            .ai
            .assistant
            .automations
            .list()
            .iter()
            .filter(|a| !a.off && !self.agent_paused(a))
            .filter_map(|a| {
                let AutomationWhen::Daily { at, days } = a.when else { return None };
                // Yesterday's time too: one late past midnight.
                let time = |day: i64| {
                    let on = 1u8.checked_shl(dates::weekday_index(day)).is_some_and(|d| days & d != 0);
                    let t = self.clock.utc(day.saturating_mul(86_400).saturating_add(i64::from(at) * 60));
                    (on && t <= now && now - t <= LATE_MOST && t > a.after).then_some(t)
                };
                time(today).or_else(|| time(today.saturating_sub(1))).map(|t| (a.name.clone(), t))
            })
            .collect();
        for (name, t) in due {
            if let Err(e) = self.automation_begin(&name, &[], Some(t)) {
                log::info!("an automation couldn't run at its time: {e}");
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
                AutomationWhen::Daily { .. } => None,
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
            if let Err(e) = self.automation_begin(&name, &keys, None) {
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
    fn agent_reads(&self, a: &Automation) -> Only<String> {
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

    /// Automation `name` run now (`automation.run`): in a chat of its own, the chat's id.
    pub(super) fn automation_run(&mut self, name: &str) -> Result<String, CmdError> {
        self.automation_begin(name, &[], None)
    }

    /// Automation `name` begun in a chat of its own, given `arrived` (the mail that set it off),
    /// for the time `slot` of its schedule: the chat's id, or why it couldn't begin (kept as its
    /// last run, and told of).
    fn automation_begin(&mut self, name: &str, arrived: &[MessageKey], slot: Option<i64>) -> Result<String, CmdError> {
        self.agents_load();
        let a = self.automation_named(name)?;
        // Its run is an instance of its agent, under the definition that agent has now.
        let agent = a.agent.clone().filter(|id| self.agent(id).is_some());
        let rev = agent.as_deref().and_then(|id| self.agent(id)).map_or(0, |x| x.rev);
        let context: Vec<ContextItem> = arrived.iter().map(|k| ContextItem::Message { id: k.to_id() }).collect();
        let text = said_for(&a, slot.is_some(), !context.is_empty());
        let mut kept_chat = None;
        let sent = (|| {
            let scope = self.plugin_scope(mailcraft_store::plugins::Resources::Automations, name)?;
            let chat = self.assistant_new(&a.name, None);
            let c = self.assistant_chat(&chat)?;
            c.plugin_scope = scope;
            c.automation = Some(a.name.clone());
            c.agent.clone_from(&agent);
            c.started_by_mail = !arrived.is_empty();
            c.automation_origin = Some(if c.started_by_mail {
                crate::AutomationOrigin::MailArrival
            } else if slot.is_some() {
                crate::AutomationOrigin::Schedule
            } else {
                crate::AutomationOrigin::RunNow
            });
            let sent = self.assistant_send(Some(&chat), &text, &context, None, None, Default::default());
            // One that couldn't be begun isn't kept: it would be empty.
            let begun = self.ai.assistant.chats.get(&chat).is_some_and(|c| !c.turns.is_empty());
            if begun {
                kept_chat = Some(chat.clone());
            } else if let Err(e) = self.assistant_delete(&chat) {
                log::warn!("an automation's empty chat couldn't be deleted: {e}");
            }
            sent.map(|_| chat)
        })();
        let run = AutomationRun {
            at: self.clock.now,
            chat: kept_chat,
            scheduled_for: slot,
            error: sent.as_ref().err().map(said),
            messages: context.len(),
            told: false,
            rev,
        };
        self.automation_change(name, |a| {
            let mut next = a.clone();
            if let Some(previous) = next.last.replace(run.clone()) {
                if !previous.told {
                    next.pending_reports.push(previous.clone());
                }
                next.history.truncate(PREVIOUS_MOST - 1);
                next.history.insert(0, previous);
            }
            next.after = slot.map_or(a.after, |t| a.after.max(t));
            next
        });
        sent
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
            let mut collect = |run: &AutomationRun| {
                let outcome = match &run.chat {
                    Some(id) => self.run_ended(id),
                    None => Some(Some(Ended::failed(run.error.clone().unwrap_or_default()))),
                };
                let Some(outcome) = outcome else { return false };
                if let Some(Ended { said, made, proposals }) = outcome {
                    let waiting = proposals.len();
                    reports.push(AutomationReport { name: name.clone(), chat: run.chat.clone(), said, made, waiting, proposals });
                }
                changed = true;
                true
            };
            a.pending_reports.retain(|run| {
                if !collect(run) {
                    return true;
                }
                if let Some(previous) = a.history.iter_mut().find(|r| **r == *run) {
                    previous.told = true;
                }
                false
            });
            if let Some(last) = &mut a.last
                && !last.told
                && collect(last)
            {
                last.told = true;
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

    /// When automation `a` runs next on its schedule (Unix seconds), as [`Self::automations_due`]
    /// would begin it: the first of its days' times after now, within a week. None for one
    /// turned off, or one that runs as mail arrives. Read only: the Agents board says it.
    pub fn automation_next_run(&self, a: &Automation) -> Option<i64> {
        let AutomationWhen::Daily { at, days } = a.when else { return None };
        if a.off {
            return None;
        }
        let now = self.clock.now;
        let today = self.clock.local_day(now);
        (0..=WEEK_DAYS).map(|d| today.saturating_add(d)).find_map(|day| {
            let on = 1u8.checked_shl(dates::weekday_index(day)).is_some_and(|d| days & d != 0);
            let t = self.clock.utc(day.saturating_mul(86_400).saturating_add(i64::from(at) * 60));
            (on && t > now && t > a.after).then_some(t)
        })
    }

    /// The runs that ended since last asked, for the window to tell of.
    pub fn take_automation_reports(&mut self) -> Vec<AutomationReport> {
        std::mem::take(&mut self.ai.assistant.automations.ready)
    }
}
