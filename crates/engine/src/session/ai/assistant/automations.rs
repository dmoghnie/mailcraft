//! Automations: a job said once in words, which MailCraft's AI does by itself each day at a
//! time, on a schedule written as cron's five fields, once at a moment, or as mail a search
//! matches arrives in an Inbox ([`schedule`] says when one is due). Each run is a chat of its
//! own, or said in its agent's standing conversation ([`place`]), begun with the job (and the
//! mail that arrived, pointed at): the model works with its tools as it does when the person
//! asks, and a change it calls for is proposed there, for the person to approve, never made by
//! itself. As a run ends, the person is told ([`due`]). They're kept in the data folder
//! (`ai-automations.json`); one turned off doesn't run.

use std::collections::HashMap;

use mailcraft_model::dates::cron::Cron as Schedule;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CmdError, CmdResult, CommandSpec, Session, p};

mod due;
mod notice;
mod place;
mod schedule;

pub use due::{AutomationReport, ReportSaid};
pub use notice::{NOTICE_APPROVE_MOST, ReportProposal};

/// The most automations kept.
const AUTOMATIONS_MOST: usize = 40;
/// The longest name, and the longest job, in characters.
const NAME_MOST: usize = 60;
const JOB_MOST: usize = 4_000;
/// The longest search, in characters.
const QUERY_MOST: usize = 500;
/// The minutes in a day.
const DAY_MINUTES: u16 = 24 * 60;
/// Every day of the week, Monday the lowest bit.
const EVERY_DAY: u8 = 0x7f;
/// The time a new one runs at, when not said: 8 in the morning.
const AT_FIRST: u16 = 8 * 60;
/// The year 10000 (Unix seconds): a moment a one-time automation runs at comes before it.
const MOMENT_MOST: i64 = 253_402_300_800;
/// Where the commands are.
const WHERE: &str = "AI assistant";

/// A job MailCraft's AI does by itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Automation {
    /// What the person calls it: each one's own.
    pub name: String,
    /// What to do, in the person's words, as they'd ask MailCraft's AI.
    pub job: String,
    pub when: AutomationWhen,
    /// Turned off: kept, but not run.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// It runs on its schedule for times after this only (Unix seconds): when it was saved or
    /// turned on, then the time of its last run, so none runs for a time before it was made,
    /// or twice for one.
    pub after: i64,
    /// Its last run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<AutomationRun>,
    /// Previous attempts, newest first. The most recent attempt is in `last`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<AutomationRun>,
    /// Earlier runs whose outcome still needs to reach the window.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pending_reports: Vec<AutomationRun>,
    /// The agent it's a trigger of, by id (`crate::blueprints`): none until it's given one,
    /// the first time agents are read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Where a run on its schedule happens: a chat of its own, or its agent's standing
    /// conversation. One that runs as mail arrives always has a chat of its own.
    #[serde(skip_serializing_if = "RunsIn::is_new")]
    pub runs_in: RunsIn,
    /// A search, as typed in the search box: a run on its schedule is skipped, no model asked,
    /// when it finds no mail that came to an Inbox since the last run. None: it always runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only_when: Option<String>,
}

/// Where an automation's run happens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunsIn {
    /// A chat of its own each time.
    #[default]
    New,
    /// Its agent's standing conversation: each run is said there, after what it's answering;
    /// one that comes while it waits on the person is skipped.
    Standing,
}

impl RunsIn {
    fn is_new(&self) -> bool {
        *self == RunsIn::New
    }
}

impl Automation {
    /// One called `name` that does `job` on the schedule `expr` (cron's five fields): as it's
    /// given to be saved, which checks it.
    pub(super) fn on_schedule(name: String, job: String, expr: String) -> Automation {
        Automation { name, job, when: AutomationWhen::Cron { expr }, ..Automation::default() }
    }

    /// It, a trigger of agent `agent` where one is named; of the one it had where none is.
    pub(super) fn of_agent(self, agent: Option<String>) -> Automation {
        Automation { agent: agent.or(self.agent.clone()), ..self }
    }

