//! Add or change an automation of MailCraft's AI (AI settings), or a trigger of an agent (its
//! editor): its name, the job in the person's words, and when it runs: each day at a time on
//! the days chosen, on a schedule written as cron's five fields (said back in plain words,
//! with its next three runs, as it's typed), once at a moment, or as mail a search matches
//! arrives in an Inbox. One that runs on the clock may run in its agent's standing
//! conversation, and only when a search finds new mail. Saved through `automation.save`, which
//! checks it.

use crate::menus::Choices as _;
use mailcraft_engine::model::dates;
use mailcraft_engine::model::dates::cron::{CRON_MOST, Cron};
use mailcraft_engine::{Automation, AutomationWhen, RunsIn};
use serde_json::Value;

use super::*;

/// The minutes between the times offered.
const TIME_STEP: usize = 15;
/// The minutes in a day.
const DAY_MINUTES: u16 = 24 * 60;
/// Every day of the week, Monday the lowest bit.
const EVERY_DAY: u8 = 0x7f;
/// A Monday (5 January 1970), for the days' names.
pub(crate) const A_MONDAY: i64 = 4;
/// How many of a schedule's next runs are said under it.
const NEXT_RUNS: usize = 3;
/// How far its choices' own controls are set in under each.
const INSET: f32 = 24.0;

/// When the automation in the dialog runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhenKind {
    /// Each day at a time.
    Daily,
    /// On a schedule, as cron's five fields.
    Cron,
    /// Once, at a moment.
    Once,
    /// As mail arrives.
    Arrives,
}

/// What the dialog holds while it's open.
#[derive(Clone, Debug)]
pub struct AutomationForm {
    /// The name it had; none for a new one.
    pub was: Option<String>,
    pub name: String,
    pub job: String,
    pub kind: WhenKind,
    /// Its time, in minutes after midnight, and its days (Monday the lowest bit).
    pub at: u16,
    pub days: u8,
    /// Its schedule, as typed: cron's five fields.
    pub cron: String,
    /// The moment one that runs once was kept with: written into the two boxes below the
    /// first time the dialog is drawn, on the person's clock.
    pub once: Option<i64>,
    /// The day it runs once on (`YYYY-MM-DD`, else as typed) and the time, as typed.
    pub once_day: String,
    pub once_time: String,
    /// It runs in its agent's standing conversation, not a chat of its own each time.
    pub standing: bool,
    /// The search that must find new mail for a run on the clock to begin; empty: none.
    pub only_when: String,
    /// The search the mail arriving matches, and the account it's of (none: any).
    pub query: String,
    pub account: Option<String>,
    /// Kept turned off.
    pub off: bool,
    /// The agent it's a trigger of, by id, where it's made or changed from that agent's editor;
    /// none (AI settings): the one it had, or, new, an agent of its own name.
    pub agent: Option<String>,
    pub error: Option<String>,
}

impl Default for AutomationForm {
    fn default() -> Self {
        AutomationForm {
            was: None,
            name: String::new(),
            job: String::new(),
            kind: WhenKind::Daily,
            at: 8 * 60,
            days: EVERY_DAY,
            cron: String::new(),
            once: None,
            once_day: String::new(),
            once_time: String::new(),
            standing: false,
            only_when: String::new(),
            query: String::new(),
            account: None,
            off: false,
            agent: None,
            error: None,
        }
    }
}

impl AutomationForm {
    /// An automation kept, to change.
    pub fn of(a: &Automation) -> AutomationForm {
        let base = AutomationForm {
            was: Some(a.name.clone()),
            name: a.name.clone(),
            job: a.job.clone(),
            off: a.off,
            standing: a.runs_in == RunsIn::Standing,
            only_when: a.only_when.clone().unwrap_or_default(),
            ..AutomationForm::default()
        };
        match &a.when {
            AutomationWhen::Daily { at, days } => AutomationForm { at: *at, days: *days, ..base },
            AutomationWhen::Cron { expr } => AutomationForm { kind: WhenKind::Cron, cron: expr.clone(), ..base },
            AutomationWhen::Once { at } => AutomationForm { kind: WhenKind::Once, once: Some(*at), ..base },
            AutomationWhen::Arrives { query, account } => {
                AutomationForm { kind: WhenKind::Arrives, query: query.clone(), account: account.clone(), ..base }
            }
        }
    }

