//! The assistant's search by meaning: a search waits for its question's vector (asked of the
//! model chosen for it, with the words that model reads before a question), then for the
//! messages likest it (asked of the network layer, which searches the vectors), then gives the
//! best of what its words and its meaning find, those meaning alone found marked; a script's
//! search waits as the model's does; the vector and the likest kept, so the same search asks
//! once; a vector the model couldn't make, or vectors that couldn't be searched, leave the
//! words alone, and say why. Only the accounts whose mail may go to the model are named to the
//! network layer, and a search limited to some folders finds the likest in those.

use super::super::meaning::{answer_nearest, embed_the_sample, embedding, found_for, model_name, nearest_asked, vector_of};
use super::script::{results, scripts_on};
use super::*;

/// The questions' vectors asked for: each one's id and text. No question is asked of the
/// chat's model meanwhile: the search waits.
fn embeds(s: &mut Session) -> Vec<(u64, Vec<String>)> {
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::Ask { .. } })), "{jobs:?}");
    jobs.into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Embed { id, texts, .. } } => Some((id, texts)),
            _ => None,
        })
        .collect()
}

fn embedded(s: &mut Session, id: u64, text: &str) {
    s.apply(Event::Ai { done: AiDone::Embedded { id, vectors: vec![vector_of(text)], error: None } });
}

#[test]
fn a_search_finds_by_words_and_meaning_together() {
    let mut s = ready("assistant-meaning");
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    let c = send(&mut s, None, "Is the render farm going to be down?");
    let (q, _) = question(&mut s);
    // No message has "outage" or "downtime": its words find nothing. The model's vector for
    // them is like the one of the farm's subject, as a model's is for words of a like meaning.
    calls(&mut s, q, "", &[("find_messages", json!({"query": "outage downtime"}))]);
    let asked = embeds(&mut s);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, ["search_query: outage downtime"], "the words nomic reads before a question");
    assert_eq!(chat(&mut s, &c)["chat"]["runs"][0]["state"], "waiting");
    embedded(&mut s, asked[0].0, "farm outage");
    // Its vector came: it waits again, for the likest messages in the account's vectors.
    assert_eq!(chat(&mut s, &c)["chat"]["runs"][0]["state"], "waiting");
    let near = nearest_asked(&mut s);
    assert_eq!(near.len(), 1, "{near:?}");
    assert_eq!((near[0].model.as_str(), near[0].vector.clone()), (model_name("nomic-embed-text").as_str(), vector_of("farm outage")));
    let all: Vec<_> = near[0].accounts.iter().map(|a| (a.account.as_str(), a.among.is_none())).collect();
    assert_eq!(all, [("sample", true)], "every folder searched: all the account's vectors");
    let done = found_for(&s, &near[0]);
    s.apply(Event::Ai { done });
    let (q, sent) = question(&mut s);
    let found = &sent.turns.last().unwrap().results[0];
    assert!(found.content.contains("Render farm maintenance this weekend") && found.content.contains("[by meaning]"), "{}", found.content);
    assert!(!found.content.contains("Sound mix"), "nothing unlike it: {}", found.content);
    assert!(found.content.contains("0 found by their words, and 1 more"), "{}", found.content);
    // Words and meaning together: what has both words and is about it comes first.
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    let (id, texts) = embeds(&mut s).remove(0);
    embedded(&mut s, id, &texts[0]);
    assert_eq!(answer_nearest(&mut s), 1);
    let (q, sent) = question(&mut s);
    let found = &sent.turns.last().unwrap().results[0];
    let first = unfenced(&found.content).lines().next().unwrap_or_default();
    assert!(first.contains("Storyboard review on Thursday") && !first.contains("[by meaning]"), "{}", found.content);
    // Asked again: the vector and the likest are kept, and nothing waits.
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::Embed { .. } | AiWork::MeaningNearest { .. } })), "{jobs:?}");
    assert_eq!(jobs.iter().filter(|j| matches!(j, Job::Ai { work: AiWork::Ask { .. } })).count(), 1, "answered at once");
    let line = s.ai.log.iter().rev().find(|(_, e)| e.purpose == "search by meaning").map(|(_, e)| e.clone()).unwrap();
    assert_eq!((line.outcome.as_str(), line.sent), ("answered", "search_query: storyboard".len() as u64));
}

