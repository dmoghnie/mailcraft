//! A trigger's dialog beyond a daily time (issue #220): a schedule typed as cron's five fields
//! is said back in plain words with its next three runs, or with which part can't be read; a
//! moment that comes once takes a day and a time, still to come; one that runs on the clock may
//! run in its agent's standing conversation, and only when a search finds mail. A run's
//! notification says what was missed while MailCraft was closed, and one kept as skipped says
//! why where its automation and its agent are listed.

use super::*;
use crate::Dialog;
use crate::dialogs::{AutomationForm, WhenKind};
use mailcraft_engine::model::dates;
use mailcraft_engine::{AutomationReport, AutomationWhen, ReportSaid, RunsIn};

/// A window tall enough for the whole dialog.
fn tall() {
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 1400.0)));
}

/// The trigger's dialog, opened on `form`.
fn open(ctx: &egui::Context, a: &mut MailApp, form: AutomationForm) {
    a.ui.dialog = Some(Dialog::Automation(Box::new(form)));
    settle(ctx, a);
}

/// The dialog's form, while it's open.
fn form(a: &mut MailApp) -> &mut AutomationForm {
    match a.ui.dialog.as_mut() {
        Some(Dialog::Automation(f)) => f,
        other => panic!("the trigger's dialog isn't open: {other:?}"),
    }
}

/// Whether the dialog's Save can be clicked.
fn save_is_on(ctx: &egui::Context, a: &mut MailApp) -> bool {
    named(ctx, a, size()).iter().any(|n| n.label.as_deref() == Some("Save") && !n.disabled)
}

/// The automation kept as `name`.
fn kept(a: &MailApp, name: &str) -> mailcraft_engine::Automation {
    a.session.ai.assistant.automations().iter().find(|x| x.name == name).cloned().unwrap_or_else(|| panic!("no automation {name}"))
}

/// Typed, a schedule is said back: "Every 2 hours on weekdays", then its next three runs on
/// the person's clock. One that can't be read says which part, in red, and can't be saved.
/// Saved, it's kept as typed, and listed by its plain words, in German too.
#[test]
fn a_schedule_typed_is_said_in_plain_words_with_its_next_three_runs() {
    let (mut a, ctx) = ready_agents("agents-trigger-schedule");
    tall();
    open(&ctx, &mut a, AutomationForm { name: "Two-hourly".into(), job: "What's new".into(), kind: WhenKind::Cron, ..AutomationForm::default() });
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "On a schedule") && has(&t, "Five parts, as cron writes them"), "{t:?}");
    assert!(!save_is_on(&ctx, &mut a), "no schedule yet");
    form(&mut a).cron = "0 */2 * * 1-5".into();
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Every 2 hours on weekdays"), "{t:?}");
    // The tests' clock is Wednesday 14 October 2026, noon.
    assert!(has(&t, "Next: Wed Oct 14 14:00, 16:00, 18:00"), "{t:?}");
    assert!(save_is_on(&ctx, &mut a));
    form(&mut a).cron = "0 24 * * 1-5".into();
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "The hour is from 0 to 23") && !has(&t, "Next: "), "{t:?}");
    assert!(!save_is_on(&ctx, &mut a), "one that can't be read isn't saved");
    // In German, the words and the days' names are German.
    form(&mut a).cron = "30 8 * * 1,3".into();
    a.ui.language = "de".into();
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    a.ui.language = "en".into();
    settle(&ctx, &mut a);
    assert!(has(&t, "Um 08:30, jeweils Mo, Mi"), "{t:?}");
    form(&mut a).cron = " 0 */2 * * 1-5 ".into();
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Save");
    settle(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    assert_eq!(kept(&a, "Two-hourly").when, AutomationWhen::Cron { expr: "0 */2 * * 1-5".into() });
    // Its agent's box says when it runs next, and its row how it's scheduled.
    expanded(&ctx, &mut a, "Two-hourly");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Every 2 hours on weekdays") && has(&t, "Next run Wed Oct 14 14:00"), "{t:?}");
    // Changed, the dialog opens on what was kept.
    let again = AutomationForm::of(&kept(&a, "Two-hourly"));
    assert_eq!((again.kind, again.cron.as_str()), (WhenKind::Cron, "0 */2 * * 1-5"));
}

/// The box of agent `name` expanded on the board.
fn expanded(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    open_view(ctx, a);
    pick(ctx, a, &format!("{name}, "));
    settle(ctx, a);
}

/// Once: a day and a time, still to come. What doesn't read, and a moment that passed, are
/// said under the boxes and not saved. Saved, it's kept as that moment on the person's clock,
/// listed as "Once" with it, and opened again its boxes say it.
#[test]
fn a_one_time_trigger_takes_a_day_and_a_time_to_come() {
    let (mut a, ctx) = ready_agents("agents-trigger-once");
    tall();
    open(
        &ctx,
        &mut a,
        AutomationForm { name: "Call the printer".into(), job: "Remind me".into(), kind: WhenKind::Once, ..AutomationForm::default() },
    );
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Once") && !save_is_on(&ctx, &mut a), "no moment yet");
    let today = a.session.clock.local_day(a.session.clock.now);
    (form(&mut a).once_day, form(&mut a).once_time) = (dates::day_string(today + 1), "half past nine".into());
    settle(&ctx, &mut a);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Give it a day and a time") && !save_is_on(&ctx, &mut a));
    (form(&mut a).once_day, form(&mut a).once_time) = (dates::day_string(today - 1), "09:30".into());
    settle(&ctx, &mut a);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "That time has passed: give it one to come") && !save_is_on(&ctx, &mut a));
    form(&mut a).once_day = dates::day_string(today + 1);
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(!has(&t, "That time has passed") && !has(&t, "Give it a day"), "{t:?}");
    click_named(&ctx, &mut a, "Save");
    settle(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let at = a.session.clock.midnight(today + 1) + 9 * 3600 + 30 * 60;
    let once = kept(&a, "Call the printer");
    assert_eq!(once.when, AutomationWhen::Once { at });
    assert_eq!(crate::backstage::when_said(&a.session, &once.when), "Once, Thu Oct 15 09:30");
    // Opened again, its two boxes say the moment.
    open(&ctx, &mut a, AutomationForm::of(&once));
    let shown = form(&mut a).clone();
    assert_eq!((shown.once_day.as_str(), shown.once_time.as_str()), (dates::day_string(today + 1).as_str(), "09:30"));
    assert!(save_is_on(&ctx, &mut a));
}