    /// The moment the two boxes of one that runs once say, on `clock`: none while they don't
    /// read as a day and a time.
    pub(crate) fn once_at(&self, clock: &dates::Clock) -> Option<i64> {
        let day = dates::read_day(&self.once_day, dates::DateOrder::Iso)?;
        let (hour, minute) = crate::i18n::read_time(&self.once_time)?;
        Some(clock.utc(day.saturating_mul(86_400).saturating_add(i64::from(hour) * 3600).saturating_add(i64::from(minute) * 60)))
    }

    /// Whether it can be saved as it is: named, with a job, and a time it can run at (one
    /// that runs once, a moment still to come unless it's kept turned off).
    fn ready(&self, clock: &dates::Clock) -> bool {
        let timed = match self.kind {
            WhenKind::Daily => self.days & EVERY_DAY != 0,
            WhenKind::Cron => Cron::parse(&self.cron).is_ok(),
            WhenKind::Once => self.once_at(clock).is_some_and(|at| self.off || at > clock.now),
            WhenKind::Arrives => true,
        };
        !self.name.trim().is_empty() && !self.job.trim().is_empty() && timed
    }

    /// `automation.save`'s params, its moment read on `clock`.
    pub(crate) fn params(&self, clock: &dates::Clock) -> Value {
        let when = match self.kind {
            WhenKind::Daily => json!({"kind": "daily", "at": self.at, "days": self.days}),
            WhenKind::Cron => json!({"kind": "cron", "expr": self.cron.trim()}),
            WhenKind::Once => json!({"kind": "once", "at": self.once_at(clock)}),
            WhenKind::Arrives => {
                let mut w = json!({"kind": "arrives", "query": self.query.trim()});
                if let Some(a) = &self.account {
                    w["account"] = json!(a);
                }
                w
            }
        };
        let mut p = json!({"name": self.name.trim(), "job": self.job.trim(), "when": when, "off": self.off});
        if self.kind != WhenKind::Arrives {
            p["runsIn"] = json!(if self.standing { "standing" } else { "new" });
            p["onlyWhen"] = json!(self.only_when.trim());
        }
        if let Some(was) = &self.was {
            p["was"] = json!(was);
        }
        if let Some(agent) = &self.agent {
            p["agent"] = json!(agent);
        }
        p
    }
}

/// A time of day as the person reads times.
pub(crate) fn time_shown(s: &Session, minutes: u16) -> String {
    crate::i18n::time_box(u32::from(minutes / 60 % 24), u32::from(minutes % 60), s.clock.style)
}

/// `times` as moments said one after another: each with its day, but one on the day of the one
/// before it, which says its time alone ("Tue Dec 22 09:00, 11:00, 13:00").
pub(crate) fn times_said(s: &Session, times: &[i64]) -> String {
    let mut said: Vec<String> = Vec::new();
    let mut day = None;
    for at in times {
        let its_day = s.clock.local_day(*at);
        let whole = if day == Some(its_day) { dates::hm(*at, &s.clock) } else { dates::when_text(*at, &s.clock) };
        said.push(crate::i18n::date(&whole));
        day = Some(its_day);
    }
    said.join(", ")
}

