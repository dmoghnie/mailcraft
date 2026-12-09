//! Automations run while MailCraft is open with its window put away (fork issue 46): eframe runs
//! only `logic` while the window is minimized, covered or hidden, so an automation due by the
//! clock starts from there, its "{name} ran" notification is sent from there, and each pass asks
//! to be woken again, or nothing would run the next one.
use super::*;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The desktop: its clock, moved by the test, and the notifications it was asked to show.
#[derive(Clone, Default)]
struct Desktop {
    now: Arc<AtomicI64>,
    told: Arc<Mutex<Vec<(String, String)>>>,
}

impl crate::Services for Desktop {
    stub_services!(pick_files, save_path, open_path);
    fn clock(&self) -> (i64, i32) {
        (self.now.load(Ordering::SeqCst), 0)
    }
    fn notify_about(&mut self, title: &str, body: &str, _opens: Option<MessageKey>, _sound: bool) {
        self.told.lock().unwrap().push((title.to_string(), body.to_string()));
    }
}

/// The longest a pass may leave MailCraft asleep: a drawn window asks for its next frame at
/// most this far on.
const WOKEN_WITHIN: Duration = Duration::from_secs(20);

/// A pass of `logic` alone, the window as `(minimized, occluded)` says: the soonest it asked to be
/// woken again, if it asked.
fn logic_alone(ctx: &egui::Context, a: &mut MailApp, t: f64, window: (Option<bool>, Option<bool>)) -> Option<Duration> {
    let asked: Arc<Mutex<Vec<Duration>>> = Arc::default();
    ctx.set_request_repaint_callback({
        let asked = asked.clone();
        move |info| asked.lock().unwrap().push(info.delay)
    });
    let mut input = RawInput { time: Some(t), ..Default::default() };
    let v = input.viewports.entry(egui::ViewportId::ROOT).or_default();
    (v.minimized, v.occluded) = window;
    let _ = ctx.run_logic(&input, |ctx| a.logic(ctx));
    ctx.set_request_repaint_callback(|_| {});
    asked.lock().unwrap().iter().min().copied()
}

#[test]
fn a_scheduled_automation_runs_and_is_told_of_with_the_window_put_away() {
    // The day after the sample's, so its times are ahead of the clock the app started at.
    let day = NOW.div_euclid(86_400) * 86_400 + 86_400;
    for (n, (name, window)) in [
        ("minimized", (Some(true), Some(false))),
        ("covered by another app's window", (Some(false), Some(true))),
        // Hidden without the system saying so: a Wayland compositor withholding frames from a
        // window it doesn't show, where eframe runs `logic` alone once a frame is overdue.
        ("hidden, the system saying nothing", (Some(false), None)),
    ]
    .into_iter()
    .enumerate()
    {
        let (mut a, ctx) = ready(&format!("automation-while-hidden-{n}"));
        let desktop = Desktop::default();
        desktop.now.store(day + 7 * 3600, Ordering::SeqCst);
        a.services = Box::new(desktop.clone());
        a.session.set_clock(day + 7 * 3600, 0);
        a.session.run("automation.save", &json!({"name": "Morning check", "job": "Review tasks", "when": {"kind": "daily", "at": "08:00"}})).unwrap();
        let mut t = 100.0;
        // Put away an hour before its time: nothing runs, and MailCraft asks to be woken again,
        // pass after pass (only passes of `logic` come while the window is put away).
        for _ in 0..3 {
            t += 1.0;
            let woken = logic_alone(&ctx, &mut a, t, window);
            assert!(woken.is_some_and(|d| d <= WOKEN_WITHIN), "{name}: asks to be woken again, {woken:?}");
        }
        assert!(a.session.ai.assistant.heads().all(|h| h.title != "Morning check"), "{name}: not yet");

        // Its time comes: it starts, from `logic` alone.
        desktop.now.store(day + 8 * 3600 + 30, Ordering::SeqCst);
        t += 1.0;
        let woken = logic_alone(&ctx, &mut a, t, window);
        assert!(woken.is_some_and(|d| d <= WOKEN_WITHIN), "{name}: asks to be woken while it runs, {woken:?}");
        let chat = a.session.ai.assistant.heads().find(|h| h.title == "Morning check").map(|h| h.id.clone());
        let chat = chat.unwrap_or_else(|| panic!("{name}: the automation started"));
        assert!(desktop.told.lock().unwrap().is_empty(), "{name}: nothing told before it ends");

        // The model answers; the next passes tell of the run, once.
        answers(&mut a, &chat, "Nothing needs you this morning.", &[]);
        for _ in 0..2 {
            t += 1.0;
            let woken = logic_alone(&ctx, &mut a, t, window);
            assert!(woken.is_some_and(|d| d <= WOKEN_WITHIN), "{name}: still asks to be woken, {woken:?}");
        }
        let told = [("Morning check ran".to_string(), "Nothing needs you this morning.".to_string())];
        assert_eq!(*desktop.told.lock().unwrap(), told, "{name}: told once");
    }
}