    /// It, running for times after `now` only: no time passed while its agent was paused is
    /// run for.
    pub(super) fn running_after(self, now: i64) -> Automation {
        Automation { after: self.after.max(now), ..self }
    }
}

/// When an automation runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AutomationWhen {
    /// Each day at `at` (minutes after midnight, where the person is), on the days of `days`
    /// (Monday the lowest bit).
    Daily {
        #[serde(default = "at_first")]
        at: u16,
        #[serde(default = "every_day")]
        days: u8,
    },
    /// As mail arrives in an Inbox (what its rules leave there) that `query` matches, as typed
    /// in the search box (empty: all of it), of `account` (none: any).
    Arrives {
        #[serde(default)]
        query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
    },
    /// On a schedule written as cron's five fields (`0 9 * * 1-5`), where the person is
    /// (`mailcraft_model::dates::cron`).
    Cron {
        #[serde(default)]
        expr: String,
    },
    /// Once, at `at` (Unix seconds): it runs, however late, then turns itself off.
    Once {
        #[serde(default)]
        at: i64,
    },
}

impl AutomationWhen {
    /// Whether it's a moment that came by `now`: one that runs once and has had its time.
    pub fn passed(&self, now: i64) -> bool {
        matches!(self, AutomationWhen::Once { at } if *at <= now)
    }

    /// Whether it runs on the clock (each day, on a schedule, once), not as mail arrives.
    pub fn timed(&self) -> bool {
        !matches!(self, AutomationWhen::Arrives { .. })
    }
}

impl Default for AutomationWhen {
    fn default() -> Self {
        AutomationWhen::Daily { at: AT_FIRST, days: EVERY_DAY }
    }
}

fn at_first() -> u16 {
    AT_FIRST
}

fn every_day() -> u8 {
    EVERY_DAY
}

/// An automation's run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutomationRun {
    /// When it began (Unix seconds).
    pub at: i64,
    /// The scheduled occurrence, including runs begun after waking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_for: Option<i64>,
    /// The chat it runs in; none when it couldn't begin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
    /// Why it couldn't begin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// How many messages that arrived it was given.
    #[serde(skip_serializing_if = "is_zero")]
    pub messages: usize,
    /// It ended, and the person was told.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub told: bool,
    /// The `rev` its agent had as it began: which definition it ran under. None (0) in a run
    /// kept before there were agents.
    #[serde(skip_serializing_if = "is_zero_rev")]
    pub rev: u32,
    /// How it ended, kept with it once known, so its history outlasts its chat. Never what it
    /// answered: that stays in the chat, which is sealed. None while it goes on, and in a run
    /// kept before this was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<RunEnd>,
    /// What its replies cost, in millionths, where its model's prices are known.
    #[serde(skip_serializing_if = "is_zero_cost")]
    pub cost: u64,
    /// How many times of its schedule passed unrun before this one (MailCraft was closed): it
    /// ran once for all of them.
    #[serde(skip_serializing_if = "is_zero_rev")]
    pub missed: u32,
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RunEnd {
    Answered,
    /// It proposed this many changes, for the person to approve.
    Proposed {
        n: usize,
    },
    /// It couldn't begin, or its model failed: why, in a line.
    Failed {
        why: String,
    },
    /// It didn't run.
    Skipped {
        why: RunSkip,
    },
}

/// Why a run on its schedule didn't run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "because", rename_all = "camelCase")]
pub enum RunSkip {
    /// Its standing conversation waited on a decision of the person's, since then.
    Waiting { since: i64 },
    /// Its search found no mail since its last run.
    NothingMatched,
    /// MailCraft was closed at its time, and stayed so past how late it may still begin.
    TooLate,
}

