//! The likest messages kept: an answer is used again for the same search, the oldest let go
//! past 64, and those of an account a pass changed asked again once a minute went by; one that
//! says an account couldn't be searched only in the second it came. What comes back is taken
//! only as far as it was asked: an answer to nothing asked, an account never asked about, or
//! more than asked for, are let go.

use super::*;
use crate::session::NearestFound;

/// The search for `words` over every folder of the sample: whether it was answered at once.
fn kept(s: &mut Session, words: &str) -> bool {
    let folders: Vec<(String, String)> = s.account("sample").unwrap().folders.iter().map(|f| ("sample".to_string(), f.path.clone())).collect();
    let v = vector_of(words);
    let ready = matches!(s.meaning_nearest(&v, &folders), NearestFound::Ready(_));
    answer_nearest(s);
    ready
}

#[test]
fn the_likest_kept_are_capped_and_asked_again_once_a_pass_changed_them() {
    let mut s = sample_session("meaning-hits-kept");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    assert!(!kept(&mut s, "farm"), "asked the first time");
    assert!(kept(&mut s, "farm"), "kept");
    for n in 0..64 {
        assert!(!kept(&mut s, &format!("question {n}")));
    }
    assert!(!kept(&mut s, "farm"), "the oldest let go past 64");
    assert!(kept(&mut s, "question 63"));

    // A pass changes the account's vectors: what was found is used a minute more, then asked again.
    tick(&mut s);
    let (id, ..) = passes(&mut s).remove(0);
    report(&mut s, id, 10, 3_000, false, None);
    assert!(kept(&mut s, "farm"), "a pass reports every few seconds: not asked again at once");
    s.clock.now += 61;
    assert!(!kept(&mut s, "farm"), "a minute on: asked again");
    assert!(kept(&mut s, "farm"));
}

#[test]
fn an_answer_is_taken_only_as_far_as_it_was_asked() {
    let mut s = sample_session("meaning-hits-hostile");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    // An answer to nothing asked.
    let junk = AiDone::MeaningNearest { id: 987_654, hits: vec![("sample".into(), vec![(1, 1)])], counts: vec![("sample".into(), 5)], error: None };
    s.apply(Event::Ai { done: junk });
    let folders = [("sample".to_string(), "INBOX".to_string())];
    let v = vector_of("farm");
    let NearestFound::Asked(id) = s.meaning_nearest(&v, &folders) else { panic!("asked") };
    nearest_asked(&mut s);
    // Huge, for accounts never asked about, and the same account twice.
    let lots: Vec<(u64, i32)> = (0..100_000).map(|n| (n, i32::MAX - n as i32)).collect();
    let hits = vec![("elsewhere".to_string(), lots.clone()), ("sample".to_string(), lots.clone()), ("sample".to_string(), lots)];
    let counts = vec![("elsewhere".to_string(), u64::MAX), ("sample".to_string(), u64::MAX)];
    s.apply(Event::Ai { done: AiDone::MeaningNearest { id, hits, counts, error: Some(String::new()) } });
    let NearestFound::Ready(found) = s.meaning_nearest(&v, &folders) else { panic!("kept") };
    assert!(found.len() <= 200, "no more than asked for: {}", found.len());
    assert!(found.iter().all(|m| m.key.account == "sample" && m.key.folder == "INBOX"));
}

/// A failure (the network layer busy, a file not read for a moment) is said to the searches
/// waiting for it, made again as it comes, and not again: the next search asks again. So is an
/// answer some accounts couldn't give.
#[test]
fn an_answer_that_failed_is_asked_again_by_the_next_search() {
    let mut s = sample_session("meaning-hits-failed");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    let folders = [("sample".to_string(), "INBOX".to_string())];
    let v = vector_of("farm");
    let busy = || Some("MailCraft is already searching by meaning 4 times; search again once one ends".to_string());

    let NearestFound::Asked(id) = s.meaning_nearest(&v, &folders) else { panic!("asked") };
    nearest_asked(&mut s);
    s.apply(Event::Ai { done: AiDone::MeaningNearest { id, hits: Vec::new(), counts: Vec::new(), error: busy() } });
    assert!(matches!(s.meaning_nearest(&v, &folders), NearestFound::Failed(_)), "made again as it comes: the failure, not a loop");
    assert!(nearest_asked(&mut s).is_empty());
    s.clock.now += 1;
    assert!(matches!(s.meaning_nearest(&v, &folders), NearestFound::Asked(_)), "the next search asks again");
    let again = nearest_asked(&mut s);
    assert_eq!(again.len(), 1, "{again:?}");

    // Some accounts' answer, and some couldn't be searched: what came is used as it comes, then asked again.
    let NearestFound::Asked(id) = s.meaning_nearest(&v, &folders) else { panic!("waiting") };
    let AiDone::MeaningNearest { hits, counts, .. } = found_for(&s, &again[0]) else { panic!("an answer") };
    s.apply(Event::Ai { done: AiDone::MeaningNearest { id, hits, counts, error: busy() } });
    assert!(matches!(s.meaning_nearest(&v, &folders), NearestFound::Ready(f) if !f.is_empty()));
    s.clock.now += 1;
    assert!(matches!(s.meaning_nearest(&v, &folders), NearestFound::Asked(_)), "asked again");
}

/// A pass that sends nothing to the model still changes the vectors: those taken from the old
/// files, and those of mail gone let go. What was found is asked again once a minute went by;
/// a pass that changed nothing leaves it kept.
#[test]
fn vectors_taken_from_the_files_or_let_go_ask_the_likest_again() {
    let mut s = sample_session("meaning-hits-taken");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    assert!(!kept(&mut s, "farm"), "asked the first time");
    assert!(kept(&mut s, "farm"), "kept");
    tick(&mut s);
    let (id, ..) = passes(&mut s).remove(0);
    // Taken from the files: nothing sent.
    report(&mut s, id, 10, 0, false, None);
    s.clock.now += 61;
    assert!(!kept(&mut s, "farm"), "vectors taken from the files: asked again");
    assert!(kept(&mut s, "farm"));
    // Said again as it was: nothing changed.
    report(&mut s, id, 10, 0, false, None);
    s.clock.now += 61;
    assert!(kept(&mut s, "farm"), "nothing changed: kept");
    // Mail gone, its vectors let go.
    report(&mut s, id, 8, 0, false, None);
    s.clock.now += 61;
    assert!(!kept(&mut s, "farm"), "vectors let go: asked again");
}
