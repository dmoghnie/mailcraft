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

/// A search by words and meaning together ranks the best of each alone (200 by their words):
/// its cursor goes on only as far as those, every page it gives has messages on it, and its
/// last says the rest are found by narrowing it, never that all were given.
#[test]
fn a_search_by_words_and_meaning_pages_only_as_far_as_it_ranks() {
    use super::super::super::meaning::{answer_nearest, embed_the_sample, embedding, vector_of};
    let mut s = ready("assistant-find-pages-meaning");
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    // More than its words rank, filed at once (one by one, each rewrites the folder).
    let store = s.store.clone().unwrap();
    let mut inbox = store.load_folder(sample::SAMPLE_ACCOUNT, "INBOX").unwrap();
    let first = inbox.messages.iter().map(|m| m.key.uid).max().unwrap_or(0) + 1;
    for n in 0..230u32 {
        let key = MessageKey { account: sample::SAMPLE_ACCOUNT.into(), folder: "INBOX".into(), validity: inbox.validity, uid: first + n };
        let date = 20_000 * 86_400 + i64::from(n) * 60;
        let m = mailcraft_model::Summary { key, subject: format!("Gravel note {n}"), date, preview: "gravel".into(), ..Default::default() };
        inbox.messages.insert(0, m.into());
    }
    store.save_folder(sample::SAMPLE_ACCOUNT, "INBOX", &inbox).unwrap();
    s.apply(Event::FolderChanged { account: sample::SAMPLE_ACCOUNT.into(), folder: "INBOX".into() });
    s.take_jobs();
    send(&mut s, None, "Gravel?");
    let (mut q, _) = question(&mut s);
    let (mut cursor, mut pages) = (None::<String>, 0);
    let mut last;
    loop {
        let mut input = json!({"query": "gravel", "limit": 50});
        if let Some(c) = &cursor {
            input["cursor"] = json!(c);
        }
        calls(&mut s, q, "", &[("find_messages", input)]);
        // The first asks for the question's vector, then the likest; the rest have them kept.
        if pages == 0 {
            let embeds: Vec<(u64, String)> = s
                .take_jobs()
                .into_iter()
                .filter_map(|j| match j {
                    Job::Ai { work: AiWork::Embed { id, texts, .. } } => texts.first().cloned().map(|t| (id, t)),
                    _ => None,
                })
                .collect();
            assert_eq!(embeds.len(), 1, "{embeds:?}");
            for (id, text) in embeds {
                s.apply(Event::Ai { done: AiDone::Embedded { id, vectors: vec![vector_of(&text)], error: None } });
            }
            assert_eq!(answer_nearest(&mut s), 1);
        }
        let (next_q, asked) = question(&mut s);
        q = next_q;
        last = asked.turns.last().unwrap().results[0].content.clone();
        pages += 1;
        assert!(last.contains("Gravel note"), "page {pages} gives messages: {last}");
        cursor = last.split("cursor \"").nth(1).and_then(|c| c.split('"').next()).map(str::to_string);
        if cursor.is_none() || pages > 6 {
            break;
        }
    }
    assert!(cursor.is_none(), "{last}");
    assert!(!last.contains("were given before") && last.contains("To find the rest, narrow the search"), "{last}");
}
