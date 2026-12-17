//! Paging through what a search finds: `find_messages` and `grep_messages` give a cursor when
//! there's more, and the same call with it gives the next page, never one already given; a
//! cursor that isn't one is refused.

use super::*;

/// Five messages with a word of their own, a day apart (the first the oldest).
fn five(s: &mut Session) {
    for n in 0..5i64 {
        filed(s, &format!("Quarry note {n}"), 20_000 * 86_400 + n * 86_400, &format!("quarry code QX-{n}"), None, true);
    }
}

/// The subjects a result lists, in order.
fn subjects(content: &str) -> Vec<String> {
    content.lines().filter_map(|l| l.find("Subject: Quarry note ").and_then(|at| l[at + 9..].split(" |").next()).map(str::to_string)).collect()
}

#[test]
fn find_messages_pages_with_a_cursor() {
    let mut s = ready("assistant-find-pages");
    five(&mut s);
    send(&mut s, None, "Quarry notes?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "subject:quarry", "limit": 2}))]);
    let (q, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0].content;
    assert_eq!(subjects(r), ["Quarry note 4", "Quarry note 3"], "{r}");
    assert!(r.contains("cursor \"2\""), "{r}");
    calls(&mut s, q, "", &[("find_messages", json!({"query": "subject:quarry", "limit": 2, "cursor": "2"}))]);
    let (q, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0].content;
    assert_eq!(subjects(r), ["Quarry note 2", "Quarry note 1"], "{r}");
    assert!(r.contains("these are the newest 3 to 4") && r.contains("cursor \"4\""), "{r}");
    calls(&mut s, q, "", &[("find_messages", json!({"query": "subject:quarry", "limit": 2, "cursor": "4"}))]);
    let (q, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0].content;
    assert_eq!(subjects(r), ["Quarry note 0"], "{r}");
    assert!(!r.contains("cursor \""), "the last page: {r}");
    calls(&mut s, q, "", &[("find_messages", json!({"query": "subject:quarry", "cursor": "two"}))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(r.error && r.content.contains("`cursor`"), "{}", r.content);
}

#[test]
fn grep_messages_goes_on_from_its_cursor() {
    let mut s = ready("assistant-grep-pages");
    five(&mut s);
    send(&mut s, None, "Quarry codes?");
    let (q, _) = question(&mut s);
    let (q, r) = grep(&mut s, q, json!({"pattern": r"QX-\d", "limit": 2}));
    assert_eq!(subjects(&r.content), ["Quarry note 4", "Quarry note 3"], "{}", r.content);
    let cursor = r.content.split("cursor \"").nth(1).and_then(|c| c.split('"').next()).unwrap().to_string();
    let (q, r) = grep(&mut s, q, json!({"pattern": r"QX-\d", "limit": 2, "cursor": cursor}));
    assert_eq!(subjects(&r.content), ["Quarry note 2", "Quarry note 1"], "{}", r.content);
    let cursor = r.content.split("cursor \"").nth(2).and_then(|c| c.split('"').next()).unwrap().to_string();
    let (_, r) = grep(&mut s, q, json!({"pattern": r"QX-\d", "limit": 2, "cursor": cursor}));
    assert_eq!(subjects(&r.content), ["Quarry note 0"], "{}", r.content);
}
