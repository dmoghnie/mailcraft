//! Skills the model finds and follows itself (`use_skill`): named with what they do in the
//! tool, their instructions told once it switches; from a skill that only reads, a switch to one
//! that may propose changes waits for the person, as a change does.

use super::*;

/// The model's `use_skill` tool, as a question gave it.
fn use_skill(asked: &mailcraft_model::AiChat) -> Option<&mailcraft_model::AiTool> {
    asked.tools.iter().find(|t| t.name == "use_skill")
}

/// In a chat begun without one, the model sees the skills by name and what they do, not their
/// instructions; it switches to one at once, and is told its instructions from then on, with
/// its tools.
#[test]
fn the_model_finds_a_skill_and_follows_it() {
    let mut s = ready("assistant-skill-use");
    let c = send(&mut s, None, "What came in since yesterday?");
    let (q, asked) = question(&mut s);
    let tool = use_skill(&asked).unwrap();
    assert!(tool.description.contains("- Catch up (reads only): What came in since you last looked"), "{}", tool.description);
    assert_eq!(tool.schema["properties"]["name"]["enum"], json!(["Catch up", "Tidy my Inbox", "Answer what waits on me"]));
    assert!(!asked.system.contains("Change nothing.") && !tool.description.contains("Change nothing."), "instructions only once followed");
    calls(&mut s, q, "", &[("use_skill", json!({"name": "Catch up"}))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(!r.error && r.content.contains("follows the skill “Catch up” now"), "{}", r.content);
    assert!(asked.system.contains("This chat follows the skill “Catch up”") && asked.system.contains("Change nothing."), "{}", asked.system);
    assert!(!asked.tools.iter().any(|t| t.name == "move_messages"), "its tools only read");
    assert!(!use_skill(&asked).unwrap().description.contains("- Catch up"), "not offered the one it follows");
    let v = chat(&mut s, &c);
    assert_eq!((v["chat"]["skill"].as_str(), v["chat"]["skillSwitched"].as_bool()), (Some("Catch up"), Some(true)));
}

/// A chat begun with a skill that only reads never gets the tools that change by itself: the
/// switch to one that may propose changes waits for the person, declined it changes nothing,
/// and approved the chat follows it, with its tools.
#[test]
fn a_switch_out_of_a_skill_that_only_reads_is_a_proposal() {
    let mut s = ready("assistant-skill-switch");
    let c = s.run("assistant.send", &json!({"skill": "Catch up", "text": ""})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, asked) = question(&mut s);
    assert!(use_skill(&asked).is_some(), "offered while it only reads");
    calls(&mut s, q, "", &[("use_skill", json!({"name": "Tidy my Inbox"}))]);
    assert!(questions(&mut s).is_empty(), "it waits for the person");
    let v = chat(&mut s, &c);
    assert_eq!(v["waitsOnYou"], true);
    let run = &v["chat"]["runs"][0];
    assert_eq!(
        (run["state"].as_str(), run["what"].as_str()),
        (Some("proposed"), Some("Follow the skill “Tidy my Inbox”, which may propose changes"))
    );
    assert_eq!(v["chat"]["skill"], "Catch up", "not switched yet");
    s.run("assistant.decide", &json!({"chat": c, "approve": false})).unwrap();
    let (q, asked) = question(&mut s);
    assert!(asked.turns.last().unwrap().results[0].content.contains("declined"));
    assert!(!asked.tools.iter().any(|t| t.name == "move_messages"), "declined: it still only reads");
    assert_eq!(chat(&mut s, &c)["chat"]["skill"], "Catch up");
    calls(&mut s, q, "", &[("use_skill", json!({"name": "Tidy my Inbox"}))]);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0].content;
    assert!(r.starts_with("Approved. This chat follows the skill “Tidy my Inbox” now"), "{r}");
    assert!(asked.tools.iter().any(|t| t.name == "move_messages"), "its tools");
    assert!(asked.system.contains("This chat follows the skill “Tidy my Inbox”"), "{}", asked.system);
    assert_eq!(chat(&mut s, &c)["chat"]["skill"], "Tidy my Inbox");
}

/// A skill that's off, or isn't kept, isn't switched to; one turned off while its switch waits
/// isn't followed once approved.
#[test]
fn only_a_skill_thats_on_is_followed() {
    let mut s = ready("assistant-skill-off");
    let c = s.run("assistant.send", &json!({"skill": "Catch up", "text": ""})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    s.run("skill.turn", &json!({"name": "Answer what waits on me", "on": false})).unwrap();
    calls(&mut s, q, "", &[("use_skill", json!({"name": "Answer what waits on me"})), ("use_skill", json!({"name": "Nothing like it"}))]);
    let (q, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(results.iter().all(|r| r.error && r.content.contains("is on")), "{results:?}");
    assert!(!use_skill(&asked).unwrap().description.contains("Answer what waits on me"), "off: not offered");
    calls(&mut s, q, "", &[("use_skill", json!({"name": "Tidy my Inbox"}))]);
    s.run("skill.turn", &json!({"name": "Tidy my Inbox", "on": false})).unwrap();
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert_eq!(chat(&mut s, &c)["chat"]["skill"], "Catch up");
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(r.error && r.content.contains("no skill named Tidy my Inbox is on any more"), "{}", r.content);
}
