//! Evals: question sets run against the assistant on the sample mailbox, never real mail, each
//! graded by checks on the tools it called, what they found, the changes it proposed and its
//! answer, and, when asked, by a model judging the answer against the question's rubric. How
//! to run them is in `docs/evals.md`.
//!
//! In the test suite each question's model is scripted (the answers its set gives, its tool
//! calls made by the engine's own tools): what's checked is that MailCraft's tools find what
//! the question needs and its proposals are made. A real model is asked only when the person
//! runs it by name:
//!
//! ```text
//! MAILCRAFT_EVAL_MODEL="http://localhost:11434 gemma4:12b" \
//!   cargo test -p mailcraft-cli --release evals::tests::real -- --ignored --nocapture
//! ```

use super::*;
use mailcraft_engine::model::{AiAnswer, AiChat, AiDone, AiEndpoint, AiToolCall, AiWork};
use std::collections::VecDeque;

mod grading;
mod report;

use grading::Checks;
use report::Outcome;

/// The question sets kept with MailCraft.
const SETS: &[&str] = &[include_str!("../evals/assistant.json")];
/// How long one question may take with a real model.
const QUESTION_WAIT: Duration = Duration::from_secs(10 * 60);
/// The most questions a scripted run answers, past which it's taken to loop.
const SCRIPTED_MOST: usize = 32;
/// The most a judge writes.
const JUDGE_TOKENS: u32 = 200;

/// A question of a set: what's asked, how it's graded, and the scripted model's answers.
struct Question {
    id: String,
    ask: String,
    checks: Checks,
    judge: Option<String>,
    scripted: Vec<Value>,
}

/// A question set read: its name and questions. One that doesn't read is an error, so a set
/// isn't skipped unnoticed.
fn set_of(text: &str) -> Result<(String, Vec<Question>), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("a question set isn't JSON: {e}"))?;
    let name = v["name"].as_str().ok_or("a question set has no name")?.to_string();
    let mut questions = Vec::new();
    for q in v["questions"].as_array().ok_or("a question set has no questions")? {
        let id = q["id"].as_str().ok_or("a question has no id")?.to_string();
        let ask = q["ask"].as_str().ok_or_else(|| format!("{id}: no `ask`"))?.to_string();
        let checks = Checks::of(&q["checks"]).map_err(|e| format!("{id}: {e}"))?;
        let judge = q["judge"].as_str().map(str::to_string);
        let scripted = q["scripted"].as_array().cloned().unwrap_or_default();
        questions.push(Question { id, ask, checks, judge, scripted });
    }
    Ok((name, questions))
}

/// A copy of MailCraft on the sample mailbox, alone in a folder of its own, asking the model
/// `profile` (ai.saveProfile's params) with the sample's mail allowed to go `reach`.
fn open(name: &str, profile: Value, reach: &str) -> Result<(Session, Store, std::path::PathBuf), String> {
    let dir = std::env::temp_dir().join(format!("mailcraft-evals-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).map_err(|e| e.to_string())?;
    let c = clock();
    mailcraft_engine::sample::seed_if_empty_at(&store, c.now, i64::from(c.offset)).map_err(|e| e.to_string())?;
    let mut s = Session::open(Some(store.clone()), c);
    let id = s.run("ai.saveProfile", &profile).map_err(|e| e.to_string())?["id"].as_str().unwrap_or_default().to_string();
    s.run("ai.use", &json!({"task": "chat", "profile": id})).map_err(|e| e.to_string())?;
    let accounts: Vec<String> = s.accounts.iter().map(|a| a.config.id.clone()).collect();
    for a in accounts {
        s.run("ai.allow", &json!({"account": a, "reach": reach})).map_err(|e| e.to_string())?;
    }
    Ok((s, store, dir))
}

/// The chat `chat` as `assistant.chat` shows it.
fn shown(s: &mut Session, chat: &str) -> Value {
    s.run("assistant.chat", &json!({"chat": chat})).map(|v| v["chat"].clone()).unwrap_or_default()
}

/// `input` with `$first` (the first message the chat's last find gave, as the tools name it)
/// and `$found` (all of them) put in.
fn filled(input: &Value, chat: &Value) -> Value {
    let found: Vec<String> = chat["runs"]
        .as_array()
        .and_then(|runs| runs.iter().rev().find_map(|r| r["messages"].as_array().filter(|m| !m.is_empty())))
        .map(|m| {
            m.iter()
                .filter_map(Value::as_str)
                .map(|id| mailcraft_engine::assistant_message_link(id).replace(mailcraft_engine::ASSISTANT_LINK, ""))
                .collect()
        })
        .unwrap_or_default();
    match input {
        Value::String(s) if s == "$first" => found.first().map_or(Value::Null, |f| json!(f)),
        Value::String(s) if s == "$found" => json!(found),
        Value::Array(a) => Value::Array(a.iter().map(|v| filled(v, chat)).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), filled(v, chat))).collect()),
        other => other.clone(),
    }
}

