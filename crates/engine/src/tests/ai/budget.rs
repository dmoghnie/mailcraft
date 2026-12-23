//! A model's monthly budget, in tokens: each answer counted against its profile, as the server
//! said or estimated, and kept across runs; past it, questions go to its fallback or aren't
//! asked and say why, in the assistant too; a new month starts the count again.

use super::*;

mod history;

/// Question `id` answered, the server counting `tokens` in all.
fn answered(s: &mut Session, id: u64, tokens: u64) {
    let answer = AiAnswer { text: "Done.".into(), input_tokens: Some(tokens), output_tokens: Some(0), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
}

/// A profile's monthly budget: each answer's tokens counted against it (as the server said, or
/// estimated), and kept across runs; past it, questions go to its fallback, or aren't asked and
/// say why; a new month starts the count again.
#[test]
fn a_profile_past_its_monthly_budget_is_asked_no_more() {
    let mut s = sample_session("ai-budget");
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    let cloud = json!({"name": "Cloud", "api": "openAi", "url": "https://models.example/v1", "model": "large", "budget": 1000});
    let cloud = s.run("ai.saveProfile", &cloud).unwrap()["id"].as_str().unwrap().to_string();
    s.take_jobs();
    ask(&mut s, "What's new?").unwrap();
    let (id, ..) = asked(&mut s).pop().unwrap();
    let answer = AiAnswer { text: "Nothing.".into(), input_tokens: Some(700), output_tokens: Some(200), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    assert_eq!(s.ai_used(&cloud), 900);
    let settings = s.run("ai.settings", &json!({})).unwrap();
    assert_eq!((&settings["profiles"][0]["used"], &settings["profiles"][0]["overBudget"]), (&json!(900), &json!(false)));
    // Its server didn't count: a token for every three bytes, the question's and the answer's.
    ask(&mut s, "And?").unwrap();
    let (id, ..) = asked(&mut s).pop().unwrap();
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(AiAnswer { text: "x".repeat(300), ..AiAnswer::default() }), error: None } });
    assert!(s.ai_used(&cloud) >= 1000, "{}", s.ai_used(&cloud));
    let err = ask(&mut s, "Again?").unwrap_err();
    assert!(err.to_string().contains("monthly budget"), "{err}");
    assert!(asked(&mut s).is_empty(), "nothing sent past it");
    // With a fallback, it's asked instead.
    let local = local(&mut s, "Local");
    let mut changed = json!({"id": cloud, "name": "Cloud", "api": "openAi", "url": "https://models.example/v1", "model": "large", "fallback": local});
    s.run("ai.saveProfile", &changed).unwrap();
    s.take_jobs();
    ask(&mut s, "Again?").unwrap();
    assert_eq!(asked(&mut s).pop().unwrap().2.model, "llama3.2", "its fallback asked");
    // Kept across runs; counted again from a new month.
    s.take_jobs();
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(s.clock.now, 0));
    assert!(again.ai_used(&cloud) >= 1000, "kept");
    again.clock.now += 32 * 86_400;
    assert_eq!(again.ai_used(&cloud), 0, "a new month");
    // Raised or taken off, it's asked again.
    changed["budget"] = Value::Null;
    s.run("ai.saveProfile", &changed).unwrap();
    s.take_jobs();
    ask(&mut s, "Now?").unwrap();
    assert_eq!(asked(&mut s).pop().unwrap().2.model, "large");
}

