//! What a kept script takes, as a contract: each thing's JSON type and whether it's needed,
//! told the model as its tool's schema, and checked as it's called; a kind that isn't one
//! refused as it's kept.

use super::*;

/// A kept script taking a needed address and a number of days: its tool's schema says so, and a
/// call without the address, or with days as words, fails before it runs.
#[test]
fn a_kept_scripts_params_are_typed_and_checked() {
    let mut s = ready("kept-contracts");
    scripts_on(&mut s);
    let params = json!([
        {"name": "who", "about": "Their address", "kind": "string", "required": true},
        {"name": "days", "about": "How far back", "kind": "integer"}]);
    let v = json!({"name": "sent_to", "about": "How many messages went to someone", "params": params, "code": "params.who.len() + params.days"});
    s.run("script.save", &v).unwrap();
    let bad = json!({"name": "odd", "about": "Odd", "params": [{"name": "x", "about": "x", "kind": "date"}], "code": "1"});
    assert!(s.run("script.save", &bad).unwrap_err().to_string().contains("is one of string, integer"));
    let c = send(&mut s, None, "How much went to Zoe?");
    let (q, _) = question(&mut s);
    let tool = s.assistant_tool(&c, "sent_to").unwrap();
    assert_eq!(tool.schema["properties"]["who"]["type"], "string");
    assert_eq!(tool.schema["properties"]["days"]["type"], "integer");
    assert_eq!(tool.schema["required"], json!(["who"]));
    assert_eq!(tool.schema["additionalProperties"], json!(false));
    // MailCraft's own say what they take too.
    let shipped = s.assistant_tool(&c, "waiting_on_me").unwrap();
    assert_eq!(shipped.schema["properties"]["days"]["type"], "integer");
    calls(&mut s, q, "", &[("sent_to", json!({"days": 3})), ("sent_to", json!({"who": "zoe@studio.example", "days": "three"}))]);
    let (q, asked) = question(&mut s);
    let r = results(&asked);
    assert!(r[0].error && r[0].content.contains("`who` is needed"), "{}", r[0].content);
    assert!(r[1].error && r[1].content.contains("`days` is an integer"), "{}", r[1].content);
    calls(&mut s, q, "", &[("sent_to", json!({"who": "zoe", "days": 3}))]);
    let (_, asked) = question(&mut s);
    assert!(results(&asked)[0].content.contains("It came to: 6"), "{}", results(&asked)[0].content);
}

/// A script kept before a tool of the chat's took its name (`use_skill`, `read_thread`) isn't
/// told the model as a second tool of that name, which a server refuses (the whole question
/// failing); and no script can be kept under such a name now.
#[test]
fn a_script_named_as_a_tool_is_not_told_twice() {
    let mut s = ready("kept-tool-names");
    scripts_on(&mut s);
    let old = |name: &str| json!({"name": name, "about": "Kept before the tool came", "code": "1"});
    let store = s.store.clone().unwrap();
    mailcraft_store::plugins::Resources::Scripts.save(&store, &[old("use_skill"), old("read_thread"), old("waiting_long")]).unwrap();
    let listed = s.run("script.list", &json!({})).unwrap().to_string();
    assert!(listed.contains("use_skill") && listed.contains("read_thread"), "kept as they were: {listed}");
    let c = send(&mut s, None, "What waits on me?");
    let (q, asked) = question(&mut s);
    let names: Vec<&str> = asked.tools.iter().map(|t| t.name.as_str()).collect();
    let mut seen = std::collections::HashSet::new();
    assert!(names.iter().all(|n| seen.insert(*n)), "each tool once: {names:?}");
    let every = s.assistant_tools(&c);
    let mut seen = std::collections::HashSet::new();
    assert!(every.iter().all(|t| seen.insert(t.name.as_str())), "each tool once, loaded too");
    assert!(names.contains(&"use_skill") && names.contains(&"read_thread") && every.iter().any(|t| t.name == "waiting_long"), "{names:?}");
    let script = asked.tools.iter().find(|t| t.name == "run_script").unwrap();
    assert!(!script.description.contains("use_skill") && script.description.contains("waiting_long"), "{}", script.description);
    // In a script, the tool's own function runs, not the kept script of its name.
    let script = r#"let r = "kept"; try { read_thread(#{id: "nothing"}); } catch (e) { r = "the tool's"; } r"#;
    calls(&mut s, q, "", &[("run_script", json!({"script": script}))]);
    let (_, asked) = question(&mut s);
    assert!(results(&asked)[0].content.contains("It came to: the tool's"), "{}", results(&asked)[0].content);
    for name in ["use_skill", "call_mcp_tool", "find_tools"] {
        let v = json!({"name": name, "about": "A tool's name", "code": "1"});
        let refused = s.run("script.save", &v).unwrap_err().to_string();
        assert!(refused.contains("is a tool's or a function's name already"), "{name}: {refused}");
    }
}