/// A schedule's box, and under it what it reads as in plain words with its next runs, or why
/// it can't be read.
fn schedule(ui: &mut Ui, f: &mut AutomationForm, s: &Session, t: &Tokens, w: f32) {
    let on = f.kind == WhenKind::Cron;
    let inset = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
        ui.horizontal(|ui| {
            ui.add_space(INSET);
            add(ui);
        });
    };
    inset(ui, &mut |ui| {
        let r = ui.add(crate::widgets::line_edit(&mut f.cron).hint_text("0 9 * * 1-5").char_limit(CRON_MOST).desired_width(w - INSET - 8.0));
        widgets::named(ui, &r, tl!("On a schedule"), on, None);
    });
    let small = |ui: &mut Ui, text: &str, color: egui::Color32| {
        ui.add(egui::Label::new(RichText::new(text).color(color).small()).wrap());
    };
    if f.cron.trim().is_empty() {
        inset(ui, &mut |ui| small(ui, tl!("Five parts, as cron writes them: minute, hour, day of the month, month, day of the week"), t.faint));
        return;
    }
    match Cron::parse(&f.cron) {
        Ok(cron) => {
            let reads = crate::i18n::phrase(&cron.reading(s.clock.style));
            let next = cron.next_runs(s.clock.now, s.clock.local_zone(), NEXT_RUNS);
            inset(ui, &mut |ui| small(ui, &reads, t.dim));
            if !next.is_empty() {
                inset(ui, &mut |ui| small(ui, &tf!("Next: {times}", times = times_said(s, &next)), t.faint));
            }
        }
        Err(e) => inset(ui, &mut |ui| small(ui, &crate::i18n::phrase(&e.said()), t.danger)),
    }
}

/// The day and the time one that runs once runs at, and under them why it can't be kept so.
fn once(ui: &mut Ui, f: &mut AutomationForm, s: &Session, t: &Tokens) {
    // Kept with a moment: said in the boxes the first time they're drawn.
    if let Some(at) = f.once.take() {
        let c = dates::civil(at, &s.clock);
        f.once_day = dates::day_string(s.clock.local_day(at));
        f.once_time = crate::i18n::time_box(c.hour, c.minute, s.clock.style);
    }
    ui.horizontal(|ui| {
        ui.add_space(INSET);
        crate::pim_dialogs::date_field(ui, t, "automation-once", &mut f.once_day, s.clock.style.order, None);
        let r = crate::pim_dialogs::time_field_hinted(ui, &mut f.once_time, (9, 0), s.clock.style);
        widgets::named(ui, &r, tl!("Time"), f.kind == WhenKind::Once, None);
    });
    if f.kind != WhenKind::Once || (f.once_day.trim().is_empty() && f.once_time.trim().is_empty()) {
        return;
    }
    let wrong = match f.once_at(&s.clock) {
        None => Some(tl!("Give it a day and a time")),
        Some(at) if at <= s.clock.now && !f.off => Some(tl!("That time has passed: give it one to come")),
        Some(_) => None,
    };
    if let Some(wrong) = wrong {
        ui.horizontal(|ui| {
            ui.add_space(INSET);
            ui.add(egui::Label::new(RichText::new(wrong).color(t.danger).small()).wrap());
        });
    }
}