/// The assistant: a chat goes to the chat model's fallback once it has used its budget, and one
/// whose model was chosen for it is refused, saying why.
#[test]
fn the_assistant_is_kept_within_a_models_budget() {
    let mut s = sample_session("ai-budget-assistant");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let small = json!({"name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "budget": 100});
    let small = s.run("ai.saveProfile", &small).unwrap()["id"].as_str().unwrap().to_string();
    s.take_jobs();
    let c = s.run("assistant.send", &json!({"text": "Hello"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, ..) = asked(&mut s).pop().expect("asked");
    answered(&mut s, q, 150);
    assert!(s.ai_over_budget(s.prefs.ai.profile(&small).unwrap()));
    let e = s.run("assistant.send", &json!({"chat": c, "text": "Again"})).unwrap_err().to_string();
    assert!(e.contains("Small has used its monthly budget"), "{e}");
    s.run("assistant.model", &json!({"chat": c, "profile": small})).unwrap();
    let e = s.run("assistant.send", &json!({"chat": c, "text": "Again"})).unwrap_err().to_string();
    assert!(e.contains("choose another model for this chat"), "{e}");
    assert!(asked(&mut s).is_empty(), "nothing sent past it");
    let big = local(&mut s, "Big");
    let fallback = json!({"id": small, "name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "fallback": big});
    s.run("ai.saveProfile", &fallback).unwrap();
    let other = s.run("assistant.send", &json!({"text": "Hello again"})).unwrap()["chat"].as_str().unwrap().to_string();
    assert!(!other.is_empty());
    assert_eq!(asked(&mut s).pop().expect("asked").2.model, "llama3.2", "its fallback");
}

/// Where a chat stopped by its model's own budget stands (fork issue 191): the cap that stopped
/// it, and the model it may go to instead, where one it falls back to has budget left and may
/// have the chat's mail.
#[test]
fn a_chat_past_its_models_budget_says_the_cap_and_what_it_may_fall_back_to() {
    let mut s = sample_session("ai-budget-standing");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let small = json!({"name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "budget": 100});
    let small = s.run("ai.saveProfile", &small).unwrap()["id"].as_str().unwrap().to_string();
    s.take_jobs();
    let c = s.run("assistant.send", &json!({"text": "Hello"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, ..) = asked(&mut s).pop().expect("asked");
    assert_eq!(s.chat_standing(&c).map(|x| x.end), Some(crate::ReplyEnd::Settled), "within its budget");
    answered(&mut s, q, 150);
    s.run("assistant.model", &json!({"chat": c, "profile": small})).unwrap();
    let cap = crate::BudgetUsed::MonthTokens(100);
    let none = crate::ReplyEnd::Budget { model: "Small".into(), budget: cap, fallback: None };
    assert_eq!(s.chat_standing(&c).map(|x| x.end), Some(none), "nothing it may fall back to");
    let big = local(&mut s, "Big");
    let fallback =
        json!({"id": small, "name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "budget": 100, "fallback": big});
    s.run("ai.saveProfile", &fallback).unwrap();
    let to = crate::ReplyEnd::Budget { model: "Small".into(), budget: cap, fallback: Some(big.clone()) };
    assert_eq!(s.chat_standing(&c).map(|x| x.end), Some(to), "the model it may go to instead is named");
    // Gone to it, the chat is asked again.
    s.run("assistant.model", &json!({"chat": c, "profile": big})).unwrap();
    assert_eq!(s.chat_standing(&c).map(|x| x.end), Some(crate::ReplyEnd::Settled));
}

/// A profile's budget for a day: counted beside its month's, past it the model is asked no
/// more that day, saying so, in the assistant too; the next day it's asked again while the
/// month's count goes on.
#[test]
fn a_profile_past_its_budget_for_today_waits_for_tomorrow() {
    let mut s = sample_session("ai-budget-day");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let small = json!({"name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "daily": 1000});
    let small = s.run("ai.saveProfile", &small).unwrap()["id"].as_str().unwrap().to_string();
    s.take_jobs();
    ask(&mut s, "What's new?").unwrap();
    let (id, ..) = asked(&mut s).pop().unwrap();
    answered(&mut s, id, 1200);
    let settings = s.run("ai.settings", &json!({})).unwrap();
    let p = &settings["profiles"][0];
    assert_eq!((&p["used"], &p["usedToday"], &p["overBudget"], &p["daily"]), (&json!(1200), &json!(1200), &json!(true), &json!(1000)));
    let err = ask(&mut s, "Again?").unwrap_err();
    assert!(err.to_string().contains("Small has used its budget for today"), "{err}");
    let e = s.run("assistant.send", &json!({"text": "Hello"})).unwrap_err().to_string();
    assert!(e.contains("Small has used its budget for today"), "{e}");
    assert!(asked(&mut s).is_empty(), "nothing sent past it");

    // Tomorrow, asked again; the month's count goes on, and today's begins again.
    s.clock.now += 86_400;
    assert_eq!((s.ai_used(&small), s.ai_used_today(&small)), (1200, 0));
    ask(&mut s, "And today?").unwrap();
    let (id, ..) = asked(&mut s).pop().expect("asked again");
    answered(&mut s, id, 300);
    assert_eq!((s.ai_used(&small), s.ai_used_today(&small)), (1500, 300));
    // Kept across runs.
    s.take_jobs();
    let again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(s.clock.now, 0));
    assert_eq!(again.ai_used_today(&small), 300);

    // A budget for a day is a number of tokens, or null for none.
    for bad in [json!("lots"), json!(0), json!(-5)] {
        let p = json!({"id": small, "name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "daily": bad});
        assert!(matches!(s.run("ai.saveProfile", &p), Err(CmdError::Params(_))), "{bad}");
    }
    let none = json!({"id": small, "name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "daily": null});
    s.run("ai.saveProfile", &none).unwrap();
    assert_eq!(s.prefs.ai.profile(&small).and_then(|p| p.daily), None);
}

/// Amounts as typed and shown: exactly, in millionths, with a point or a comma; anything else
/// refused. A price is for a million tokens, and an answer's cost is rounded up.
#[test]
fn amounts_are_read_and_said_exactly_and_costs_rounded_up() {
    use crate::{AiPrices, AiTokens, MONEY_MOST, money_of_text, money_said};
    for (typed, millionths) in [("2.5", 2_500_000), ("2,50", 2_500_000), (".075", 75_000), ("5.", 5_000_000), (" 0.000001 ", 1), ("0", 0)] {
        assert_eq!(money_of_text(typed), Some(millionths), "{typed}");
    }
    for bad in ["", ".", "-1", "1e3", "1.0000001", "1,000.50", "ten", "1 000", "1000000001"] {
        assert_eq!(money_of_text(bad), None, "{bad}");
    }
    assert_eq!(money_of_text("1000000000"), Some(MONEY_MOST));
    for (millionths, said) in [(2_500_000, "2.50"), (75_000, "0.075"), (0, "0.00"), (1, "0.000001"), (1_234_567, "1.234567"), (12_000_000, "12.00")] {
        assert_eq!(money_said(millionths), said);
        assert_eq!(money_of_text(said), Some(millionths), "read back");
    }
    let t = |read: u64, written: u64| AiTokens { read, written, ..AiTokens::default() };
    let prices = AiPrices { read: 3_000_000, written: 15_000_000, ..AiPrices::default() };
    assert_eq!(prices.cost(t(1_000_000, 0)), 3_000_000);
    assert_eq!(prices.cost(t(300, 100)), 900 + 1500);
    assert_eq!(AiPrices { read: 150_000, ..AiPrices::default() }.cost(t(1, 0)), 1, "a part of a millionth is counted whole");
    let most = AiPrices { read: MONEY_MOST, written: MONEY_MOST, cache_read: Some(MONEY_MOST), cache_written: Some(MONEY_MOST) };
    let all = AiTokens { read: u64::MAX, cache_read: u64::MAX / 2, cache_written: u64::MAX / 2, written: u64::MAX };
    assert_eq!((most.cost(all), most.counted(all)), (u64::MAX, u64::MAX), "never wraps");
}

/// A cache's tokens are priced at the cache's prices, or the price read where none is given;
/// and a budget counts them at what they cost beside a token read.
#[test]
fn a_caches_tokens_cost_and_count_at_its_prices() {
    use crate::{AiPrices, AiTokens};
    // 1,000 read in all: 800 from the cache, 100 into it, 100 past it; 50 written.
    let t = AiTokens { read: 1_000, cache_read: 800, cache_written: 100, written: 50 };
    let cached = AiPrices { read: 4_000_000, written: 20_000_000, cache_read: Some(400_000), cache_written: Some(5_000_000) };
    assert_eq!(cached.cost(t), 100 * 4 + 800 * 4 / 10 + 100 * 5 + 50 * 20);
    assert_eq!(cached.counted(t), 100 + 80 + 125 + 50, "a token from the cache counts a tenth, one into it a quarter more");
    let plain = AiPrices { cache_read: None, cache_written: None, ..cached };
    assert_eq!((plain.cost(t), plain.counted(t)), (1_000 * 4 + 50 * 20, 1_050), "none given: as a token read");
    let free = AiPrices { read: 0, ..cached };
    assert_eq!(free.counted(t), 1_050, "nothing to weigh them against: whole");
}

/// What a model read from its provider's cache is counted apart, and its price set; a budget
/// counts it at that price, the money at it too.
#[test]
fn cached_tokens_are_kept_apart_and_counted_at_their_price() {
    let mut s = sample_session("ai-cached");
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    let claude = json!({"name": "Claude", "api": "anthropic", "url": "https://models.example/v1", "model": "large",
        "prices": {"read": 4_000_000, "written": 20_000_000, "cacheRead": 400_000, "cacheWritten": null}});
    let claude = s.run("ai.saveProfile", &claude).unwrap()["id"].as_str().unwrap().to_string();
    s.take_jobs();
    ask(&mut s, "What's new?").unwrap();
    let (id, ..) = asked(&mut s).pop().unwrap();
    let answer = AiAnswer {
        text: "Nothing.".into(),
        input_tokens: Some(10_000),
        cache_read_tokens: Some(9_000),
        cache_write_tokens: Some(500),
        output_tokens: Some(100),
        ..AiAnswer::default()
    };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    assert_eq!(s.ai_used(&claude), 500 + 900 + 500 + 100);
    assert_eq!(s.ai_cost(&claude), 500 * 4 + 9_000 * 4 / 10 + 500 * 4 + 100 * 20);
    let p = &s.run("ai.settings", &json!({})).unwrap()["profiles"][0];
    assert_eq!((&p["cacheRead"], &p["cacheWritten"], &p["prices"]["cacheRead"]), (&json!(9_000), &json!(500), &json!(400_000)));
    assert!(p["prices"].get("cacheWritten").is_none(), "{p}");
    let bad = json!({"id": claude, "name": "Claude", "api": "anthropic", "url": "https://models.example/v1", "model": "large",
        "prices": {"read": 1, "written": 1, "cacheRead": "cheap"}});
    assert!(s.run("ai.saveProfile", &bad).unwrap_err().to_string().contains("cacheRead"));
}

/// What a priced model's answers cost, counted against its limits for a month and a day: past
/// either, it's asked no more (its fallback is), saying which; kept across runs, the day's
/// starting again the next day and the month's the next month. A model without prices has its
/// tokens counted alone.
#[test]
fn a_profile_past_its_spending_limits_is_asked_no_more() {
    let mut s = sample_session("ai-spending");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    // 2.00 a million read, 10.00 a million written; 0.01 a month, 0.002 a day.
    let small = json!({"name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small",
        "prices": {"read": 2_000_000, "written": 10_000_000}, "spendMonth": 10_000, "spendDay": 2_000});
    let small = s.run("ai.saveProfile", &small).unwrap()["id"].as_str().unwrap().to_string();
    let free = local(&mut s, "Free");
    s.take_jobs();
    ask(&mut s, "What's new?").unwrap();
    let (id, ..) = asked(&mut s).pop().unwrap();
    let answer = AiAnswer { text: "Nothing.".into(), input_tokens: Some(300), output_tokens: Some(100), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    assert_eq!((s.ai_cost(&small), s.ai_cost_today(&small)), (1_600, 1_600), "300 × 2 + 100 × 10 millionths");
    let settings = s.run("ai.settings", &json!({})).unwrap();
    let p = &settings["profiles"][0];
    assert_eq!(
        (&p["cost"], &p["costToday"], &p["overBudget"], &p["prices"]["written"]),
        (&json!(1600), &json!(1600), &json!(false), &json!(10_000_000))
    );
    ask(&mut s, "And?").unwrap();
    let (id, ..) = asked(&mut s).pop().unwrap();
    answered(&mut s, id, 300);
    assert_eq!(s.ai_cost_today(&small), 2_200);
    let err = ask(&mut s, "Again?").unwrap_err().to_string();
    assert!(err.contains("Small has used its spending limit for today"), "{err}");
    let e = s.run("assistant.send", &json!({"text": "Hello"})).unwrap_err().to_string();
    assert!(e.contains("Small has used its spending limit for today"), "{e}");
    assert!(asked(&mut s).is_empty(), "nothing sent past it");

    // The next day it's asked again, until the month's is spent; then its fallback is.
    s.clock.now += 86_400;
    assert_eq!((s.ai_cost(&small), s.ai_cost_today(&small)), (2_200, 0));
    ask(&mut s, "Today?").unwrap();
    let (id, ..) = asked(&mut s).pop().expect("asked again");
    answered(&mut s, id, 4_000);
    assert_eq!(s.ai_cost(&small), 10_200);
    let fallback = json!({"id": small, "name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "fallback": free, "spendDay": null});
    s.run("ai.saveProfile", &fallback).unwrap();
    s.take_jobs();
    assert_eq!(s.prefs.ai.profile(&small).and_then(|p| p.spend_month), Some(10_000), "kept when not given");
    ask(&mut s, "Again?").unwrap();
    let (id, _, endpoint, _) = asked(&mut s).pop().unwrap();
    assert_eq!(endpoint.model, "llama3.2", "its fallback asked");
    answered(&mut s, id, 500);
    assert_eq!((s.ai_used(&free), s.ai_cost(&free)), (500, 0), "no prices: its tokens counted alone");

    // Kept across runs; a new month starts again.
    s.take_jobs();
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(s.clock.now, 0));
    assert_eq!(again.ai_cost(&small), 10_200, "kept");
    again.clock.now += 32 * 86_400;
    assert_eq!(again.ai_cost(&small), 0, "a new month");
}

/// Prices are two numbers of millionths, or null; a spending limit is a number of millionths
/// from 1, or null for none. Anything else is refused, and nothing changes.
#[test]
fn prices_and_spending_limits_are_numbers_or_null() {
    let mut s = sample_session("ai-spending-params");
    let base = json!({"name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"});
    let id = s.run("ai.saveProfile", &base).unwrap()["id"].as_str().unwrap().to_string();
    let with = |key: &str, v: Value| {
        let mut p = base.clone();
        p["id"] = json!(id);
        p[key] = v;
        p
    };
    for bad in [
        json!({"read": 1}),
        json!({"read": -1, "written": 2}),
        json!({"read": "2.50", "written": 1}),
        json!("cheap"),
        json!({"read": crate::MONEY_MOST + 1, "written": 0}),
    ] {
        assert!(matches!(s.run("ai.saveProfile", &with("prices", bad.clone())), Err(CmdError::Params(_))), "{bad}");
    }
    for key in ["spendMonth", "spendDay", "spendReply"] {
        for bad in [json!(0), json!(-5), json!(2.5), json!("lots"), json!(crate::MONEY_MOST + 1)] {
            assert!(matches!(s.run("ai.saveProfile", &with(key, bad.clone())), Err(CmdError::Params(_))), "{key} {bad}");
        }
    }
    assert_eq!(s.prefs.ai.profile(&id).map(|p| (p.prices, p.spend_month)), Some((None, None)), "nothing changed");
    s.run("ai.saveProfile", &with("prices", json!({"read": 0, "written": 0}))).unwrap();
    s.run("ai.saveProfile", &with("spendReply", json!(500_000))).unwrap();
    let p = s.prefs.ai.profile(&id).unwrap();
    assert_eq!((p.prices.map(|p| p.read), p.spend_reply), (Some(0), Some(500_000)), "a free model, and both kept");
    s.run("ai.saveProfile", &with("prices", Value::Null)).unwrap();
    assert_eq!(s.prefs.ai.profile(&id).and_then(|p| p.prices), None);
}

/// What each chat's replies cost today, by chat, for the Agents board: a priced model's answer
/// counted in its chat, nothing for a chat whose model has no prices, none the next day.
#[test]
fn a_chats_cost_today_is_its_replies_since_midnight() {
    let mut s = sample_session("ai-chat-cost-today");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let small = json!({"name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small",
        "prices": {"read": 2_000_000, "written": 10_000_000}});
    s.run("ai.saveProfile", &small).unwrap();
    s.take_jobs();
    let chat = s.run("assistant.send", &json!({"text": "What's new?"})).unwrap()["chat"].as_str().unwrap().to_string();
    let id = s.ai.assistant.asking(&chat).expect("asked");
    let answer = AiAnswer { text: "Nothing.".into(), input_tokens: Some(300), output_tokens: Some(100), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    assert_eq!(s.ai_cost_today_by_chat().get(chat.as_str()), Some(&1_600), "300 × 2 + 100 × 10 millionths");
    s.clock.now += 86_400;
    assert!(s.ai_cost_today_by_chat().is_empty(), "yesterday's isn't today's");
}