fn is_zero_cost(n: &u64) -> bool {
    *n == 0
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn is_zero_rev(rev: &u32) -> bool {
    *rev == 0
}

/// The automations as they run: those kept, once read, and what's to be told of them.
#[derive(Debug, Default)]
pub struct Automations {
    list: Option<Vec<Automation>>,
    /// The file couldn't be read: it isn't saved over.
    unread: bool,
    /// How many times each ran as mail arrived, on the day it last did: (day, runs).
    runs: HashMap<String, (i64, u32)>,
    /// The runs that ended, for the window to tell of.
    ready: Vec<AutomationReport>,
}

impl Automations {
    pub(super) fn reload_list(&mut self) {
        self.list = None;
        self.unread = false;
    }
    /// The automations kept, once read (the window's tick reads them).
    pub fn list(&self) -> &[Automation] {
        self.list.as_deref().unwrap_or_default()
    }

    /// Whether their file couldn't be read: nothing is saved over it, and no agent is made
    /// for what it may hold.
    pub(super) fn unread(&self) -> bool {
        self.unread
    }
}

/// `a` as it's kept (trimmed), or why it can't be.
pub(super) fn checked(a: Automation) -> Result<Automation, String> {
    let name = a.name.trim().to_string();
    if name.is_empty() || name.chars().count() > NAME_MOST || name.chars().any(char::is_control) {
        return Err(format!("an automation's name is from 1 to {NAME_MOST} characters, on one line"));
    }
    let job = a.job.trim().to_string();
    if job.is_empty() || job.chars().count() > JOB_MOST {
        return Err(format!("say what it does, in at most {JOB_MOST} characters"));
    }
    let when = match a.when {
        AutomationWhen::Daily { at, days } => {
            if at >= DAY_MINUTES {
                return Err("its time is in the day: from 00:00 to 23:59".into());
            }
            if days & EVERY_DAY == 0 {
                return Err("it runs on one day of the week at least".into());
            }
            AutomationWhen::Daily { at, days: days & EVERY_DAY }
        }
        AutomationWhen::Arrives { query, account } => {
            let query = query.trim().to_string();
            if query.chars().count() > QUERY_MOST {
                return Err(format!("its search is at most {QUERY_MOST} characters"));
            }
            let account = account.map(|a| a.trim().to_string()).filter(|a| !a.is_empty());
            AutomationWhen::Arrives { query, account }
        }
        AutomationWhen::Cron { expr } => {
            Schedule::parse(&expr).map_err(|e| e.to_string())?;
            AutomationWhen::Cron { expr: expr.split_ascii_whitespace().collect::<Vec<_>>().join(" ") }
        }
        AutomationWhen::Once { at } => {
            if at <= 0 || at >= MOMENT_MOST {
                return Err("its time is a date and a time of day".into());
            }
            AutomationWhen::Once { at }
        }
    };
    // Mail that arrives starts a chat of its own, and is its own check.
    let arrives = matches!(when, AutomationWhen::Arrives { .. });
    let only_when = a.only_when.as_deref().map(str::trim).filter(|q| !q.is_empty() && !arrives).map(str::to_string);
    if only_when.as_ref().is_some_and(|q| q.chars().count() > QUERY_MOST) {
        return Err(format!("its search is at most {QUERY_MOST} characters"));
    }
    let runs_in = if arrives { RunsIn::New } else { a.runs_in };
    Ok(Automation { name, job, when, runs_in, only_when, ..a })
}

/// What `when` says in params: `{"kind": "daily", "at": "08:00" or minutes, "days"?: [0-6] or
/// a mask}`, `{"kind": "cron", "expr": "0 9 * * 1-5"}`, `{"kind": "once", "at": Unix seconds}`,
/// or `{"kind": "arrives", "query"?, "account"?}`.
fn when_of(v: Option<&Value>) -> Result<AutomationWhen, CmdError> {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Ok(AutomationWhen::default()) };
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    match s("kind") {
        Some("daily") => {
            let at = match v.get("at") {
                None | Some(Value::Null) => AT_FIRST,
                Some(Value::String(t)) => minutes_of(t).ok_or_else(|| CmdError::Params("`at` is a time, as 08:00".into()))?,
                Some(n) => n.as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(|| CmdError::Params("`at` is a time, as 08:00".into()))?,
            };
            let days = match v.get("days") {
                None | Some(Value::Null) => EVERY_DAY,
                Some(Value::Array(ds)) => {
                    ds.iter().try_fold(0u8, |all, d| d.as_u64().filter(|d| *d < 7).map(|d| all | (1u8 << d))).ok_or_else(days_said)?
                }
                Some(n) => n.as_u64().and_then(|n| u8::try_from(n).ok()).ok_or_else(days_said)?,
            };
            Ok(AutomationWhen::Daily { at, days })
        }
        Some("arrives") => {
            Ok(AutomationWhen::Arrives { query: s("query").unwrap_or_default().to_string(), account: s("account").map(str::to_string) })
        }
        Some("cron") => {
            let expr = s("expr").ok_or_else(|| CmdError::Params("`expr` is a schedule's five fields, as 0 9 * * 1-5".into()))?;
            Ok(AutomationWhen::Cron { expr: expr.to_string() })
        }
        Some("once") => {
            let at = p::i64(v, "at").ok_or_else(|| CmdError::Params("`at` is a moment, in Unix seconds".into()))?;
            Ok(AutomationWhen::Once { at })
        }
        _ => Err(CmdError::Params(
            "`when` is {\"kind\": \"daily\", \"at\": \"08:00\"}, {\"kind\": \"cron\", \"expr\": \"0 9 * * 1-5\"}, {\"kind\": \"once\", \"at\": …} or {\"kind\": \"arrives\", \"query\": …}"
                .into(),
        )),
    }
}

