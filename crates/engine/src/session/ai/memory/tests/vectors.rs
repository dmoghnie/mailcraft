//! Recall by meaning: the facts embedded a batch at a time by search by meaning's model, kept in
//! their own file (sealed as memory is) and made again for another model or a changed text; a
//! fact from an account whose mail may not go to that model never sent to it, and recalled by
//! its words alone; a recall waiting for its question's vector, then finding what's about it in
//! other words; and the vectors file read as hostile input. The model's vectors are the tests':
//! one part for each thing a text is about.

use std::collections::HashMap;
use std::sync::Arc;

use mailcraft_model::{AiDone, AiWork, Event, Job};
use serde_json::{Value, json};

use super::super::vectors::MEMORY_VECTORS_DOC;
use super::super::{Book, Kind, Recall, Vectors, mark_of, recalled, recalled_by_meaning, vectors_from_bytes};
use super::chatting::{calls, chat, from_sample, question, ready, results, said_by_person, send};
use super::kept::{Keychain, flushed, reopen};
use super::{added, assistant};
use crate::Session;
use crate::chat_seal;

/// The parts of the tests' vectors.
const DIMS: usize = 8;

/// What `text` is about, as the tests' model has it: shipping, money, or anything else.
fn about(text: &str) -> usize {
    let t = text.to_lowercase();
    if ["ship", "tuesday", "deliver", "parcel"].iter().any(|w| t.contains(w)) {
        0
    } else if ["invoice", "bill", "pay"].iter().any(|w| t.contains(w)) {
        1
    } else {
        2
    }
}

/// The tests' model's vector of `text`: texts about the same thing the same, others unlike.
fn meaning_of(text: &str) -> Vec<i8> {
    let mut v = vec![0_i8; DIMS];
    v[about(text)] = 127;
    v
}

/// Search by meaning's model set up: `model` at `url`.
fn embedder(s: &mut Session, model: &str, url: &str) -> String {
    let v = json!({"name": model, "api": "openAi", "url": url, "model": model});
    let id = s.run("ai.saveProfile", &v).unwrap()["id"].as_str().unwrap().to_string();
    s.run("ai.use", &json!({"task": "meaning", "profile": id})).unwrap();
    id
}

/// A model on this computer, which reads `search_document: ` before what it's given to find.
fn local_embedder(s: &mut Session) -> String {
    embedder(s, "nomic-embed-text", "http://localhost:11434/v1/")
}

/// The jobs queued: the texts asked to be embedded (each ask's id and texts), and how many
/// questions were asked of a chat's model.
fn queued(s: &mut Session) -> (Vec<(u64, Vec<String>)>, usize) {
    let jobs = s.take_jobs();
    let asks = jobs.iter().filter(|j| matches!(j, Job::Ai { work: AiWork::Ask { .. } })).count();
    let embeds = jobs
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Embed { id, texts, .. } } => Some((id, texts)),
            _ => None,
        })
        .collect();
    (embeds, asks)
}

/// A second on, the facts looked at again: what's asked to be embedded.
fn tick(s: &mut Session) -> Vec<(u64, Vec<String>)> {
    s.clock.now += 1;
    s.tick();
    queued(s).0
}

/// The model's vectors of `texts` given for ask `id`.
fn embedded(s: &mut Session, id: u64, texts: &[String]) {
    s.apply(Event::Ai { done: AiDone::Embedded { id, vectors: texts.iter().map(|t| meaning_of(t)).collect(), error: None } });
}

/// The vectors in their file.
fn kept(s: &Session) -> Vectors {
    let store = flushed(s);
    let bytes = store.load_doc_bytes(MEMORY_VECTORS_DOC).unwrap().unwrap_or_default();
    vectors_from_bytes(&bytes).unwrap_or_default()
}

/// The record's last line for memory: its account, size and outcome.
fn memory_line(s: &Session) -> (Option<String>, u64, String) {
    let (_, e) = s.ai.log.iter().rev().find(|(_, e)| e.purpose == "memory").unwrap();
    (e.account.clone(), e.sent, e.outcome.clone())
}