pub(crate) fn draw(ui: &mut Ui, f: &mut AutomationForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(560.0);
    title(
        ui,
        t,
        match (f.agent.is_some(), f.was.is_some()) {
            (true, true) => "Change a trigger",
            (true, false) => "Add a trigger",
            (false, true) => "Change an automation",
            (false, false) => "Add an automation",
        },
    );
    let w = ui.available_width();
    let field = |ui: &mut Ui, label: &str| {
        ui.add_space(6.0);
        ui.label(RichText::new(label).color(t.text));
    };
    let note = |ui: &mut Ui, text: &str| {
        ui.add(egui::Label::new(RichText::new(text).color(t.faint).small()).wrap());
    };
    field(ui, tl!("Name"));
    ui.add(crate::widgets::line_edit(&mut f.name).desired_width(w));
    field(ui, tl!("What to do"));
    ui.add(crate::widgets::text_area(&mut f.job).desired_rows(4).desired_width(w));
    note(ui, tl!("In your words, as you'd ask MailCraft's AI. It works with its tools, and a change it calls for waits for your approval"));
    field(ui, tl!("When"));
    ui.radio_value(&mut f.kind, WhenKind::Daily, tl!("Each day at"));
    let daily = f.kind == WhenKind::Daily;
    ui.horizontal(|ui| {
        ui.add_space(INSET);
        ui.add_enabled_ui(daily, |ui| {
            let r = egui::ComboBox::from_id_salt("automation-at").selected_text(time_shown(s, f.at)).width(96.0).show_choices(ui, |ui| {
                for m in (0..DAY_MINUTES).step_by(TIME_STEP) {
                    ui.selectable_value(&mut f.at, m, time_shown(s, m));
                }
            });
            widgets::named(ui, &r.response, tl!("Each day at"), daily, None);
            ui.spacing_mut().item_spacing.x = 2.0;
            for d in 0..7u8 {
                let bit = 1u8 << d;
                let day = A_MONDAY + i64::from(d);
                let r = ui.selectable_label(f.days & bit != 0, tl!(dates::weekday_short(day))).on_hover_text(tl!(dates::weekday_long(day)));
                if r.clicked() {
                    f.days ^= bit;
                }
            }
        });
    });
    ui.radio_value(&mut f.kind, WhenKind::Cron, tl!("On a schedule"));
    ui.add_enabled_ui(f.kind == WhenKind::Cron, |ui| schedule(ui, f, s, t, w));
    ui.radio_value(&mut f.kind, WhenKind::Once, tl!("Once"));
    ui.add_enabled_ui(f.kind == WhenKind::Once, |ui| once(ui, f, s, t));
    ui.radio_value(&mut f.kind, WhenKind::Arrives, tl!("As mail arrives in the Inbox"));
    let arrives = f.kind == WhenKind::Arrives;
    ui.add_enabled_ui(arrives, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(INSET);
            ui.label(tl!("Matching"));
            let r = ui.add(crate::widgets::line_edit(&mut f.query).hint_text("subject:invoice").desired_width(w - 120.0));
            widgets::named(ui, &r, tl!("Matching"), arrives, None);
        });
        ui.horizontal(|ui| {
            ui.add_space(INSET);
            note(ui, tl!("As typed in the search box. Nothing: all the mail the Inbox's rules leave there"));
        });
        if s.accounts.len() > 1 {
            ui.horizontal(|ui| {
                ui.add_space(INSET);
                ui.label(tl!("Account"));
                let shown = f.account.as_ref().and_then(|id| s.accounts.iter().find(|a| a.config.id == *id)).map(|a| a.config.name.clone());
                let r = egui::ComboBox::from_id_salt("automation-account")
                    .selected_text(shown.unwrap_or_else(|| tl!("Any account").to_string()))
                    .show_choices(ui, |ui| {
                        ui.selectable_value(&mut f.account, None, tl!("Any account"));
                        for a in &s.accounts {
                            ui.selectable_value(&mut f.account, Some(a.config.id.clone()), &a.config.name);
                        }
                    });
                widgets::named(ui, &r.response, tl!("Account"), arrives, None);
            });
        }
    });
    // On the clock, it may run in its agent's standing conversation, and only when there's
    // new mail for it: mail that arrives is its own check, and starts a chat of its own.
    if !arrives {
        field(ui, tl!("Runs in"));
        let places = [tl!("A new conversation"), tl!("Its standing conversation")];
        if let Some(i) = widgets::segmented(ui, t, "automation-runs-in", &places, usize::from(f.standing)) {
            f.standing = i == 1;
        }
        field(ui, tl!("Only when this search finds mail"));
        let r = ui.add(crate::widgets::line_edit(&mut f.only_when).hint_text("subject:invoice").desired_width(w));
        widgets::named(ui, &r, tl!("Only when this search finds mail"), true, None);
        note(ui, tl!("As typed in the search box, over the mail that came since it last ran. Nothing: it always runs"));
    }
    let mut on = !f.off;
    ui.add_space(6.0);
    ui.checkbox(&mut on, tl!("On: it runs by itself"));
    f.off = !on;
    if let Some(e) = &f.error {
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger)).wrap());
    }
    let ready = f.ready(&s.clock);
    let (ok, cancel) = buttons(ui, t, "Save", ready);
    if ok && ready {
        f.error = None;
        acts.push(Action::Submit("automation.save", f.params(&s.clock)));
    }
    !cancel
}