fn days_said() -> CmdError {
    CmdError::Params("`days` are the days of the week, from 0 (Monday) to 6".into())
}

/// `08:00` in minutes after midnight.
fn minutes_of(t: &str) -> Option<u16> {
    let (h, m) = t.trim().split_once(':')?;
    let (h, m) = (h.trim().parse::<u16>().ok()?, m.trim().parse::<u16>().ok()?);
    (h < 24 && m < 60).then(|| h * 60 + m)
}

impl Session {
    /// The automations read from the data folder, the first time they're wanted.
    pub(crate) fn automations_load(&mut self) {
        let a = &mut self.ai.assistant.automations;
        if a.list.is_some() {
            return;
        }
        let read = self.store.as_ref().map(|s| mailcraft_store::plugins::Resources::Automations.load::<Automation>(s, Vec::new));
        let list = match read {
            Some(Ok(list)) => list.unwrap_or_default(),
            Some(Err(e)) => {
                log::warn!("the automations kept couldn't be read: {e}");
                a.unread = true;
                Vec::new()
            }
            None => Vec::new(),
        };
        a.list = Some(list);
    }

    /// The automation named `name`.
    fn automation(&self, name: &str) -> Option<&Automation> {
        self.ai.assistant.automations.list().iter().find(|a| a.name == name)
    }

    /// The automations as they are now, kept in the data folder.
    pub(super) fn automations_put(&mut self, list: Vec<Automation>) -> Result<(), CmdError> {
        if self.ai.assistant.automations.unread {
            return Err(CmdError::Failed(
                "the automations kept couldn't be read, so they aren't saved over: try again once MailCraft starts again".into(),
            ));
        }
        if let Some(store) = &self.store {
            mailcraft_store::plugins::Resources::Automations
                .save(store, &list)
                .map_err(|e| CmdError::Failed(format!("the automations couldn't be kept: {e}")))?;
        }
        self.ai.assistant.automations.list = Some(list);
        Ok(())
    }

    /// The automation named `name` changed by `change`, and kept; why not, logged.
    fn automation_change(&mut self, name: &str, change: impl Fn(&Automation) -> Automation) {
        let list = self.ai.assistant.automations.list().iter().map(|a| if a.name == name { change(a) } else { a.clone() }).collect();
        if let Err(e) = self.automations_put(list) {
            log::warn!("an automation's run couldn't be kept: {e}");
        }
    }