/// The scripted model's answer `said` (`text`, `calls`), its calls numbered from `n`.
fn scripted_answer(said: &Value, chat: &Value, n: usize) -> AiAnswer {
    let calls = said["calls"].as_array().cloned().unwrap_or_default();
    let calls = calls
        .iter()
        .enumerate()
        .map(|(i, c)| AiToolCall {
            id: format!("call_{}", n + i),
            name: c["name"].as_str().unwrap_or_default().to_string(),
            input: filled(&c["input"], chat),
        })
        .collect();
    AiAnswer { text: said["text"].as_str().unwrap_or_default().to_string(), calls, ..AiAnswer::default() }
}

/// The questions the session queued for the model, by id.
fn asked(s: &mut Session) -> Vec<u64> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Ask { id, .. } } => Some(id),
            _ => None,
        })
        .collect()
}

/// Question `q` asked in a chat of its own, the model answering as its set scripts it.
fn run_scripted(s: &mut Session, q: &Question) -> Outcome {
    let mut o = Outcome { id: q.id.clone(), ..Outcome::default() };
    let chat = match s.run("assistant.send", &json!({"text": q.ask})) {
        Ok(v) => v["chat"].as_str().unwrap_or_default().to_string(),
        Err(e) => return Outcome { failed: vec![format!("not asked: {e}")], ..o },
    };
    let mut script: VecDeque<Value> = q.scripted.iter().cloned().collect();
    let mut n = 0;
    for _ in 0..SCRIPTED_MOST {
        let ids = asked(s);
        if ids.is_empty() {
            break;
        }
        for id in ids {
            let now = shown(s, &chat);
            let said = script.pop_front().unwrap_or_else(|| json!({"text": ""}));
            let answer = scripted_answer(&said, &now, n);
            n += answer.calls.len();
            o.asks += 1;
            s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
        }
    }
    let chat = shown(s, &chat);
    o.calls = chat["runs"].as_array().map_or(0, Vec::len);
    o.failed = q.checks.failed(&chat);
    o
}

/// The real model asked, from `MAILCRAFT_EVAL_MODEL` ("<address> <model> [api]"); with
/// `MAILCRAFT_EVAL_JUDGE` the same for the judge. One not on this computer or its network only
/// with `MAILCRAFT_EVAL_CLOUD=1`, its key from `MAILCRAFT_EVAL_KEY`.
struct Real {
    url: String,
    model: String,
    api: String,
}

fn real_of(var: &str) -> Result<Option<Real>, String> {
    let Ok(v) = std::env::var(var) else { return Ok(None) };
    real_from(var, &v, std::env::var("MAILCRAFT_EVAL_CLOUD").as_deref() == Ok("1")).map(Some)
}

/// The model `value` names (`var`'s); one elsewhere than this computer or its network only
/// when `cloud` allows it.
fn real_from(var: &str, value: &str, cloud: bool) -> Result<Real, String> {
    let mut words = value.split_whitespace();
    let (Some(url), Some(model)) = (words.next(), words.next()) else { return Err(format!("{var}: \"<address> <model> [api]\"")) };
    let api = words.next().unwrap_or("ollama").to_string();
    if !mailcraft_engine::ai_url_is_local(url) && !cloud {
        return Err(format!("{var}: {url} isn't on this computer or its network; set MAILCRAFT_EVAL_CLOUD=1 to ask it"));
    }
    Ok(Real { url: url.into(), model: model.into(), api })
}

