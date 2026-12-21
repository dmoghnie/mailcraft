//! The steps a reply takes (owner decision of 21 December 2026): in a chat working in a browser
//! ([`crate::BROWSER_STEPS_MOST`]: one holding Chrome's tools, or whose kept scripts use
//! `browser()` on CEF or agent-browser) more than in another ([`crate::STEPS_MOST`]), the model
//! told its own. Chrome is a fake: its answers are given as events.
#![cfg(target_os = "macos")]

use super::chrome::{chrome_on, connected_chat};
use super::*;

/// A chat holding Chrome takes [`crate::BROWSER_STEPS_MOST`] steps a reply and is told so; a
/// plain chat keeps [`crate::STEPS_MOST`]; a chat whose kept scripts use `browser()` on CEF
/// takes the browser's.
#[test]
fn a_chat_in_a_browser_takes_more_steps_and_is_told_its_own() {
    let mut s = ready("chrome-forms-steps");
    let plain = send(&mut s, None, "Look around");
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains(&format!("takes at most {} steps", crate::STEPS_MOST)), "{}", asked.system);
    calls(&mut s, q, "Nothing.", &[]);
    chrome_on(&mut s);
    let (chat, _, q) = connected_chat(&mut s, "Fill in the long form");
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    let (mut q, asked) = question(&mut s);
    assert_eq!(crate::BROWSER_STEPS_MOST, 60);
    assert!(asked.system.contains("takes at most 60 steps"), "{}", asked.system);
    for _ in 1..crate::BROWSER_STEPS_MOST {
        calls(&mut s, q, "", &[("list_folders", json!({}))]);
        q = question(&mut s).0;
    }
    assert!(chat_of(&mut s, &chat)["chat"]["error"].is_null(), "60 steps taken, past 24");
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    let (_, asked) = question(&mut s);
    assert!(asked.turns.last().unwrap().results[0].content.contains("stopped after 60 steps"), "at 60 it sums up");
    // A plain chat is told 24 still, Chrome or not elsewhere.
    send(&mut s, Some(&plain), "And now?");
    let (_, asked) = question(&mut s);
    assert!(asked.system.contains("takes at most 24 steps"), "{}", asked.system);
    // Kept scripts that use browser() on CEF: a browser chat.
    let mut s = ready("chrome-forms-steps-cef");
    s.run("ai.scriptWeb", &json!({"on": true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on": true, "endpoint": "cef"})).unwrap();
    send(&mut s, None, "Check the proofs");
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("takes at most 24 steps"), "no script uses the browser yet: {}", asked.system);
    calls(&mut s, q, "Nothing.", &[]);
    save(&mut s, "check_proof", "browser(#{action:\"navigate\",url:\"https://proofs.example/\"}); 1").unwrap();
    send(&mut s, None, "Check the proofs");
    let (_, asked) = question(&mut s);
    assert!(asked.system.contains("takes at most 60 steps"), "{}", asked.system);
}

/// How far a reply has come, as the window's one busy line says it: its steps against its own
/// chat's limit ([`crate::STEPS_MOST`], or [`crate::BROWSER_STEPS_MOST`] in a browser), and when
/// it began.
#[test]
fn a_replys_progress_counts_its_steps_against_its_chats_own_limit() {
    let mut s = ready("reply-progress");
    let plain = send(&mut s, None, "Look around");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    let p = s.reply_progress(&plain).expect("the chat");
    assert_eq!((p.steps, p.steps_most), (1, crate::STEPS_MOST));
    assert!(p.began > 0, "{p:?}");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "Nothing more.", &[]);
    chrome_on(&mut s);
    let (chat, _, q) = connected_chat(&mut s, "Fill in the long form");
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    let p = s.reply_progress(&chat).expect("the chat");
    assert_eq!((p.steps, p.steps_most), (1, crate::BROWSER_STEPS_MOST));
    assert!(s.reply_progress("no-such-chat").is_none());
}

fn chat_of(s: &mut Session, chat: &str) -> Value {
    s.run("assistant.chat", &json!({"chat": chat})).unwrap()
}
