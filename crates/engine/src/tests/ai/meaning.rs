//! Search by meaning's passes: none till a model is chosen for it, and only where the account's
//! mail may go to that model; one at a time an account, again some minutes after it ends (half
//! an hour after it fails); stopped when the model changes or is taken off; what it sends
//! recorded and counted against the model's budget.

use super::*;
use mailcraft_store::search::Meanings;

/// A local embedding model, named `model`, chosen for search by meaning: its profile's id.
pub(super) fn embedding(s: &mut Session, model: &str) -> String {
    let v = json!({"name": model, "api": "openAi", "url": "http://localhost:11434/v1/", "model": model});
    let id = s.run("ai.saveProfile", &v).unwrap()["id"].as_str().unwrap().to_string();
    s.run("ai.use", &json!({"task": "meaning", "profile": id})).unwrap();
    id
}

/// What names `model`'s vectors, as [`embedding`] sets it up.
pub(super) fn model_name(model: &str) -> String {
    format!("OpenAi http://localhost:11434/v1 {model}")
}

/// A vector of `text`'s words, each counted in one of 256 parts chosen by the word: texts that
/// share words are alike.
pub(super) fn vector_of(text: &str) -> Vec<i8> {
    let mut v = vec![0.0_f32; 256];
    for w in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        v[(mailcraft_model::hash::fnv1a(w.to_lowercase().as_bytes()) % 256) as usize] += 1.0;
    }
    mailcraft_model::search::meaning::quantized(&v).unwrap()
}

/// Each sample message's vector, from its subject, kept as a pass keeps them.
pub(super) fn embed_the_sample(s: &mut Session, model: &str) {
    let store = s.store.clone().unwrap();
    let mut items = Vec::new();
    for f in store.load_folders("sample").unwrap() {
        for m in store.load_folder("sample", &f.path).unwrap().messages {
            items.push((mailcraft_store::search::meaning_identity(&m.key, &m.message_id, m.size), vector_of(&m.subject)));
        }
    }
    let mut m = Meanings::open(&store, "sample").unwrap();
    m.add(&store, "sample", &model_name(model), items).unwrap();
}

/// The passes asked for: each one's id, account, model and key's name.
fn passes(s: &mut Session) -> Vec<(u64, String, String, Option<String>)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Meaning { id, account, model, key, .. } } => Some((id, account, model, key)),
            _ => None,
        })
        .collect()
}

/// The passes stopped.
fn stops(s: &mut Session) -> Vec<u64> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Cancel { id } } => Some(id),
            _ => None,
        })
        .collect()
}

/// A second on, and the passes looked at.
fn tick(s: &mut Session) {
    s.clock.now += 1;
    s.tick();
}

fn report(s: &mut Session, id: u64, embedded: u64, sent: u64, finished: bool, error: Option<&str>) {
    let done = AiDone::Meaning { id, account: "sample".into(), embedded, total: 40, sent, finished, error: error.map(str::to_string) };
    s.apply(Event::Ai { done });
}