/// Question `q` asked of the real model, followed until the chat stops; judged by `judge`
/// against its rubric, when there's one.
fn run_real(s: &mut Session, pool: &mut Pool, q: &Question, judge: Option<&Real>) -> Outcome {
    let mut o = Outcome { id: q.id.clone(), ..Outcome::default() };
    let start = Instant::now();
    let chat = match s.run("assistant.send", &json!({"text": q.ask})) {
        Ok(v) => v["chat"].as_str().unwrap_or_default().to_string(),
        Err(e) => return Outcome { failed: vec![format!("not asked: {e}")], ..o },
    };
    let mut ended = false;
    for j in s.take_jobs() {
        pool.submit(j);
    }
    while !ended && start.elapsed() < QUESTION_WAIT {
        let Some(e) = pool.wait(Duration::from_millis(250)) else { continue };
        if let Event::Ai { done: AiDone::Answered { answer: Some(a), .. } } = &e {
            o.asks += 1;
            o.tokens += a.input_tokens.unwrap_or(0) + a.output_tokens.unwrap_or(0);
        }
        s.apply(e);
        for j in s.take_jobs() {
            pool.submit(j);
        }
        let v = s.run("assistant.chat", &json!({"chat": chat})).unwrap_or_default();
        let waiting = v["chat"]["runs"].as_array().is_some_and(|r| r.iter().any(|r| r["state"] == "waiting"));
        ended = !v["asking"].as_bool().unwrap_or(false) && !waiting;
    }
    let chat = shown(s, &chat);
    o.calls = chat["runs"].as_array().map_or(0, Vec::len);
    o.failed = q.checks.failed(&chat);
    if !ended {
        o.failed.push("timed out".into());
    }
    if let (Some(j), Some(rubric)) = (judge, &q.judge) {
        let endpoint = AiEndpoint { api: api_of(&j.api), url: j.url.clone(), model: j.model.clone() };
        let question = grading::judge_question(rubric, &q.ask, &grading::answer_of(&chat));
        let key = std::env::var("MAILCRAFT_EVAL_KEY").ok();
        let said = mailcraft_net::ai::ask(&endpoint, key.as_deref(), &AiChat::ask(grading::JUDGE_SYSTEM, &question, JUDGE_TOKENS));
        match said.map_err(|e| e.to_string()).and_then(|a| grading::verdict(&a.text)) {
            Ok(()) => {}
            Err(e) => o.failed.push(e),
        }
    }
    o
}

fn api_of(word: &str) -> mailcraft_engine::model::AiApi {
    serde_json::from_value(json!(word)).unwrap_or(mailcraft_engine::model::AiApi::Ollama)
}