#[test]
fn a_scripts_search_waits_too_and_a_vector_not_made_leaves_the_words() {
    let mut s = ready("assistant-meaning-script");
    scripts_on(&mut s);
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    let c = send(&mut s, None, "Anything about the farm?");
    let (q, _) = question(&mut s);
    let source = r#"let f = find_messages(#{query: "farm outage"}); f.messages.map(|m| m.subject)"#;
    calls(&mut s, q, "", &[("run_script", json!({"script": source}))]);
    assert_eq!(chat(&mut s, &c)["chat"]["runs"][0]["state"], "waiting", "the script waits for its search's vector");
    let (id, _) = embeds(&mut s).remove(0);
    embedded(&mut s, id, "farm outage");
    assert_eq!(chat(&mut s, &c)["chat"]["runs"][0]["state"], "waiting", "then for the likest messages");
    assert_eq!(answer_nearest(&mut s), 1);
    let (q, sent) = question(&mut s);
    let r = &results(&sent)[0];
    assert!(r.content.contains("Render farm maintenance this weekend"), "{}", r.content);
    // The model can't make one: the words alone, and why.
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard review"}))]);
    let (id, _) = embeds(&mut s).remove(0);
    s.apply(Event::Ai { done: AiDone::Embedded { id, vectors: Vec::new(), error: Some("no such model or address".into()) } });
    let (_, sent) = question(&mut s);
    let found = &sent.turns.last().unwrap().results[0];
    assert!(found.content.contains("Storyboard review on Thursday"), "{}", found.content);
    assert!(found.content.contains("Search by meaning failed (no such model or address)"), "{}", found.content);
    assert!(!found.content.contains("[by meaning]"));
}

#[test]
fn a_question_quoting_mail_goes_only_where_that_mail_may() {
    let mut s = ready("assistant-meaning-holds");
    embedding(&mut s, "nomic-embed-text");
    let sample = ["sample".to_string()];
    assert!(matches!(s.meaning_query("farm", &sample, &sample), crate::session::QueryVector::Asked(_)));
    // A chat holding mail of an account whose mail goes to no model: not asked.
    assert_eq!(s.meaning_query("farm", &sample, &["elsewhere".to_string()]), crate::session::QueryVector::Off);
    // None chosen: words alone.
    s.run("ai.use", &json!({"task": "meaning", "profile": ""})).unwrap();
    assert_eq!(s.meaning_query("farm two", &sample, &sample), crate::session::QueryVector::Off);
}

/// The vectors can't be searched (the network layer says why): what the words found, and why
/// meaning found nothing.
#[test]
fn vectors_that_cant_be_searched_leave_the_words() {
    let mut s = ready("assistant-meaning-unsearched");
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    send(&mut s, None, "The storyboard?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard review"}))]);
    let (id, texts) = embeds(&mut s).remove(0);
    embedded(&mut s, id, &texts[0]);
    let near = nearest_asked(&mut s).remove(0);
    let error = Some("the agents' store isn't running".to_string());
    s.apply(Event::Ai { done: AiDone::MeaningNearest { id: near.id, hits: Vec::new(), counts: Vec::new(), error } });
    let (_, sent) = question(&mut s);
    let found = &sent.turns.last().unwrap().results[0];
    assert!(found.content.contains("Storyboard review on Thursday"), "{}", found.content);
    assert!(found.content.contains("Search by meaning failed (the agents' store isn't running)"), "{}", found.content);
    assert!(!found.content.contains("[by meaning]"));
}