/// The memories a recall gave: each one's text and whether meaning alone found it.
fn recalled_in(result: &str) -> Vec<(String, bool)> {
    let data = result.lines().nth(1).and_then(|l| serde_json::from_str::<Value>(l).ok()).unwrap_or_default();
    data["memories"]
        .as_array()
        .map(|all| all.iter().map(|m| (m["text"].as_str().unwrap_or_default().to_string(), m["byMeaning"] == true)).collect())
        .unwrap_or_default()
}

/// The facts are embedded a batch at a time, with a line in the record; a recall in other words
/// waits for its question's vector, then finds what's about it, marked as found by its meaning;
/// asked again, nothing waits.
#[test]
fn facts_are_embedded_and_recalled_by_their_meaning() {
    let (mut s, _) = ready("memory-vectors-recall");
    local_embedder(&mut s);
    for text in ["Ships on Tuesdays", "Invoices go out on the first of the month", "The studio closes for August"] {
        said_by_person(&mut s, text, false);
    }
    let asked = tick(&mut s);
    assert_eq!(asked.len(), 1, "one batch: {asked:?}");
    let (id, texts) = &asked[0];
    let mut sorted = texts.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        [
            "search_document: Invoices go out on the first of the month",
            "search_document: Ships on Tuesdays",
            "search_document: The studio closes for August"
        ],
        "with the words the model reads before what it finds"
    );
    let sent: usize = texts.iter().map(String::len).sum();
    assert_eq!(memory_line(&s), (None, sent as u64, "waiting".into()), "the person's own words: no account's mail");
    embedded(&mut s, *id, texts);
    assert_eq!(memory_line(&s).2, "answered");
    let v = kept(&s);
    assert_eq!(v.by_id.len(), 3, "kept");
    assert!(v.by_id.values().all(|f| f.parts.len() == DIMS));
    assert!(tick(&mut s).is_empty(), "nothing more to embed");

    let c = send(&mut s, None, "When do we deliver?", None);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("recall", json!({"query": "delivery day"}))]);
    let (asked, asks) = queued(&mut s);
    assert_eq!(asks, 0, "the recall waits");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, ["search_query: delivery day"], "the words the model reads before a question");
    assert_eq!(chat(&mut s, &c)["runs"][0]["state"], "waiting");
    assert_eq!(memory_line(&s).2, "waiting", "the question has its line too");
    embedded(&mut s, asked[0].0, &asked[0].1);
    let (q, asked) = question(&mut s);
    let said = &results(&asked)[0];
    // "delivery day" shares no word with any fact: its meaning alone finds the one about it.
    assert_eq!(recalled_in(said), [("Ships on Tuesdays".to_string(), true)], "{said}");
    calls(&mut s, q, "", &[("recall", json!({"query": "delivery day"}))]);
    let (asked, asks) = queued(&mut s);
    assert!(asked.is_empty() && asks == 1, "its vector is kept: answered at once");
}

/// A fact from an account whose mail goes only to a model on this computer is never sent to a
/// model elsewhere: it has no vector, and a recall finds it by its words alone. A model on this
/// computer chosen instead, every fact is embedded again by it.
#[test]
fn a_local_only_accounts_facts_are_embedded_only_by_a_local_model() {
    let (mut s, _) = ready("memory-vectors-local-only");
    embedder(&mut s, "text-embedding-3-small", "https://api.studio.example/v1");
    from_sample(&mut s, "Ships on Tuesdays", false);
    said_by_person(&mut s, "Invoices go out on the first of the month", false);
    let asked = tick(&mut s);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, ["Invoices go out on the first of the month"], "the sample account's fact isn't sent");
    embedded(&mut s, asked[0].0, &asked[0].1);
    assert!(tick(&mut s).is_empty(), "nor later");
    let ids: Vec<String> = kept(&s).by_id.keys().cloned().collect();
    assert_eq!(ids.len(), 1);

    send(&mut s, None, "What about Tuesdays?", None);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("recall", json!({"query": "Tuesdays"}))]);
    let (asked, _) = queued(&mut s);
    assert_eq!(asked.len(), 1, "the question holds no mail: it may go");
    embedded(&mut s, asked[0].0, &asked[0].1);
    let (_, asked) = question(&mut s);
    let said = &results(&asked)[0];
    assert_eq!(recalled_in(said), [("Ships on Tuesdays".to_string(), false)], "by its words: {said}");

    local_embedder(&mut s);
    let asked = tick(&mut s);
    assert_eq!(asked.len(), 1);
    let mut texts = asked[0].1.clone();
    texts.sort();
    assert_eq!(texts, ["search_document: Invoices go out on the first of the month", "search_document: Ships on Tuesdays"], "made again");
    assert_eq!(memory_line(&s).0.as_deref(), Some("sample"), "the record names the account");
    assert!(kept(&s).by_id.is_empty(), "the other model's vectors let go");
}

