//! Skills: a chat begun with one has its instructions told the model and only its tools, asks
//! its model, its fallback too; MailCraft's own come first, kept, changed, turned off and
//! deleted by the person, junk refused.

use super::*;

mod switch;

fn skills(s: &mut Session) -> Vec<Value> {
    s.run("skill.list", &json!({})).unwrap()["skills"].as_array().cloned().unwrap_or_default()
}

fn begin(s: &mut Session, skill: &str, text: &str) -> Result<String, CmdError> {
    s.run("assistant.send", &json!({"skill": skill, "text": text})).map(|v| v["chat"].as_str().unwrap_or_default().to_string())
}

#[test]
fn a_chat_begun_with_a_skill_is_told_it_and_given_only_its_tools() {
    let mut s = ready("assistant-skills");
    let names: Vec<Value> = skills(&mut s).iter().map(|k| k["name"].clone()).collect();
    assert_eq!(names, [json!("Catch up"), json!("Tidy my Inbox"), json!("Answer what waits on me")], "MailCraft's own");

    // Said with nothing else, what's said is its name; it reads, and proposes nothing.
    let c = begin(&mut s, "Catch up", "").unwrap();
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("began this chat with the skill “Catch up”") && asked.system.contains("Change nothing."), "{}", asked.system);
    let tools: Vec<&str> = asked.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(tools.contains(&"find_messages") && !tools.contains(&"move_messages"), "{tools:?}");
    assert!(s.assistant_tool(&c, "move_messages").is_none() && s.assistant_tool(&c, "write_message").is_none(), "nor loaded");
    assert!(asked.turns[0].text.ends_with(")\n\nCatch up"), "{}", asked.turns[0].text);
    assert_eq!(chat(&mut s, &c)["chat"]["skill"], "Catch up");
    // It stays the chat's as it goes on.
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    let (_, again) = question(&mut s);
    assert!(again.system.contains("“Catch up”") && s.assistant_tool(&c, "move_messages").is_none());

    // One with every tool proposes changes; a chat without one is told none.
    let tidy = begin(&mut s, "Tidy my Inbox", "Mostly the newsletters").unwrap();
    let (_, asked) = question(&mut s);
    assert!(s.assistant_tool(&tidy, "move_messages").is_some());
    assert!(asked.turns[0].text.ends_with("Mostly the newsletters"));
    send(&mut s, None, "Hello");
    let (_, plain) = question(&mut s);
    assert!(!plain.system.contains("skill"), "{}", plain.system);

    // A skill begins a chat: not one going on, nor one that's off or not kept.
    assert!(matches!(s.run("assistant.send", &json!({"chat": c, "skill": "Catch up", "text": "x"})), Err(CmdError::Params(_))));
    s.run("skill.turn", &json!({"name": "Catch up", "on": false})).unwrap();
    for skill in ["Catch up", "Nothing like it"] {
        assert!(matches!(begin(&mut s, skill, ""), Err(CmdError::Params(_))), "{skill}");
    }
}

#[test]
fn a_skill_asks_its_model_and_its_fallback_is_told_it_too() {
    let mut s = ready("assistant-skill-model");
    let profile = |s: &mut Session, name: &str, fallback: &str| {
        let v = json!({"name": name, "api": "openAi", "url": "http://localhost:11434/v1", "model": name, "fallback": fallback});
        s.run("ai.saveProfile", &v).unwrap()["id"].as_str().unwrap().to_string()
    };
    let small = profile(&mut s, "small", "");
    let big = profile(&mut s, "big", &small);
    s.take_jobs();
    let mine = json!({"name": "Weekly review", "about": "The week's mail, in short", "instructions": "Sum up this week's mail by sender.", "tools": "reads", "profile": big});
    assert_eq!(s.run("skill.save", &mine).unwrap()["skill"]["tools"], "reads");
    let c = begin(&mut s, "Weekly review", "").unwrap();
    let (q, _, endpoint, first) = asked(&mut s).pop().expect("asked");
    assert_eq!(endpoint.model, "big", "its model");
    assert!(first.system.contains("Sum up this week's mail by sender."));
    assert_eq!(chat(&mut s, &c)["chat"]["profile"].as_str(), Some(big.as_str()));
    fail(&mut s, q, "network: connection refused");
    let (_, _, endpoint, again) = asked(&mut s).pop().expect("its fallback asked");
    assert_eq!(endpoint.model, "small");
    assert!(again.system.contains("Sum up this week's mail by sender.") && s.assistant_tool(&c, "move_messages").is_none(), "fitted with the skill");

    // A model chosen for the chat goes before the skill's.
    let v = s.run("assistant.send", &json!({"skill": "Weekly review", "text": "", "profile": small})).unwrap();
    assert_eq!(chat(&mut s, v["chat"].as_str().unwrap())["chat"]["profile"].as_str(), Some(small.as_str()));
}

#[test]
fn skills_are_kept_changed_turned_off_and_deleted_and_junk_is_refused() {
    let mut s = ready("assistant-skills-kept");
    let mine = json!({"name": "Invoices", "about": "Invoices found and filed", "instructions": "Find invoices and propose filing them in Finance."});
    s.run("skill.save", &mine).unwrap();
    // Renamed in its place; turned off, it's kept but not offered.
    let renamed = json!({"name": "Bills", "about": "Bills found and filed", "instructions": "Find bills.", "was": "Invoices"});
    s.run("skill.save", &renamed).unwrap();
    s.run("skill.turn", &json!({"name": "Tidy my Inbox", "on": false})).unwrap();
    s.run("skill.delete", &json!({"name": "Answer what waits on me"})).unwrap();
    let names = |s: &mut Session| skills(s).iter().map(|k| (k["name"].clone(), k["off"].as_bool().unwrap_or(false))).collect::<Vec<_>>();
    let now = names(&mut s);
    assert_eq!(now, [(json!("Catch up"), false), (json!("Tidy my Inbox"), true), (json!("Bills"), false)]);
    // Kept across runs.
    s.take_jobs();
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(s.clock.now, 0));
    assert_eq!(names(&mut again), now);

    let long = "x".repeat(crate::INSTRUCTIONS_MOST + 1);
    for bad in [
        json!({"name": "", "instructions": "x"}),
        json!({"name": "Two\nlines", "instructions": "x"}),
        json!({"name": "No instructions", "instructions": "  "}),
        json!({"name": "Long", "instructions": long}),
        json!({"name": "Tools", "instructions": "x", "tools": "some"}),
        json!({"name": "Model", "instructions": "x", "profile": "nope"}),
        json!({"name": "Model", "instructions": "x", "profile": 5}),
        // Renamed onto one kept already.
        json!({"name": "Catch up", "instructions": "x", "was": "Bills"}),
    ] {
        assert!(matches!(s.run("skill.save", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    for bad in [json!({"name": "Nothing like it", "on": true}), json!({"name": "Bills"})] {
        assert!(matches!(s.run("skill.turn", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    assert!(matches!(s.run("skill.delete", &json!({"name": "Nothing like it"})), Err(CmdError::Params(_))));
}
