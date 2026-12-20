//! What the chat says about its browser above the box: an MCP server that's unavailable, with
//! the way to its card in AI settings; Chrome asking to connect, allowed or denied in the
//! chat, moved to another chat, and let go; a skill that can't use the browser said so.

use super::*;
use crate::backstage::{AiSection, Page};
use mailcraft_engine::model::{McpDone, McpTool};

/// A chat that uses the browser MCP server `devtools`, its tools listed.
fn mcp_browser_chat(name: &str) -> (MailApp, egui::Context, String) {
    let (mut a, ctx) = ready(name);
    a.run("mcpServer.save", json!({"name": "devtools", "command": "fixture-browser-mcp", "on": true}));
    let server = a.session.prefs.ai.mcp.first().expect("saved").id.clone();
    let snapshot = McpTool { name: "take_snapshot".into(), read_only: true, ..McpTool::default() };
    a.session.apply(MailEvent::Mcp { done: McpDone::Listed { server: server.clone(), tools: vec![snapshot], error: None } });
    a.run("ai.scriptWeb", json!({"on": true}));
    a.run("ai.scriptBrowser", json!({"on": true, "endpoint": "cef"}));
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Read the test page", "browserRoute": "mcp:devtools"}));
    assert!(a.ui.assistant.chat.is_some(), "a chat begun");
    (a, ctx, server)
}

/// A stopped MCP browser says why above the chat, and offers its card in AI settings: the
/// Assistant section, scrolled to MCP servers.
#[test]
fn a_stopped_mcp_browser_opens_its_servers_in_ai_settings() {
    let (mut a, ctx, server) = mcp_browser_chat("assistant-mcp-browser-stopped");
    let t = texts(&ctx, &mut a);
    assert!(!has(&t, "Open MCP servers"), "nothing to put right while it runs: {t:?}");
    a.session.apply(MailEvent::Mcp { done: McpDone::Listed { server, tools: vec![], error: Some("fixture server stopped".into()) } });
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "fixture server stopped") && has(&t, "Open MCP servers"), "{t:?}");
    click_named(&ctx, &mut a, "Open MCP servers");
    let page = a.ui.backstage.as_ref().map(|b| b.page);
    assert_eq!(page, Some(Page::Ai(AiSection::Assistant)), "AI settings, where the servers are");
    // The page scrolls there smoothly, a frame at a time.
    for _ in 0..60 {
        frame(&ctx, &mut a, vec![]);
    }
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let drawn = drawn_text(&ctx, &mut a, size);
    let card = drawn.iter().find(|d| d.text == "MCP servers").unwrap_or_else(|| panic!("the servers' card: {drawn:?}"));
    assert!(card.clip.contains(card.rect.center()), "scrolled to the servers' card: {card:?}");
    assert!(drawn.iter().any(|d| d.text == "devtools" && d.clip.contains(d.rect.center())), "the stopped server shown");
}

/// A server that's turned off is unavailable too, and offers the same way to turn it on.
#[test]
fn a_turned_off_mcp_browser_offers_its_servers() {
    let (mut a, ctx, _) = mcp_browser_chat("assistant-mcp-browser-off");
    a.session.prefs.ai.mcp.iter_mut().for_each(|m| m.on = false);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "This MCP server is unavailable") && has(&t, "Open MCP servers"), "{t:?}");
    click_named(&ctx, &mut a, "Open MCP servers");
    assert_eq!(a.ui.backstage.as_ref().map(|b| b.page), Some(Page::Ai(AiSection::Assistant)));
}

#[cfg(target_os = "macos")]
mod chrome_tab {
    use super::*;
    use crate::tests::Jobs;
    use mailcraft_engine::model::job::{AiWork, Job};

    const HINT: &str = "To use Chrome here, choose Connect in the MailCraft extension in Chrome.";
    const ASKS: &str = "Chrome wants to connect. Use it in this chat?";

    /// A chat whose browser is Chrome, its jobs kept for the test.
    fn chrome_chat(name: &str) -> (MailApp, egui::Context, String, Jobs) {
        let (mut a, ctx) = ready(name);
        a.run("ai.scriptWeb", json!({"on": true}));
        a.run("ai.scriptBrowser", json!({"on": true, "endpoint": "cef"}));
        a.run("assistant.pane", json!({"on": true}));
        a.run("assistant.send", json!({"text": "Read the shared tab", "browserRoute": "chrome-tab"}));
        let chat = a.ui.assistant.chat.clone().expect("a chat begun");
        let jobs = Jobs::default();
        a.backend = Box::new(jobs.clone());
        frame(&ctx, &mut a, vec![]);
        jobs.take();
        (a, ctx, chat, jobs)
    }

    /// Chrome's extension asks to connect, as its Connect was chosen.
    fn chrome_asks(a: &mut MailApp, request: u64) {
        a.session.apply(MailEvent::Ai { done: AiDone::ChromeAsked { request, profile: "Chrome".into() } });
    }

    /// The requests allowed (with their bindings), refused, and the connections let go.
    fn answers(jobs: &Jobs) -> (Vec<(u64, u64)>, Vec<u64>, Vec<u64>) {
        let (mut allowed, mut refused, mut disconnects) = (vec![], vec![], vec![]);
        for job in jobs.take() {
            match job {
                Job::Ai { work: AiWork::ChromeAccept { request, binding, .. } } => allowed.push((request, binding)),
                Job::Ai { work: AiWork::ChromeRefuse { request } } => refused.push(request),
                Job::Ai { work: AiWork::ChromeDisconnect { binding } } => disconnects.push(binding),
                _ => {}
            }
        }
        (allowed, refused, disconnects)
    }