/// A recall in a chat holding mail its model may have, but search by meaning's model may not,
/// doesn't send its question there: it recalls by words.
#[test]
fn a_question_quoting_mail_the_model_may_not_have_isnt_sent() {
    let (mut s, _) = ready("memory-vectors-held");
    embedder(&mut s, "text-embedding-3-small", "https://api.studio.example/v1");
    said_by_person(&mut s, "Ships on Tuesdays", false);
    let asked = tick(&mut s);
    embedded(&mut s, asked[0].0, &asked[0].1);
    send(&mut s, None, "Anything about deliveries?", None);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("recall", json!({"query": "delivery"}))]);
    let (asked, asks) = queued(&mut s);
    assert!(asked.is_empty() && asks == 1, "nothing asked of the cloud model");
}

/// A fact changed is embedded again, alone; deleting everything deletes the vectors; a batch
/// that failed is tried again half an hour later.
#[test]
fn a_changed_fact_is_embedded_again_and_deleted_ones_lose_their_vectors() {
    let (mut s, _) = ready("memory-vectors-changes");
    local_embedder(&mut s);
    let ship = said_by_person(&mut s, "Ships on Tuesdays", false);
    said_by_person(&mut s, "Invoices go out on the first of the month", false);
    let asked = tick(&mut s);
    embedded(&mut s, asked[0].0, &asked[0].1);
    let before = kept(&s).by_id[&ship].mark.clone();
    assert_eq!(before, mark_of("Ships on Tuesdays"));

    s.run("memory.update", &json!({"id": ship, "text": "Ships on Wednesdays"})).unwrap();
    let asked = tick(&mut s);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, ["search_document: Ships on Wednesdays"], "the changed one alone");
    assert_eq!(kept(&s).by_id.len(), 1, "its old vector let go");
    s.apply(Event::Ai { done: AiDone::Embedded { id: asked[0].0, vectors: Vec::new(), error: Some("the server is down".into()) } });
    assert_eq!(memory_line(&s).2, "failed");
    assert!(tick(&mut s).is_empty(), "not at once");
    s.clock.now += 30 * 60;
    let asked = tick(&mut s);
    assert_eq!(asked.len(), 1, "half an hour later");
    embedded(&mut s, asked[0].0, &asked[0].1);
    assert_eq!(kept(&s).by_id.len(), 2);

    s.run("memory.clear", &json!({})).unwrap();
    assert!(kept(&s).by_id.is_empty(), "no vector outlives its fact");
}

/// The model behind the same name answers with vectors of another length (a server answering
/// with whatever model it has loaded): those kept go and the new ones are kept, so the others
/// are made again, and the same batch isn't asked for again each second.
#[test]
fn vectors_of_another_length_replace_those_kept() {
    let (mut s, _) = ready("memory-vectors-length");
    local_embedder(&mut s);
    said_by_person(&mut s, "Ships on Tuesdays", false);
    let asked = tick(&mut s);
    embedded(&mut s, asked[0].0, &asked[0].1);
    said_by_person(&mut s, "Invoices go out on the first of the month", false);
    let asked = tick(&mut s);
    assert_eq!(asked[0].1, ["search_document: Invoices go out on the first of the month"]);
    s.apply(Event::Ai { done: AiDone::Embedded { id: asked[0].0, vectors: vec![vec![0, 127, 0, 0]], error: None } });
    let v = kept(&s);
    assert_eq!(v.by_id.len(), 1, "the new one alone: {v:?}");
    assert!(v.by_id.values().all(|f| f.parts.len() == 4));
    let asked = tick(&mut s);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, ["search_document: Ships on Tuesdays"], "the other made again, not the same asked for again");
}