    /// `a` kept, in place of the one named `was` (none: a new one), checked first: it runs for
    /// times from now on, and keeps its last run. `agent`: the agent it's a trigger of from now
    /// on, by id (one the person made or changed, never the Assistant); none: the one it had,
    /// or, new, an agent of its own name.
    pub(super) fn automation_save(&mut self, a: Automation, was: Option<&str>, agent: Option<&str>) -> Result<Automation, CmdError> {
        let a = checked(a).map_err(CmdError::Params)?;
        if let Some(id) = agent {
            self.agents_load();
            if self.agent(id).is_none_or(|x| x.built_in()) {
                return Err(CmdError::Params(format!(
                    "no agent {} to be a trigger of: the Assistant has none",
                    id.chars().take(40).collect::<String>()
                )));
            }
        }
        if let AutomationWhen::Arrives { account: Some(id), .. } = &a.when
            && self.account(id).is_none()
        {
            return Err(CmdError::Params(format!("no account {id}")));
        }
        if !a.off && a.when.passed(self.clock.now) {
            return Err(CmdError::Params("its time has passed: give it a time to come".into()));
        }
        self.automations_load();
        if let Some(was) = was {
            self.automation_named(was)?;
        }
        let list = self.ai.assistant.automations.list();
        let others: Vec<Automation> = list.iter().filter(|k| Some(k.name.as_str()) != was).cloned().collect();
        if others.iter().any(|k| k.name == a.name) {
            return Err(CmdError::Params(format!("an automation named {} is kept already", a.name)));
        }
        if others.len() >= AUTOMATIONS_MOST {
            return Err(CmdError::Failed(format!("at most {AUTOMATIONS_MOST} automations are kept: delete one first")));
        }
        let old = list.iter().find(|k| Some(k.name.as_str()) == was);
        let a = Automation {
            after: self.clock.now,
            last: old.and_then(|o| o.last.clone()),
            history: old.map(|o| o.history.clone()).unwrap_or_default(),
            pending_reports: old.map(|o| o.pending_reports.clone()).unwrap_or_default(),
            agent: agent.map(str::to_string).or_else(|| old.and_then(|o| o.agent.clone())),
            ..a
        };
        // In its old place, renamed or changed; a new one last.
        let at = list.iter().position(|k| Some(k.name.as_str()) == was).unwrap_or(others.len());
        let mut kept = others;
        kept.insert(at.min(kept.len()), a.clone());
        // A new one is given an agent of its name, as those kept before there were agents
        // were; a renamed one's agent follows its name.
        let kept = self.agents_adopting(kept);
        let a = kept.iter().find(|k| k.name == a.name).cloned().unwrap_or(a);
        self.automations_put(kept)?;
        // Renamed, it keeps what it's always allowed to do.
        if let Some(was) = was {
            self.always_rename_automation(was, &a.name);
            if was != a.name {
                self.agent_follows_automation(was, &a.name);
            }
        }
        Ok(a)
    }

    /// The automation named `name`, or why there's none.
    fn automation_named(&mut self, name: &str) -> Result<Automation, CmdError> {
        self.automations_load();
        self.automation(name).cloned().ok_or_else(|| CmdError::Params(format!("no automation named {name}")))
    }

    /// The automation named `name` deleted. `keep_agent`: it's taken off its agent as one of
    /// its triggers (the agent's editor), and the agent stays.
    fn automation_delete(&mut self, name: &str, keep_agent: bool) -> Result<(), CmdError> {
        self.automation_named(name)?;
        let list = self.ai.assistant.automations.list().iter().filter(|a| a.name != name).cloned().collect();
        self.automations_put(list)?;
        // Deleted, so is what it was always allowed to do: one made later under its name starts with none.
        self.always_forget_automation(name);
        // And the agent made for it, once it has no other trigger: its chats are the Assistant's.
        if !keep_agent {
            self.agent_forgets_automation(name);
        }
        Ok(())
    }

    /// The automation named `name` turned on (for times from now on) or off.
    fn automation_turn(&mut self, name: &str, on: bool) -> Result<(), CmdError> {
        let a = self.automation_named(name)?;
        let now = self.clock.now;
        if on && a.off && a.when.passed(now) {
            return Err(CmdError::Disabled("its time has passed: change it to a time to come first".into()));
        }
        let list = self
            .ai
            .assistant
            .automations
            .list()
            .iter()
            .map(|a| match (a.name == name, on) {
                (true, true) => Automation { off: false, after: a.after.max(now), ..a.clone() },
                (true, false) => Automation { off: true, ..a.clone() },
                _ => a.clone(),
            })
            .collect();
        self.automations_put(list)
    }
}

