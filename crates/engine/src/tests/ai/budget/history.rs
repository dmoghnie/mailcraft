//! What MailCraft's AI used, day by day: each answer kept by its day, model and feature, with
//! its tokens, those read from the server's cache and its cost; reported for today, this month
//! by day, and the months kept by month; kept across runs, the oldest months let go.

use super::*;
use crate::{AiFeature, UsageRange, Used};

/// A model with prices, which the sample's mail may go to.
fn priced(s: &mut Session) -> String {
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    let p = json!({"name": "Cloud", "api": "openAi", "url": "https://models.example/v1", "model": "large",
        "prices": {"read": 2_000_000, "written": 10_000_000}});
    let id = s.run("ai.saveProfile", &p).unwrap()["id"].as_str().unwrap().to_string();
    s.take_jobs();
    id
}

/// Question `id` answered: `read` tokens read, `cached` of them from the server's cache, 100
/// written.
fn answered(s: &mut Session, id: u64, read: u64, cached: u64) {
    let a =
        AiAnswer { text: "Done.".into(), input_tokens: Some(read), output_tokens: Some(100), cache_read_tokens: Some(cached), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(a), error: None } });
}

#[test]
fn spending_is_kept_by_day_model_and_feature() {
    let mut s = sample_session("ai-spending-history");
    let cloud = priced(&mut s);
    // A summary (reading), twice; a chat with the assistant, once.
    for _ in 0..2 {
        ask(&mut s, "What's new?").unwrap();
        let (id, ..) = asked(&mut s).pop().unwrap();
        answered(&mut s, id, 1_000, 600);
    }
    s.run("assistant.send", &json!({"text": "Hello"})).unwrap();
    let (id, ..) = asked(&mut s).pop().unwrap();
    answered(&mut s, id, 2_000, 0);
    let month = s.ai_usage_report(UsageRange::Month);
    // Each answer: 2 per million read, 10 per million written (in millionths).
    let summary = Used { asks: 2, tokens: 2_200, cached: 1_200, cost: 2 * (2_000 + 1_000) };
    assert_eq!(month.features.get(&AiFeature::Reading), Some(&summary));
    assert_eq!(month.features.get(&AiFeature::Chat), Some(&Used { asks: 1, tokens: 2_100, cached: 0, cost: 4_000 + 1_000 }));
    assert_eq!(month.profiles[&cloud].asks, 3);
    assert_eq!(month.all.tokens, 4_300);
    assert_eq!(month.times.len(), 1, "one day");
    assert_eq!(s.ai_usage_report(UsageRange::Today), month, "all of it today");
    let shown = s.run("ai.spending", &json!({"range": "month"})).unwrap();
    assert_eq!(shown["features"]["reading"]["cached"], 1_200, "{shown}");
    assert!(matches!(s.run("ai.spending", &json!({"range": "decade"})), Err(CmdError::Params(_))));

    // Kept across runs; another month is counted apart, and the year has both.
    s.take_jobs();
    s.store.clone().unwrap().flush_docs();
    let again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(s.clock.now, 0));
    assert_eq!(again.ai_usage_report(UsageRange::Month), month, "kept");
    let mut again = s;
    again.clock.now += 40 * 86_400;
    assert_eq!(again.ai_usage_report(UsageRange::Month).all, Used::default(), "a new month");
    ask(&mut again, "And now?").unwrap();
    let (id, ..) = asked(&mut again).pop().unwrap();
    answered(&mut again, id, 1_000, 0);
    let year = again.ai_usage_report(UsageRange::Year);
    assert_eq!(year.times.len(), 2, "by month: {:?}", year.times);
    assert_eq!(year.all.asks, 4);
    // Past the months kept, the oldest go.
    again.clock.now += crate::HISTORY_MONTHS * 31 * 86_400;
    ask(&mut again, "Much later?").unwrap();
    let (id, ..) = asked(&mut again).pop().unwrap();
    answered(&mut again, id, 1_000, 0);
    assert_eq!(again.ai_usage_report(UsageRange::Year).all.asks, 1, "only the newest month is left");
}

/// What each question was for is told apart as the person reads it.
#[test]
fn each_purpose_belongs_to_a_feature() {
    let cases = [
        ("assistant", AiFeature::Chat),
        ("automation", AiFeature::Automations),
        ("assistant script", AiFeature::Scripts),
        ("needs me", AiFeature::Triage),
        ("triage", AiFeature::Triage),
        ("spam check", AiFeature::SpamSweep),
        ("spam check: likeness to Junk", AiFeature::SpamSweep),
        ("writing a rule", AiFeature::Rules),
        ("a rule's question", AiFeature::Rules),
        ("drafting a reply", AiFeature::Writing),
        ("summary", AiFeature::Reading),
        ("digest", AiFeature::Digest),
        ("search by meaning", AiFeature::Meaning),
        ("test", AiFeature::Other),
    ];
    for (purpose, feature) in cases {
        assert_eq!(AiFeature::of_purpose(purpose), feature, "{purpose}");
    }
}

/// Every purpose a question is recorded with is listed, for the window to label each in its
/// language: a new one, not listed, would show in English as the record keeps it.
#[test]
fn every_purpose_a_question_is_recorded_with_is_listed() {
    fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
        let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok().map(|e| e.path())).collect();
        paths.sort();
        for p in paths {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            if p.is_dir() && name != "tests" {
                walk(&p, out);
            } else if name.ends_with(".rs") && name != "tests.rs" {
                out.push(std::fs::read_to_string(&p).unwrap());
            }
        }
    }
    let mut sources = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut sources);
    let mut found = Vec::new();
    for src in &sources {
        for line in src.lines() {
            let line = line.trim();
            // `const PURPOSE: &str = "…";` (an MCP server's sampling is its prefix, with the
            // server's name) and `purpose: "…".into()`.
            let constant = line.contains("PURPOSE: &str = \"") && !line.contains("SAMPLING_PURPOSE");
            let literal = (constant || line.starts_with("purpose: \"")).then(|| line.split('"').nth(1)).flatten();
            found.extend(literal.map(str::to_string));
        }
    }
    use crate::AboutKind;
    found.extend([AboutKind::Summary, AboutKind::Translation, AboutKind::Facts].map(|k| k.purpose().to_string()));
    assert!(found.len() > 15, "{found:?}");
    let missing: Vec<&String> = found.iter().filter(|p| !crate::AI_PURPOSES.contains(&p.as_str())).collect();
    assert!(missing.is_empty(), "not in AI_PURPOSES: {missing:?}");
}