/// A deleted fact's vector goes even when nothing is embedded any more: with memory turned off,
/// or no model chosen for search by meaning.
#[test]
fn a_deleted_facts_vector_goes_with_nothing_to_embed_with() {
    let (mut s, _) = ready("memory-vectors-deleted");
    local_embedder(&mut s);
    let ship = said_by_person(&mut s, "Ships on Tuesdays", false);
    let bill = said_by_person(&mut s, "Invoices go out on the first of the month", false);
    said_by_person(&mut s, "The studio closes for August", false);
    let asked = tick(&mut s);
    embedded(&mut s, asked[0].0, &asked[0].1);
    assert_eq!(kept(&s).by_id.len(), 3);

    s.run("ai.memory", &json!({"on": false})).unwrap();
    s.run("memory.delete", &json!({"id": ship})).unwrap();
    assert!(tick(&mut s).is_empty(), "memory off: nothing embedded");
    assert!(!kept(&s).by_id.contains_key(&ship), "memory off: its vector went");

    s.run("ai.memory", &json!({"on": true})).unwrap();
    s.run("ai.use", &json!({"task": "meaning", "profile": ""})).unwrap();
    s.run("memory.delete", &json!({"id": bill})).unwrap();
    assert!(tick(&mut s).is_empty(), "no model: nothing embedded");
    assert_eq!(kept(&s).by_id.len(), 1, "no model: its vector went too");
}

/// A vector that comes for a fact deleted or changed meanwhile isn't kept.
#[test]
fn a_vector_for_a_fact_changed_meanwhile_isnt_kept() {
    let (mut s, _) = ready("memory-vectors-meanwhile");
    local_embedder(&mut s);
    let ship = said_by_person(&mut s, "Ships on Tuesdays", false);
    let asked = tick(&mut s);
    s.run("memory.update", &json!({"id": ship, "text": "Ships on Wednesdays"})).unwrap();
    embedded(&mut s, asked[0].0, &asked[0].1);
    assert!(kept(&s).by_id.is_empty());
}

/// The question's vector the model couldn't make: recalled by words, and the model is told why.
#[test]
fn a_question_not_embedded_is_recalled_by_its_words() {
    let (mut s, _) = ready("memory-vectors-failed");
    local_embedder(&mut s);
    said_by_person(&mut s, "Ships on Tuesdays", false);
    let asked = tick(&mut s);
    embedded(&mut s, asked[0].0, &asked[0].1);
    send(&mut s, None, "Tuesdays?", None);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("recall", json!({"query": "Tuesdays"}))]);
    let (asked, _) = queued(&mut s);
    s.apply(Event::Ai { done: AiDone::Embedded { id: asked[0].0, vectors: Vec::new(), error: Some("the server is down".into()) } });
    let (_, asked) = question(&mut s);
    let said = &results(&asked)[0];
    assert_eq!(recalled_in(said), [("Ships on Tuesdays".to_string(), false)], "{said}");
    assert!(said.contains("Recalled by their words alone") && said.contains("the server is down"), "{said}");
}

/// With a keychain, the vectors are sealed as memory is, and read back as MailCraft starts
/// again: nothing is embedded twice.
#[test]
fn with_a_keychain_the_vectors_are_sealed_and_read_back() {
    let (mut s, _) = ready("memory-vectors-sealed");
    let keychain = Arc::new(Keychain::default());
    s.lock_chats_with(keychain.clone());
    local_embedder(&mut s);
    said_by_person(&mut s, "Ships on Tuesdays", false);
    let asked = tick(&mut s);
    embedded(&mut s, asked[0].0, &asked[0].1);
    let store = flushed(&s);
    let bytes = store.load_doc_bytes(MEMORY_VECTORS_DOC).unwrap().unwrap();
    assert!(chat_seal::is_sealed(&bytes), "sealed");
    let prefs = s.prefs.clone();
    let mut again = reopen(&store, Some(&keychain));
    again.prefs = prefs;
    again.memory_load();
    assert!(tick(&mut again).is_empty(), "read back: nothing embedded again");
    // Read, not locked: a recall asks for its question's vector, which it does only where the
    // facts have vectors of this model.
    send(&mut again, None, "When do we deliver?", None);
    let (q, _) = question(&mut again);
    calls(&mut again, q, "", &[("recall", json!({"query": "delivery day"}))]);
    let (asked, _) = queued(&mut again);
    assert_eq!(asked.len(), 1, "the vectors are there to compare with");
}