#[test]
fn mail_is_embedded_by_the_model_chosen_only_where_it_may_go() {
    let mut s = sample_session("meaning-passes");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut s, "Chat");
    s.take_jobs();
    tick(&mut s);
    assert!(passes(&mut s).is_empty(), "none chosen: the chat model isn't used for it");
    let cloudy = cloud(&mut s, "Cloud");
    s.run("ai.use", &json!({"task": "meaning", "profile": cloudy})).unwrap();
    tick(&mut s);
    assert!(passes(&mut s).is_empty(), "the account's mail goes only to local models");
    let e = s.run("ai.ask", &json!({"account": "sample", "question": "hi", "task": "meaning"})).unwrap_err();
    assert!(e.to_string().contains("chat, decision or vision"), "an embedding model answers no question: {e}");

    let nomic = embedding(&mut s, "nomic-embed-text");
    tick(&mut s);
    let p = passes(&mut s);
    assert_eq!(p.len(), 1);
    let (id, account, model, key) = p[0].clone();
    assert_eq!((account.as_str(), model, key), ("sample", model_name("nomic-embed-text"), None));
    tick(&mut s);
    assert!(passes(&mut s).is_empty(), "one at a time");
    report(&mut s, id, 10, 3_000, false, None);
    let progress = s.meaning_progress("sample").cloned().unwrap();
    assert_eq!((progress.embedded, progress.total, progress.running), (10, 40, true));
    let line = s.ai.log.back().map(|(_, e)| e.clone()).unwrap();
    assert_eq!(
        (line.purpose.as_str(), line.sent, line.account.as_deref(), line.outcome.as_str()),
        ("search by meaning", 3_000, Some("sample"), "waiting")
    );
    report(&mut s, id, 40, 1_500, true, None);
    let line = s.ai.log.back().map(|(_, e)| e.clone()).unwrap();
    assert_eq!((line.sent, line.outcome.as_str()), (4_500, "answered"), "one line a pass");
    assert_eq!(s.ai_used(&nomic), 1_500, "a token for every three bytes sent");
    assert!(!s.meaning_progress("sample").unwrap().running);

    // Again ten minutes on, for the mail that came.
    tick(&mut s);
    assert!(passes(&mut s).is_empty());
    s.clock.now += 600;
    tick(&mut s);
    let (id, ..) = passes(&mut s).remove(0);
    // Another model: the pass stops, and the next begins as it ends.
    embedding(&mut s, "mxbai-embed-large");
    tick(&mut s);
    assert_eq!(stops(&mut s), [id]);
    report(&mut s, id, 12, 0, true, Some("the question was stopped"));
    assert_eq!(s.meaning_progress("sample").unwrap().error, None, "stopped, not failed");
    tick(&mut s);
    let (id, _, model, _) = passes(&mut s).remove(0);
    assert_eq!(model, model_name("mxbai-embed-large"));
    // Failed: said, and tried again half an hour on.
    report(&mut s, id, 0, 0, true, Some("no such model or address"));
    assert_eq!(s.meaning_progress("sample").unwrap().error.as_deref(), Some("no such model or address"));
    s.clock.now += 600;
    tick(&mut s);
    assert!(passes(&mut s).is_empty());
    s.clock.now += 1_200;
    tick(&mut s);
    let (id, ..) = passes(&mut s).remove(0);
    // Taken off: it stops, and no other starts.
    s.run("ai.use", &json!({"task": "meaning", "profile": ""})).unwrap();
    tick(&mut s);
    assert_eq!(stops(&mut s), [id]);
    report(&mut s, id, 0, 0, true, Some("the question was stopped"));
    s.clock.now += 3_600;
    tick(&mut s);
    assert!(passes(&mut s).is_empty());
}

#[test]
fn a_pass_stops_once_its_model_used_its_budget() {
    let mut s = sample_session("meaning-budget");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let nomic = embedding(&mut s, "nomic-embed-text");
    let p = s.prefs.ai.profile(&nomic).cloned().unwrap();
    let v = json!({"id": p.id, "name": p.name, "api": "openAi", "url": p.endpoint.url, "model": p.endpoint.model, "budget": 1000});
    s.run("ai.saveProfile", &v).unwrap();
    s.take_jobs();
    tick(&mut s);
    let (id, ..) = passes(&mut s).remove(0);
    report(&mut s, id, 10, 3_003, false, None);
    assert_eq!(stops(&mut s), [id], "past its budget");
    report(&mut s, id, 10, 0, true, Some("the question was stopped"));
    s.clock.now += 3_600;
    tick(&mut s);
    assert!(passes(&mut s).is_empty(), "not again this month");
}

/// The model chosen for search by meaning answers no question: none chosen for questions, the
/// first other model does.
#[test]
fn questions_go_past_the_embedding_model() {
    let mut s = sample_session("meaning-not-asked");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    embedding(&mut s, "nomic-embed-text");
    local(&mut s, "Chat");
    s.take_jobs();
    ask(&mut s, "Who wrote?").unwrap();
    let q = asked(&mut s);
    assert_eq!(q.iter().map(|(_, _, e, _)| e.model.as_str()).collect::<Vec<_>>(), ["llama3.2"]);
}
