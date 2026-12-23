//! Options' Automations card: the jobs MailCraft's AI does by itself, once there's a model,
//! each with when it runs and how its last run went (one skipped, with why; how many of its
//! times were missed before one that ran); each turned on or off, changed, run now, its chat
//! opened, or deleted; and one added.

use super::*;
use crate::dialogs::{AutomationForm, time_shown};
use mailcraft_engine::model::dates;
use mailcraft_engine::model::dates::cron::Cron;
use mailcraft_engine::{Automation, AutomationRun, AutomationWhen, RunEnd, RunSkip};

/// Every day of the week, Monday the lowest bit.
const EVERY_DAY: u8 = 0x7f;

pub(super) fn automations(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if s.prefs.ai.profiles.is_empty() && s.ai.assistant.automations().is_empty() {
        return;
    }
    let about = tl!(
        "Jobs MailCraft's AI does by itself: each day at a time, or as mail arrives. Each runs in a chat of its own, where a change it calls for waits for your approval"
    );
    let list = s.ai.assistant.automations();
    card(ui, t, tl!("Automations"), Some(about), |ui| {
        for (i, a) in list.iter().enumerate() {
            automation(s, t, ui, i == 0, a, acts);
        }
        setting(ui, t, list.is_empty(), tl!("Add an automation"), Some(tl!("A job in your words, and when it's done")), |ui| {
            if ai::button(ui, tl!("Automations"), tl!("Add…"), true).clicked() {
                acts.push(Action::Dialog(Dialog::Automation(Box::default())));
            }
        });
    });
}

/// When an automation runs, said.
pub(crate) fn when_said(s: &Session, when: &AutomationWhen) -> String {
    match when {
        AutomationWhen::Daily { at, days } if days & EVERY_DAY == EVERY_DAY => tf!("Each day at {time}", time = time_shown(s, *at)),
        AutomationWhen::Daily { at, days } => {
            let names: Vec<&str> =
                (0..7u8).filter(|d| days & (1 << d) != 0).map(|d| tl!(dates::weekday_short(crate::dialogs::A_MONDAY + i64::from(d)))).collect();
            tf!("At {time} on {days}", time = time_shown(s, *at), days = names.join(", "))
        }
        AutomationWhen::Arrives { query, .. } if query.is_empty() => tl!("As mail arrives in the Inbox").to_string(),
        AutomationWhen::Arrives { query, .. } => tf!("As mail matching {query} arrives in the Inbox", query = query),
        // In plain words; one kept that no longer reads, as it's written.
        AutomationWhen::Cron { expr } => Cron::parse(expr).map_or_else(|_| expr.clone(), |cron| crate::i18n::phrase(&cron.reading(s.clock.style))),
        AutomationWhen::Once { at } => tf!("Once, {when}", when = crate::i18n::date(&dates::when_text(*at, &s.clock))),
    }
}

/// How many of a schedule's times came unrun before the run that stood for them.
pub(crate) fn missed_said(missed: u32) -> String {
    match missed {
        1 => tl!("1 run was missed while MailCraft was closed").to_string(),
        n => tf!("{n} runs were missed while MailCraft was closed", n = crate::i18n::number(u64::from(n))),
    }
}

/// A run as its history says it: when it was for, and where it didn't run or couldn't, why;
/// with how many of its times were missed before it.
fn run_said(s: &Session, r: &AutomationRun) -> String {
    let when = crate::i18n::date(&dates::list_time(r.scheduled_for.unwrap_or(r.at), &s.clock));
    let said = match (&r.ended, &r.error) {
        (Some(RunEnd::Skipped { why: RunSkip::Waiting { .. } }), _) => {
            tf!("Skipped {when}: its conversation waited for your decision", when = when)
        }
        (Some(RunEnd::Skipped { why: RunSkip::NothingMatched }), _) => tf!("Skipped {when}: no new mail matched its search", when = when),
        (Some(RunEnd::Skipped { why: RunSkip::TooLate }), _) => tf!("Skipped {when}: MailCraft was closed at its time", when = when),
        (_, Some(why)) => tf!("Couldn't run {when}: {why}", when = when, why = why),
        _ => when,
    };
    if r.missed == 0 { said } else { format!("{said} · {}", missed_said(r.missed)) }
}

/// An automation: its name, when it runs and how its last run went; its buttons, and the
/// switch that turns it on.
fn automation(s: &Session, t: &Tokens, ui: &mut Ui, first: bool, a: &Automation, acts: &mut Vec<Action>) {
    let mut lines = vec![when_said(s, &a.when)];
    if let Some(r) = &a.last {
        let when = crate::i18n::date(&dates::list_time(r.at, &s.clock));
        lines.push(match (&r.chat, &r.error, &r.ended) {
            (_, _, Some(RunEnd::Skipped { .. })) => run_said(s, r),
            (None, Some(why), _) => tf!("Couldn't run {when}: {why}", when = when, why = why),
            _ => tf!("Last ran {when}", when = when),
        });
    }
    // What it may change without asking (AI settings › Always allowed).
    lines.extend(ai::allowed_of_automation(s, &a.name));
    let about = lines.join("\n");
    setting(ui, t, first, &a.name, Some(&about), |ui| {
        if ai::button(ui, &a.name, tl!("Delete"), true).clicked() {
            acts.push(Action::Run("automation.delete", json!({"name": a.name})));
        }
        if ai::button(ui, &a.name, tl!("Change…"), true).clicked() {
            acts.push(Action::Dialog(Dialog::Automation(Box::new(AutomationForm::of(a)))));
        }
        if let Some(chat) = a.last.as_ref().and_then(|r| r.chat.as_ref())
            && ai::button(ui, &a.name, tl!("Open its chat"), true).clicked()
        {
            acts.push(Action::OpenChat(chat.clone()));
        }
        if ai::button(ui, &a.name, tl!("Run now"), true).clicked() {
            acts.push(Action::Run("automation.run", json!({"name": a.name})));
        }
        let mut on = !a.off;
        if widgets::switch(ui, t, &mut on, &a.name).changed() {
            acts.push(Action::Run("automation.turn", json!({"name": a.name, "on": on})));
        }
    });
    if !a.history.is_empty() {
        ui.push_id(("automation-history", &a.name), |ui| {
            ui.collapsing(tl!("Activity history"), |ui| {
                const PER_PAGE: usize = 8;
                let id = ui.make_persistent_id("page");
                let last = a.history.len().saturating_sub(1) / PER_PAGE;
                let mut page = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or_default().min(last);
                if last > 0 {
                    ui.horizontal(|ui| {
                        if ui.add_enabled(page > 0, egui::Button::new(tl!("Previous"))).clicked() {
                            page = page.saturating_sub(1);
                        }
                        ui.label(format!("{} / {}", page + 1, last + 1));
                        if ui.add_enabled(page < last, egui::Button::new(tl!("Next"))).clicked() {
                            page += 1;
                        }
                    });
                }
                ui.data_mut(|d| d.insert_temp(id, page));
                for r in a.history.iter().skip(page * PER_PAGE).take(PER_PAGE) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(run_said(s, r));
                        if let Some(chat) = &r.chat
                            && ui.button(tl!("Open its chat")).clicked()
                        {
                            acts.push(Action::OpenChat(chat.clone()));
                        }
                    });
                }
            });
        });
    }
}