/// Only the accounts whose mail may go to search by meaning's model are named to the network
/// layer: an account whose mail may not is left out, and with none left nothing is asked. A
/// search limited to a folder names its messages, so the likest of those are found.
#[test]
fn only_accounts_whose_mail_may_go_are_searched_and_a_folder_limits_it() {
    let mut s = ready("assistant-meaning-accounts");
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    let v = vector_of("farm outage");
    let folders = [("elsewhere".to_string(), "INBOX".to_string()), ("sample".to_string(), "INBOX".to_string())];
    assert!(matches!(s.meaning_nearest(&v, &folders), crate::session::NearestFound::Asked(_)));
    let near = nearest_asked(&mut s);
    assert_eq!(near.len(), 1);
    assert_eq!(near[0].accounts.iter().map(|a| a.account.as_str()).collect::<Vec<_>>(), ["sample"], "never `elsewhere`");
    let inbox = s.folder_state("sample", "INBOX").messages.len();
    assert_eq!(near[0].accounts[0].among.as_ref().map(Vec::len), Some(inbox), "the Inbox's messages alone");
    // Answered: the likest of the Inbox, and asked once.
    let done = found_for(&s, &near[0]);
    s.apply(Event::Ai { done });
    let crate::session::NearestFound::Ready(found) = s.meaning_nearest(&v, &folders) else { panic!("kept") };
    assert!(!found.is_empty() && found.iter().all(|m| m.key.account == "sample" && m.key.folder == "INBOX"), "{found:?}");
    assert!(nearest_asked(&mut s).is_empty());
    // None whose mail may go: nothing asked.
    let elsewhere = [("elsewhere".to_string(), "INBOX".to_string())];
    assert!(matches!(s.meaning_nearest(&v, &elsewhere), crate::session::NearestFound::Ready(f) if f.is_empty()));
    assert!(nearest_asked(&mut s).is_empty());
}

/// A message came to the Inbox while a search limited to it was searched by meaning: the answer
/// came for its messages as they were, `mail` (the search's or a script's).
fn inbox_changed_meanwhile(s: &mut Session, near: &super::super::meaning::NearestAsked) {
    let store = s.store.clone().unwrap();
    let mut inbox = store.load_folder("sample", "INBOX").unwrap();
    let mut m = mailcraft_model::Summary::clone(&inbox.messages[0]);
    (m.key.uid, m.message_id) = (9_999, "<came-meanwhile@x.example>".into());
    inbox.messages.push(m.into());
    store.save_folder("sample", "INBOX", &inbox).unwrap();
    s.apply(Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    let done = found_for(s, near);
    s.apply(Event::Ai { done });
}

/// A search whose likest messages came, but whose search changed meanwhile (a message came to
/// its folder), would wait a third time: it finds by its words alone then, and says why, rather
/// than wait in a loop or fail.
#[test]
fn a_search_waits_at_most_twice_then_finds_by_its_words() {
    let mut s = ready("assistant-meaning-third");
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    let c = send(&mut s, None, "The storyboard?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard review", "folder": "INBOX"}))]);
    let (id, _) = embeds(&mut s).remove(0);
    embedded(&mut s, id, "storyboard review");
    let near = nearest_asked(&mut s).remove(0);
    inbox_changed_meanwhile(&mut s, &near);
    let (_, sent) = question(&mut s);
    let found = &sent.turns.last().unwrap().results[0];
    assert!(found.content.contains("Storyboard review on Thursday"), "{}", found.content);
    assert!(found.content.contains("Search by meaning failed (its answer came, but couldn't be used)"), "{}", found.content);
    assert_ne!(chat(&mut s, &c)["chat"]["runs"][0]["state"], "failed");
    assert!(nearest_asked(&mut s).is_empty(), "not asked a third time");
}

/// A script's search does the same.
#[test]
fn a_scripts_search_waits_at_most_twice_then_finds_by_its_words() {
    let mut s = ready("assistant-meaning-third-script");
    scripts_on(&mut s);
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    let c = send(&mut s, None, "The storyboard?");
    let (q, _) = question(&mut s);
    let source = r#"let f = find_messages(#{query: "storyboard review", folder: "INBOX"}); f.messages.map(|m| m.subject)"#;
    calls(&mut s, q, "", &[("run_script", json!({"script": source}))]);
    let (id, _) = embeds(&mut s).remove(0);
    embedded(&mut s, id, "storyboard review");
    let near = nearest_asked(&mut s).remove(0);
    inbox_changed_meanwhile(&mut s, &near);
    let (_, sent) = question(&mut s);
    let r = &results(&sent)[0];
    assert!(r.content.contains("Storyboard review on Thursday"), "{}", r.content);
    assert_ne!(chat(&mut s, &c)["chat"]["runs"][0]["state"], "failed", "{}", r.content);
    assert!(nearest_asked(&mut s).is_empty(), "not asked a third time");
}
