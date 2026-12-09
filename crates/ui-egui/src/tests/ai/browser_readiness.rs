//! Whether each local browser is ready: checked when AI settings' browser section or a chat's
//! browser picker opens (never every frame), and each state said beside the picker with its fix.

use super::*;
use mailcraft_engine::model::job::{BrowserReadiness, BrowserTarget};
use mailcraft_engine::model::{AiDone, AiWork, Job};
use std::sync::{Arc, Mutex};

const TALL: egui::Vec2 = egui::vec2(1280.0, 8000.0);

/// A backend that keeps the jobs the window hands it.
struct Kept(Arc<Mutex<Vec<Job>>>);

impl crate::services::Backend for Kept {
    fn submit(&mut self, job: Job) {
        if let Ok(mut jobs) = self.0.lock() {
            jobs.push(job);
        }
    }
    fn poll(&mut self) -> Vec<MailEvent> {
        Vec::new()
    }
}

fn keeping(a: &mut MailApp) -> Arc<Mutex<Vec<Job>>> {
    let jobs = Arc::new(Mutex::new(Vec::new()));
    a.backend = Box::new(Kept(jobs.clone()));
    jobs
}

/// The browser checks handed over since the last look, by id, with the browsers each looks at.
fn checks(jobs: &Arc<Mutex<Vec<Job>>>) -> Vec<(u64, Vec<BrowserTarget>)> {
    let taken = std::mem::take(&mut *jobs.lock().unwrap());
    taken
        .into_iter()
        .filter_map(|job| match job {
            Job::Ai { work: AiWork::CheckBrowsers { id, targets } } => Some((id, targets)),
            _ => None,
        })
        .collect()
}

fn found(a: &mut MailApp, id: u64, states: &[(BrowserTarget, BrowserReadiness)]) {
    a.session.apply(MailEvent::Ai { done: AiDone::BrowsersChecked { id, states: states.to_vec() } });
}

#[test]
fn ai_settings_check_the_browsers_once_opened_and_say_each_fix() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, _) = app("ai-browser-readiness-settings");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let jobs = keeping(&mut a);
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    a.run("ai.scriptBrowser", json!({"on": true, "endpoint": "127.0.0.1:9333", "alternate": "agent-browser"}));
    a.run("ui.aiSettings", json!({"section": "assistant"}));
    // The page is laid out over its first frames.
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Checking 127.0.0.1:9333…") && has(&texts, "Checking agent-browser…"), "{texts:?}");
    let asked = checks(&jobs);
    assert_eq!(asked.len(), 1, "one check as the section opens");

    // Answered, many more frames with the section open ask nothing: a check a frame would show
    // here, as none is waited for any more.
    let endpoint = BrowserTarget::Endpoint("127.0.0.1:9333".parse().unwrap());
    found(&mut a, asked[0].0, &[(endpoint, BrowserReadiness::NotAnswering), (BrowserTarget::AgentBrowser, BrowserReadiness::NotInstalled)]);
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(checks(&jobs).is_empty(), "kept open, not checked again");
    assert!(has(&texts, "Nothing answers at 127.0.0.1:9333. Start the browser with remote debugging on that port"), "{texts:?}");
    assert!(has(&texts, "MailCraft can't find agent-browser. Install it, or choose another browser."), "{texts:?}");

    // Another endpoint saved with the section still open is checked once, over many frames.
    a.run("ai.scriptBrowser", json!({"on": true, "endpoint": "cef", "alternate": "127.0.0.1:9444"}));
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![]);
    }
    let again = checks(&jobs);
    let endpoint = BrowserTarget::Endpoint("127.0.0.1:9444".parse().unwrap());
    assert_eq!(again.len(), 1, "saved while open, checked once: {again:?}");
    assert!(again[0].1.contains(&endpoint), "{again:?}");
    // Ready, it says so; something else at the address is told apart from nothing there.
    found(&mut a, again[0].0, &[(BrowserTarget::Cef, BrowserReadiness::Ready), (endpoint, BrowserReadiness::NotABrowser)]);
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(checks(&jobs).is_empty(), "the same browsers aren't checked again");
    assert!(has(&texts, "CEF is ready"), "{texts:?}");
    assert!(has(&texts, "What answers at 127.0.0.1:9444 isn't a browser's debugging endpoint. Check the address"), "{texts:?}");

    // Opened again, checked again.
    a.run("ui.aiSettings", json!({"section": "models"}));
    frame(&ctx, &mut a, vec![]);
    a.run("ui.aiSettings", json!({"section": "assistant"}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(checks(&jobs).len(), 1, "opened again, checked again");
}

#[test]
fn a_chats_browser_picker_checks_as_it_opens_and_the_chat_says_the_fix() {
    let (mut a, _) = app("ai-browser-readiness-chat");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    a.run("ai.scriptBrowser", json!({"on": true, "endpoint": "cef", "alternate": "agent-browser"}));
    a.run("assistant.pane", json!({"on": true}));
    let jobs = keeping(&mut a);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(checks(&jobs).is_empty(), "nothing is checked before the picker opens");
    click_named(&ctx, &mut a, "Browser for this chat");
    frame(&ctx, &mut a, vec![]);
    let asked = checks(&jobs);
    assert_eq!(asked.len(), 1, "one check as the list opens");
    found(&mut a, asked[0].0, &[(BrowserTarget::Cef, BrowserReadiness::Ready), (BrowserTarget::AgentBrowser, BrowserReadiness::NotInstalled)]);
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let texts = drawn_strings(&ctx, &mut a, size);
    assert!(has(&texts, "CEF is ready") && has(&texts, "MailCraft can't find agent-browser"), "the open list says each: {texts:?}");
    assert!(checks(&jobs).is_empty(), "kept open, it isn't checked again");

    // agent-browser chosen for the chat, the fix stays said over it once the list closes.
    click_named(&ctx, &mut a, "agent-browser");
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, size);
    assert!(!has(&texts, "CEF is ready"), "the list closed: {texts:?}");
    assert!(has(&texts, "MailCraft can't find agent-browser. Install it, or choose another browser."), "{texts:?}");
}
