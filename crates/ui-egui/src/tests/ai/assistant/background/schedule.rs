//! A daily automation's run beside a foreground chat: its row in the Conversations switcher says
//! how it stands as it goes, and switching away and back by that row brings back its page, its
//! draft and the change waiting for approval (fork issue 121).
use super::*;
use egui::accesskit::Role;

const SECONDS_A_DAY: i64 = 86_400;
/// When the automation runs: eight in the morning, in seconds after midnight.
const EIGHT_AM: i64 = 8 * 3600;

/// The window's clock, and so the session's at each frame, at `now`.
fn at(app: &mut MailApp, now: i64) {
    app.services = Box::new(crate::NullServices(now));
    app.session.set_clock(now, 0);
}

/// Open the Conversations switcher and pick the row it names `row`.
fn pick(ctx: &egui::Context, app: &mut MailApp, row: &str) {
    click_named(ctx, app, "Conversations");
    let shown = texts(ctx, app);
    assert!(has(&shown, row), "no row {row} in {shown:?}");
    click_named(ctx, app, row);
}

/// Whether the chat's browser page is what the pane shows.
fn page_shown(ctx: &egui::Context, app: &mut MailApp) -> bool {
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    named(ctx, app, size).iter().any(|n| n.role == Role::Button && n.name() == Some("Refresh"))
}

#[test]
fn a_scheduled_run_keeps_its_page_draft_and_approval_across_a_switch_and_says_how_it_stands() {
    let (mut app, ctx) = ready("assistant-scheduled-run-switch");
    app.run("ai.scriptWeb", json!({"on":true}));
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef"}));
    app.run("assistant.pane", json!({"on":true}));
    app.run("assistant.send", json!({"text":"Foreground session"}));
    let foreground = app.ui.assistant.chat.clone().unwrap();
    answers(&mut app, &foreground, "Ready", &[]);

    // A daily automation fires at eight while the foreground chat is open.
    let day = NOW.div_euclid(SECONDS_A_DAY) * SECONDS_A_DAY;
    at(&mut app, day + 7 * 3600);
    app.session.run("automation.save", &json!({"name":"Morning check","job":"Review tasks","when":{"kind":"daily","at":"08:00"}})).unwrap();
    at(&mut app, day + EIGHT_AM);
    app.session.tick();
    let scheduled = app.session.ai.assistant.heads().find(|h| h.title == "Morning check").unwrap().id.clone();
    assert_eq!(app.ui.assistant.chat.as_ref(), Some(&foreground), "a run starts in the background");

    // Running: picked from its row, given a draft and a page.
    pick(&ctx, &mut app, "Morning check · Schedule · Still going");
    assert_eq!(app.ui.assistant.chat.as_ref(), Some(&scheduled));
    app.ui.assistant.draft = "Ask about the invoices".into();
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let tab = named(&ctx, &mut app, size).into_iter().find(|n| n.role == Role::Tab && n.name() == Some("Browser")).unwrap();
    click(&ctx, &mut app, tab.centre().unwrap());
    assert!(page_shown(&ctx, &mut app));
    let page = app.session.assistant_browser_pane(&scheduled).unwrap().run_id();

    // The run proposes a change: it waits for the person.
    answers(&mut app, &scheduled, "", &[("add_task", json!({"title":"Chase the invoices"}))]);
    pick(&ctx, &mut app, "Foreground session · Completed");
    assert_eq!(app.ui.assistant.chat.as_ref(), Some(&foreground));
    assert!(app.ui.assistant.draft.is_empty(), "the foreground chat has its own draft");
    assert!(!page_shown(&ctx, &mut app));
    assert!(!has(&texts(&ctx, &mut app), "Approve"));

    // Back by its row: the page it showed, its draft and the change to approve.
    pick(&ctx, &mut app, "Morning check · Schedule · Needs your approval");
    assert_eq!(app.ui.assistant.chat.as_ref(), Some(&scheduled));
    assert_eq!(app.ui.assistant.draft, "Ask about the invoices");
    assert!(page_shown(&ctx, &mut app), "the page it showed is shown again");
    assert_eq!(app.session.assistant_browser_pane(&scheduled).unwrap().run_id(), page);
    click_named(&ctx, &mut app, "Open in Chat · Needs your approval");
    assert!(has(&texts(&ctx, &mut app), "Approve"));
    assert_eq!(app.ui.assistant.draft, "Ask about the invoices");
    click_named(&ctx, &mut app, "Approve");
    assert_eq!(app.session.tasks("Chase the invoices").len(), 1);

    // The model ends the run: it's completed.
    answers(&mut app, &scheduled, "Invoices chased", &[]);
    click_named(&ctx, &mut app, "Conversations");
    assert!(has(&texts(&ctx, &mut app), "Morning check · Schedule · Completed"));
    click_named(&ctx, &mut app, "Conversations");

    // The next day's run fails: its own row says so, the first stays completed.
    at(&mut app, day + SECONDS_A_DAY + EIGHT_AM);
    app.session.tick();
    let failing = app.session.ai.assistant.heads().find(|h| h.title == "Morning check" && h.id != scheduled).unwrap().id.clone();
    let id = app.session.ai.assistant.asking(&failing).unwrap();
    app.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: None, error: Some("Model unavailable".into()) } });
    click_named(&ctx, &mut app, "Conversations");
    let shown = texts(&ctx, &mut app);
    assert!(has(&shown, "Morning check · Schedule · Failed"), "{shown:?}");
    assert!(has(&shown, "Morning check · Schedule · Completed"), "{shown:?}");
    click_named(&ctx, &mut app, "Morning check · Schedule · Failed");
    assert_eq!(app.ui.assistant.chat.as_ref(), Some(&failing));
}