/// The file is read as hostile input: an entry that can't be one is dropped alone, and what's
/// read is written and read back the same.
#[test]
fn the_vectors_file_is_read_entry_by_entry() {
    let mark = mark_of("Ships on Tuesdays");
    let file = json!({"version": 1, "model": "m", "byId": {
        "k0000000001": {"mark": mark, "parts": "7f00000000000000"},
        "k0000000002": {"mark": mark, "parts": "7f000000"},
        "k0000000003": {"mark": mark, "parts": "8000000000000000"},
        "k0000000004": {"mark": "zz", "parts": "7f00000000000000"},
        "k0000000005": {"mark": mark, "parts": "7g00000000000000"},
        "k0000000006": {"mark": mark, "parts": "7f0000000000000"},
        "k0000000007": {"mark": mark, "parts": "7f7f7f7f7f7f7f7f"},
        "bad": {"mark": mark, "parts": "7f00000000000000"},
        "k0000000008": {"mark": mark, "parts": "00007f0000000000"}}});
    let v = vectors_from_bytes(file.to_string().as_bytes()).unwrap();
    assert_eq!(v.model, "m");
    let ids: Vec<&str> = v.by_id.keys().map(String::as_str).collect();
    assert_eq!(ids, ["k0000000001", "k0000000008"], "another length, not a vector, a bad mark or id: dropped");
    assert_eq!(v.by_id["k0000000001"].parts, [127, 0, 0, 0, 0, 0, 0, 0]);
    let back = vectors_from_bytes(&serde_json::to_vec(&v).unwrap()).unwrap();
    assert_eq!(back, v, "written and read back the same");
    assert!(vectors_from_bytes(b"[1, 2]").is_none(), "not an object");
    assert_eq!(vectors_from_bytes(br#"{"model": 7}"#).unwrap(), Vectors::default());
}

/// Words and meaning together: a fact with both the words and the meaning first, one with the
/// meaning alone found and marked so, and without likeness it's recall by words.
#[test]
fn recall_merges_words_and_meaning() {
    let mut book = Book::default();
    let mut ids = HashMap::new();
    for text in ["Ships on Tuesdays", "Parcels go by courier", "Tuesdays are for invoices"] {
        let (b, fact) = added(&book, text, &assistant());
        book = b;
        ids.insert(text, fact.id);
    }
    let recall = Recall { query: "tuesdays".into(), kind: Some(Kind::Business), scope: None, limit: 10 };
    let likeness: HashMap<String, i32> =
        [("Ships on Tuesdays", 127 * 127), ("Parcels go by courier", 127 * 100)].map(|(t, l)| (ids[t].clone(), l)).into_iter().collect();
    let (found, by_meaning) = recalled_by_meaning(&book, &recall, |_| true, &likeness);
    let mut texts: Vec<&str> = found.iter().map(|f| f.text.as_str()).collect();
    assert_eq!(texts.first(), Some(&"Ships on Tuesdays"), "on both lists: first");
    // Each of the others second on one list: they tie.
    texts[1..].sort();
    assert_eq!(texts, ["Ships on Tuesdays", "Parcels go by courier", "Tuesdays are for invoices"]);
    assert_eq!(by_meaning.into_iter().collect::<Vec<_>>(), [ids["Parcels go by courier"].as_str()]);
    let words: Vec<&str> = recalled(&book, &recall, |_| true).iter().map(|f| f.text.as_str()).collect();
    assert_eq!(words.len(), 2, "by words alone: {words:?}");
    let (hidden, _) = recalled_by_meaning(&book, &recall, |f| f.id != ids["Parcels go by courier"], &likeness);
    assert_eq!(hidden.len(), 2, "what the model may not read isn't found by meaning either");
}