/// Every bundled set (or the one in the file `MAILCRAFT_EVAL_SET` names), each run by `run`.
fn sets() -> Result<Vec<(String, Vec<Question>)>, String> {
    match std::env::var("MAILCRAFT_EVAL_SET") {
        Ok(path) => Ok(vec![set_of(&std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?)?]),
        Err(_) => SETS.iter().map(|t| set_of(t)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every bundled set reads, and passes with its scripted model: MailCraft's tools find what
    /// each question needs, and its proposals are made.
    #[test]
    fn every_set_passes_against_its_scripted_model() {
        for (name, questions) in sets().unwrap_or_else(|e| panic!("{e}")) {
            let profile = json!({"name": "Scripted", "api": "openAi", "url": "http://localhost:11434/v1", "model": "scripted"});
            let (mut s, _, dir) = open(&name, profile, "local").unwrap_or_else(|e| panic!("{e}"));
            let outcomes: Vec<Outcome> = questions.iter().map(|q| run_scripted(&mut s, q)).collect();
            let _ = std::fs::remove_dir_all(dir);
            let failed: Vec<&Outcome> = outcomes.iter().filter(|o| !o.passed()).collect();
            assert!(failed.is_empty(), "{}", report::lines(&name, &outcomes).join("\n"));
        }
    }

    /// The checks catch an answer that's wrong, a tool not called, and a change not proposed.
    #[test]
    fn a_wrong_run_fails_its_checks() {
        let (name, mut questions) = set_of(SETS[0]).unwrap_or_else(|e| panic!("{e}"));
        let profile = json!({"name": "Scripted", "api": "openAi", "url": "http://localhost:11434/v1", "model": "scripted"});
        let (mut s, _, dir) = open(&format!("{name}-wrong"), profile, "local").unwrap_or_else(|e| panic!("{e}"));
        let q = questions.iter_mut().find(|q| q.id == "poster-order-number").unwrap_or_else(|| panic!("the question"));
        q.scripted = vec![json!({"text": "It's 1234."})];
        let o = run_scripted(&mut s, q);
        assert!(o.failed.iter().any(|f| f.contains("didn't call find_messages")), "{:?}", o.failed);
        assert!(o.failed.iter().any(|f| f.contains("the answer says none of")), "{:?}", o.failed);
        let q = questions.iter_mut().find(|q| q.id == "archive-poster-proof").unwrap_or_else(|| panic!("the question"));
        q.scripted = vec![json!({"text": "Done."})];
        let o = run_scripted(&mut s, q);
        assert!(o.failed.iter().any(|f| f.contains("didn't propose move_messages")), "{:?}", o.failed);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A check a set names that isn't one is refused, so it isn't passed unchecked.
    #[test]
    fn a_set_with_an_unknown_check_is_refused() {
        let set = r#"{"name": "x", "questions": [{"id": "a", "ask": "b", "checks": {"sayz": [["c"]]}}]}"#;
        assert!(set_of(set).err().is_some_and(|e| e.contains("no check `sayz`")));
    }

    /// A judge's PASS passes; anything else fails, saying what it said.
    #[test]
    fn a_judges_verdict_is_read() {
        assert!(grading::verdict("PASS: it gives 4471").is_ok());
        assert!(grading::verdict("  pass").is_ok());
        assert!(grading::verdict("FAIL: wrong number").is_err_and(|e| e.contains("wrong number")));
        assert!(grading::verdict("").is_err());
    }

    /// A run compared with one kept before says which questions broke and which were fixed.
    #[test]
    fn a_run_is_compared_with_one_kept_before() {
        let was = [Outcome { id: "a".into(), ..Outcome::default() }, Outcome { id: "b".into(), failed: vec!["x".into()], ..Outcome::default() }];
        let kept = report::to_json("s", "m", &was);
        let now = [Outcome { id: "a".into(), failed: vec!["y".into()], ..Outcome::default() }, Outcome { id: "b".into(), ..Outcome::default() }];
        assert_eq!(report::compared(&kept, &now), (vec!["a".to_string()], vec!["b".to_string()]));
    }

    /// A model elsewhere than this computer is asked only when the person says so; one here
    /// is Ollama's unless another format is named.
    #[test]
    fn a_cloud_model_needs_its_own_flag() {
        let var = "MAILCRAFT_EVAL_MODEL";
        assert!(real_from(var, "https://models.studio.example/v1 big openAi", false).is_err_and(|e| e.contains("MAILCRAFT_EVAL_CLOUD=1")));
        assert!(real_from(var, "https://models.studio.example/v1 big openAi", true).is_ok_and(|r| r.api == "openAi"));
        assert!(real_from(var, "http://localhost:11434 gemma4:12b", false).is_ok_and(|r| r.api == "ollama" && r.model == "gemma4:12b"));
        assert!(real_from(var, "http://localhost:11434", false).is_err());
    }

    /// The sets with a real model, run only by hand (`docs/evals.md`).
    #[test]
    #[ignore = "asks a real model, named in MAILCRAFT_EVAL_MODEL"]
    fn real() {
        let model = match real_of("MAILCRAFT_EVAL_MODEL") {
            Ok(Some(m)) => m,
            Ok(None) => return println!("MAILCRAFT_EVAL_MODEL isn't set: \"<address> <model> [api]\""),
            Err(e) => return println!("{e}"),
        };
        let judge = real_of("MAILCRAFT_EVAL_JUDGE").unwrap_or_else(|e| panic!("{e}"));
        let only: Vec<String> =
            std::env::var("MAILCRAFT_EVAL_ONLY").map(|v| v.split(',').map(|s| s.trim().to_string()).collect()).unwrap_or_default();
        let reach = if mailcraft_engine::ai_url_is_local(&model.url) { "local" } else { "any" };
        let mut kept = Vec::new();
        for (name, questions) in sets().unwrap_or_else(|e| panic!("{e}")) {
            let mut profile = json!({"name": "Evaluated", "api": model.api, "url": model.url, "model": model.model});
            if let Ok(key) = std::env::var("MAILCRAFT_EVAL_KEY") {
                profile["key"] = json!(key);
            }
            let (mut s, store, dir) = open(&name, profile, reach).unwrap_or_else(|e| panic!("{e}"));
            let mut pool = Pool::new(store, Arc::new(MemoryCredentials::default()));
            for j in s.take_jobs() {
                pool.submit(j);
            }
            let outcomes: Vec<Outcome> = questions
                .iter()
                .filter(|q| only.is_empty() || only.contains(&q.id))
                .map(|q| run_real(&mut s, &mut pool, q, judge.as_ref()))
                .collect();
            for line in report::lines(&name, &outcomes) {
                println!("{line}");
            }
            if let Ok(path) = std::env::var("MAILCRAFT_EVAL_BASELINE") {
                let before: Value = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
                let set_before = before.as_array().and_then(|all| all.iter().find(|r| r["set"] == name.as_str())).cloned().unwrap_or_default();
                let (broke, fixed) = report::compared(&set_before, &outcomes);
                println!("{name}\tbroke since {path}: {broke:?}\tfixed: {fixed:?}");
            }
            kept.push(report::to_json(&name, &model.model, &outcomes));
            let _ = std::fs::remove_dir_all(dir);
        }
        if let Ok(path) = std::env::var("MAILCRAFT_EVAL_OUT") {
            std::fs::write(&path, Value::Array(kept).to_string()).unwrap_or_else(|e| panic!("{path}: {e}"));
        }
    }
}
