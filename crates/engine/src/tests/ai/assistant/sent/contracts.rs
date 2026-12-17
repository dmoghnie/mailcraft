//! The tools' contracts as the model is told them: no field past those a schema names, a call
//! as an example in each one that takes something, the example a call the schema takes; and
//! `run_script` telling of HTTPS requests and a browser only where the person turned them on.

use super::super::script::scripts_on;
use super::*;
use mailcraft_model::AiTool;

/// The example in `description`: the JSON value after its last `Example: `.
fn example_of(description: &str) -> Option<Value> {
    let at = description.rfind("Example: ")?;
    serde_json::Deserializer::from_str(&description[at + 9..]).into_iter::<Value>().next()?.ok()
}

/// Every tool a model that may run scripts is told of keeps to its contract: its schema names
/// every field it takes, and one of MailCraft's that takes something shows a call, which its
/// schema takes.
#[test]
fn every_tool_is_told_with_a_tight_contract_and_an_example() {
    let mut s = ready("assistant-contracts");
    scripts_on(&mut s);
    let c = send(&mut s, None, "Hi");
    let (_, asked) = question(&mut s);
    // Those told now, and those it may load.
    let every: Vec<AiTool> = asked.tools.iter().cloned().chain(s.assistant_tools(&c)).collect();
    assert!(every.len() > 30, "{}", every.len());
    for t in &every {
        assert_eq!(t.schema["type"], "object", "{}", t.name);
        assert_eq!(t.schema["additionalProperties"], json!(false), "{} takes only what it names", t.name);
        let props = t.schema["properties"].as_object().cloned().unwrap_or_default();
        // A kept script's contract is its params' kinds (kept_scripts/contracts.rs); run_script
        // shows a whole script.
        let kept = t.description.contains("(A script kept for this");
        if props.is_empty() || kept || t.name == "run_script" || t.name == "retire-script" {
            continue;
        }
        let e = example_of(&t.description).unwrap_or_else(|| panic!("{} shows no call: {}", t.name, t.description));
        let e = e.as_object().unwrap_or_else(|| panic!("{}: {e}", t.name));
        for k in e.keys() {
            assert!(props.contains_key(k), "{}'s example gives `{k}`, which it doesn't take", t.name);
        }
        for r in t.schema["required"].as_array().cloned().unwrap_or_default() {
            assert!(e.contains_key(r.as_str().unwrap()), "{}'s example lacks `{r}`", t.name);
        }
    }
}

/// `run_script` tells of a kept script's HTTPS requests and its browser only when the person
/// turned each on: otherwise its description is shorter by all of that.
#[test]
fn run_script_tells_of_the_web_and_the_browser_only_when_they_are_on() {
    let mut s = ready("assistant-script-told");
    scripts_on(&mut s);
    let told = |s: &mut Session| {
        send(s, None, "Hi");
        let (_, asked) = question(s);
        asked.tools.iter().find(|t| t.name == "run_script").unwrap().description.clone()
    };
    let off = told(&mut s);
    assert!(!off.contains("http(") && !off.contains("browser(") && !off.contains("Mail-triggered"), "{off}");
    s.prefs.ai.script_web_enabled = true;
    let web = told(&mut s);
    assert!(web.contains("http(#{url, method, headers, body, timeout_ms})") && !web.contains("browser(#{action"), "{web}");
    s.prefs.ai.script_browser_on = true;
    let both = told(&mut s);
    assert!(both.contains("browser(#{action: \"navigate\", url: params.url})") && both.contains("Mail-triggered runs cannot use"), "{both}");
    assert!(off.len() + 2_000 < both.len(), "{} against {}", off.len(), both.len());
}
