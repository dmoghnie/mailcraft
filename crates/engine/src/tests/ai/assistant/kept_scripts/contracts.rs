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
    send(&mut s, None, "How much went to Zoe?");
    let (q, asked) = question(&mut s);
    let tool = asked.tools.iter().find(|t| t.name == "sent_to").unwrap();
    assert_eq!(tool.schema["properties"]["who"]["type"], "string");
    assert_eq!(tool.schema["properties"]["days"]["type"], "integer");
    assert_eq!(tool.schema["required"], json!(["who"]));
    assert_eq!(tool.schema["additionalProperties"], json!(false));
    // MailCraft's own say what they take too.
    let shipped = asked.tools.iter().find(|t| t.name == "waiting_on_me").unwrap();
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