    /// The chat says how to connect Chrome; Chrome asking shows Allow and Deny there; allowed,
    /// the connection is the chat's, with Disconnect Chrome, which lets it go.
    #[test]
    fn chrome_asks_in_the_chat_is_allowed_and_let_go() {
        let (mut a, ctx, chat, jobs) = chrome_chat("assistant-chrome-tab-asks");
        let t = texts(&ctx, &mut a);
        assert!(has(&t, HINT) && !has(&t, ASKS), "{t:?}");
        chrome_asks(&mut a, 3);
        let t = texts(&ctx, &mut a);
        assert!(has(&t, ASKS) && has(&t, "Allow") && has(&t, "Deny") && !has(&t, HINT), "{t:?}");
        click_named(&ctx, &mut a, "Allow");
        let (allowed, _, _) = answers(&jobs);
        assert_eq!(allowed.len(), 1, "the request allowed");
        let (request, binding) = allowed[0];
        assert_eq!(request, 3);
        assert_eq!(a.session.chrome_share(&chat).map(|c| c.connected), Some(false), "until Chrome hears so");
        let t = texts(&ctx, &mut a);
        assert!(has(&t, "Disconnect Chrome") && !has(&t, ASKS), "{t:?}");
        a.session.apply(MailEvent::Ai { done: AiDone::ChromeConnection { binding, connected: true } });
        let t = texts(&ctx, &mut a);
        assert!(has(&t, "Chrome is connected to this chat.") && has(&t, "Disconnect Chrome"), "{t:?}");
        click_named(&ctx, &mut a, "Disconnect Chrome");
        assert_eq!(answers(&jobs).2, [binding], "Chrome let go");
        assert!(a.session.chrome_share(&chat).is_none());
        assert!(has(&texts(&ctx, &mut a), HINT), "how to connect it again");
    }

    /// Denied, Chrome is told and the card goes; a request that ended in Chrome goes too.
    #[test]
    fn chrome_asking_is_denied_or_withdrawn() {
        let (mut a, ctx, chat, jobs) = chrome_chat("assistant-chrome-tab-denied");
        chrome_asks(&mut a, 5);
        click_named(&ctx, &mut a, "Deny");
        assert_eq!(answers(&jobs).1, [5], "Chrome told");
        let t = texts(&ctx, &mut a);
        assert!(!has(&t, ASKS) && has(&t, HINT), "{t:?}");
        assert!(a.session.chrome_share(&chat).is_none());
        chrome_asks(&mut a, 6);
        assert!(has(&texts(&ctx, &mut a), ASKS));
        a.session.apply(MailEvent::Ai { done: AiDone::ChromeAskEnded { request: 6 } });
        assert!(!has(&texts(&ctx, &mut a), ASKS), "withdrawn in Chrome, or not answered in time");
    }

    /// Another chat on Chrome offers to use the connection there, asked once: moved, it's that
    /// chat's, and the first chat holds none.
    #[test]
    fn chrome_held_by_another_chat_is_moved_here_once_the_person_says_so() {
        let (mut a, ctx, first, jobs) = chrome_chat("assistant-chrome-move");
        chrome_asks(&mut a, 1);
        a.session.allow_chrome(&first).unwrap();
        frame(&ctx, &mut a, vec![]);
        let binding = answers(&jobs).0[0].1;
        a.session.apply(MailEvent::Ai { done: AiDone::ChromeConnection { binding, connected: true } });
        a.run("assistant.send", json!({"text": "Use it here", "browserRoute": "chrome-tab"}));
        let second = a.ui.assistant.chat.clone().expect("a second chat");
        assert_ne!(first, second);
        let t = texts(&ctx, &mut a);
        assert!(t.iter().any(|l| l.starts_with("Chrome is in use in")) && has(&t, "Use Chrome here"), "{t:?}");
        click_named(&ctx, &mut a, "Use Chrome here");
        let t = texts(&ctx, &mut a);
        assert!(t.iter().any(|l| l.starts_with("Move Chrome from")), "asked first: {t:?}");
        assert!(a.session.chrome_share(&second).is_none(), "nothing moved before the person says so");
        click_named(&ctx, &mut a, "Move");
        frame(&ctx, &mut a, vec![]);
        assert!(a.session.chrome_share(&second).is_some_and(|c| c.connected && c.sites.is_empty()));
        assert!(a.session.chrome_share(&first).is_none());
        assert!(has(&texts(&ctx, &mut a), "Chrome is connected to this chat."));
    }

    /// A chat under a skill that only reads says so where its browser is picked (owner decision
    /// 5): its model can't use Chrome there.
    #[test]
    fn a_skill_that_only_reads_says_it_cant_use_the_browser() {
        let (mut a, ctx) = ready("assistant-chrome-skill");
        a.run("ai.scriptWeb", json!({"on": true}));
        a.run("ai.scriptBrowser", json!({"on": true, "endpoint": "chrome-tab"}));
        a.run("assistant.pane", json!({"on": true}));
        a.run("skill.list", json!({}));
        a.run("assistant.send", json!({"skill": "Catch up", "text": "What came in?"}));
        frame(&ctx, &mut a, vec![]);
        assert!(has(&texts(&ctx, &mut a), "This chat's skill only reads, so it can't use the browser."));
    }
}