/// One that runs on the clock chooses where it runs and may have a check; one that runs as
/// mail arrives has neither. Saved, both are kept.
#[test]
fn a_trigger_on_the_clock_may_run_in_the_standing_conversation_and_only_when_mail_came() {
    let (mut a, ctx) = ready_agents("agents-trigger-standing");
    tall();
    open(&ctx, &mut a, AutomationForm { name: "Invoices in".into(), job: "List the new invoices".into(), ..AutomationForm::default() });
    let t = drawn_strings(&ctx, &mut a, size());
    for said in ["Runs in", "A new conversation", "Its standing conversation", "Only when this search finds mail"] {
        assert!(has(&t, said), "{said}: {t:?}");
    }
    form(&mut a).kind = WhenKind::Arrives;
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(!has(&t, "Runs in") && !has(&t, "Only when this search finds mail"), "mail that arrives starts a chat of its own: {t:?}");
    form(&mut a).kind = WhenKind::Daily;
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Its standing conversation");
    settle(&ctx, &mut a);
    assert!(form(&mut a).standing, "picked");
    form(&mut a).only_when = " subject:invoice ".into();
    click_named(&ctx, &mut a, "Save");
    settle(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let kept = kept(&a, "Invoices in");
    assert_eq!((kept.runs_in, kept.only_when.as_deref()), (RunsIn::Standing, Some("subject:invoice")));
    let again = AutomationForm::of(&kept);
    assert_eq!((again.standing, again.only_when.as_str()), (true, "subject:invoice"));
}

/// Services that keep the notifications shown: each one's title and text.
#[derive(Default, Clone)]
struct Shown(std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>);

impl crate::Services for Shown {
    stub_services!();
    fn notify_about(&mut self, title: &str, body: &str, _opens: Option<mailcraft_engine::model::MessageKey>, _sound: bool) {
        self.0.lock().unwrap().push((title.to_string(), body.to_string()));
    }
}

/// A run that stood for times missed says how many before what it answered; a one-time run
/// that began late says when it was for; one that missed nothing says only what it answered.
#[test]
fn a_runs_notification_says_what_was_missed_while_mailcraft_was_closed() {
    let (mut a, ctx) = ready_agents("agents-trigger-missed");
    let shown = Shown::default();
    a.services = Box::new(shown.clone());
    let report = |missed: u32, late_for: Option<i64>| AutomationReport {
        name: "Hourly".into(),
        chat: None,
        said: ReportSaid::Answered("Nothing new.".into()),
        made: 0,
        waiting: 0,
        proposals: Vec::new(),
        missed,
        late_for,
    };
    let now = a.session.clock.now;
    for r in [report(0, None), report(1, None), report(4, None), report(0, Some(now - 86_400))] {
        a.notify_automation(&ctx, &r);
    }
    let bodies: Vec<String> = shown.0.lock().unwrap().iter().map(|(_, body)| body.clone()).collect();
    assert_eq!(
        bodies,
        [
            "Nothing new.",
            "1 run was missed while MailCraft was closed\nNothing new.",
            "4 runs were missed while MailCraft was closed\nNothing new.",
            "It was for Tue Oct 13 12:00\nNothing new.",
        ]
    );
}

/// A schedule's time more than a day old when MailCraft starts is kept as skipped: AI
/// settings say so with why, and its agent's box says its last was skipped.
#[test]
fn a_run_kept_as_skipped_says_why() {
    let (mut a, ctx) = ready_agents("agents-trigger-skipped");
    tall();
    // Mondays at nine; the tests' clock is a Wednesday. A week on, Monday's is two days old.
    a.run("automation.save", json!({"name": "Mondays", "job": "Plan the week", "when": {"kind": "cron", "expr": "0 9 * * 1"}}));
    let later = a.session.clock.now + 7 * 86_400;
    a.services = Box::new(crate::NullServices(later));
    a.session.set_clock(later, 0);
    settle(&ctx, &mut a);
    assert!(kept(&a, "Mondays").last.is_some_and(|run| run.chat.is_none() && run.missed == 1), "kept as skipped");
    expanded(&ctx, &mut a, "Mondays");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Last: skipped · "), "{t:?}");
    a.run("ui.aiSettings", json!({"section": "automations"}));
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(
        t.iter().any(|x| x.contains("Skipped ") && x.contains(": MailCraft was closed at its time · 1 run was missed while MailCraft was closed")),
        "{t:?}"
    );
    assert!(has(&t, "At 09:00 on Mon"), "{t:?}");
}