/// The automations' commands: listed, saved, turned on or off, deleted, and run now.
pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("automation.list", "List the automations of MailCraft's AI", WHERE, |s, _| {
            s.automations_load();
            Ok(json!({"automations": s.ai.assistant.automations.list()}))
        }),
        CommandSpec::new("automation.save", "Keep an automation for MailCraft's AI", WHERE, save).params(
            r#"{"name": string, "job": string (what to do, in words, as you'd ask MailCraft's AI), "when"?: {"kind": "daily", "at"?: "08:00", "days"?: [0-6] (Monday 0; every day when not given)} or {"kind": "cron", "expr": string (cron's five fields: minute, hour, day of the month, month, day of the week, as "0 9 * * 1-5"; where the person is)} or {"kind": "once", "at": number (Unix seconds, still to come: it runs then and turns itself off)} or {"kind": "arrives", "query"?: string (as typed in the search box; all mail when not given), "account"?: string}, "runsIn"?: "new" (a chat of its own each run; when not given) or "standing" (its agent's standing conversation; not for one that runs as mail arrives), "onlyWhen"?: string (a search: a run on its schedule is skipped when it finds no mail that came to an Inbox since the last run), "off"?: bool, "was"?: string (the name of the one it changes; none: a new one), "agent"?: string (the agent it's a trigger of, by id from agent.list; the person's alone to say. None: the one it had, or a new agent of its name)}"#,
        ),
        CommandSpec::new("automation.turn", "Turn an automation on or off", WHERE, |s, v| {
            let name = p::req_str(v, "name")?.to_string();
            let on = p::bool(v, "on").ok_or_else(|| CmdError::Params("`on` (bool) is required".into()))?;
            s.automation_turn(&name, on)?;
            Ok(json!({"name": name, "on": on}))
        })
        .params(r#"{"name": string, "on": bool}"#),
        CommandSpec::new("automation.delete", "Delete an automation", WHERE, |s, v| {
            let name = p::req_str(v, "name")?.to_string();
            s.automation_delete(&name, p::bool(v, "keepAgent").unwrap_or(false))?;
            Ok(json!({"deleted": name}))
        })
        .params(r#"{"name": string, "keepAgent"?: bool (true: its agent stays, without this trigger; else an agent made for it goes with it)}"#),
        CommandSpec::new("automation.run", "Run an automation now", WHERE, |s, v| {
            let name = p::req_str(v, "name")?.to_string();
            let chat = s.automation_run(&name)?;
            Ok(json!({"chat": chat}))
        })
        .params(r#"{"name": string} (it runs in a chat of its own, given no mail; any change it calls for waits there for approval)"#),
    ]
}

fn save(s: &mut Session, v: &Value) -> CmdResult {
    let str_of = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let when = when_of(v.get("when"))?;
    let runs_in = match v.get("runsIn") {
        None | Some(Value::Null) => RunsIn::New,
        Some(Value::String(place)) if place == "new" => RunsIn::New,
        Some(Value::String(place)) if place == "standing" => RunsIn::Standing,
        Some(_) => return Err(CmdError::Params("`runsIn` is \"new\" or \"standing\"".into())),
    };
    let only_when = match v.get("onlyWhen") {
        None | Some(Value::Null) => None,
        Some(Value::String(query)) => Some(query.clone()),
        Some(_) => return Err(CmdError::Params("`onlyWhen` is a search, as typed in the search box".into())),
    };
    let a = Automation {
        name: str_of("name"),
        job: str_of("job"),
        when,
        off: p::bool(v, "off").unwrap_or(false),
        runs_in,
        only_when,
        ..Automation::default()
    };
    let was = v.get("was").and_then(Value::as_str).map(str::to_string);
    let agent = match v.get("agent") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) => Some(id.clone()),
        Some(_) => return Err(CmdError::Params("`agent` is an agent's id".into())),
    };
    let kept = s.automation_save(a, was.as_deref(), agent.as_deref())?;
    Ok(json!({"name": kept.name, "agent": kept.agent}))
}
