//! Scripts checked before they run (issue #227): `check_script` compiles a script without
//! running it and says each place to fix; a script that doesn't compile as it's run or kept is
//! told the same; and what the script tools tell stays within a size.

use super::*;

/// What the tools a model that may run scripts is always told take at most, in bytes of their
/// names, descriptions and schemas: `run_script` with the web and the browser on, its examples
/// in it, and `check_script`. Every question of such a model carries them.
const SCRIPT_TOOLS_BYTES_MOST: usize = 8_192;
/// What `check_script` takes at most: it's told with every question, to be called when unsure.
const CHECK_BYTES_MOST: usize = 768;

fn bytes(tool: &mailcraft_model::AiTool) -> usize {
    tool.name.len() + tool.description.len() + tool.schema.to_string().len()
}

/// A chat of a model that may run scripts, asked its first question.
fn scripting(name: &str) -> (Session, String, u64, AiChat) {
    let mut s = ready(name);
    scripts_on(&mut s);
    let id = send(&mut s, None, "How many unread messages has each sender?");
    let (q, asked) = question(&mut s);
    (s, id, q, asked)
}

/// `check_script` says every place a script doesn't compile, with what to write instead, and
/// runs none of it: no call of the script's is made, and nothing is proposed.
#[test]
fn check_script_says_every_place_and_runs_nothing() {
    let (mut s, id, q, asked) = scripting("script-check");
    assert!(asked.tools.iter().any(|t| t.name == "check_script"), "told with run_script");
    let script = "let found = find_messages(query: \"is:unread\");\nlet first = found.messages[0] ?? null;\nmove_messages(#{ids: [first.id], folder: \"archive\"});\nfound.messages.map(m => m.id)";
    calls(&mut s, q, "", &[("check_script", json!({"script": script}))]);
    let (q, asked) = question(&mut s);
    let said = &results(&asked)[0];
    assert!(!said.error, "the check ran: {}", said.content);
    let text = unfenced(&said.content);
    assert!(text.starts_with("It doesn't compile. Fix each place, then check again:"), "{text}");
    for place in [
        "- line 1, column 27: `query`: Rhai has no named arguments",
        "- line 2, column 34: `null`: Rhai has no null",
        "- line 4, column 22: `=>`: A function is |x| x + 1",
    ] {
        assert!(text.contains(place), "{place}: {text}");
    }
    assert!(text.contains("Worth a look, though they compile:\n- line 2, column 31: `??`"), "{text}");
    let c = chat(&mut s, &id);
    let runs = c["chat"]["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1, "none of its calls ran, and nothing was proposed: {runs:?}");
    assert_eq!(
        (runs[0]["tool"].as_str(), runs[0]["state"].as_str(), runs[0]["what"].as_str()),
        (Some("check_script"), Some("ran"), Some("It doesn't compile"))
    );
    // Mended, it compiles: said so, and still not run.
    let mended = "let found = find_messages(#{query: \"is:unread\"});\nfound.messages.map(|m| m.id)";
    calls(&mut s, q, "", &[("check_script", json!({"script": mended}))]);
    let (_, asked) = question(&mut s);
    assert_eq!(unfenced(&results(&asked)[0].content), "It compiles: nothing was run.");
    assert_eq!(chat(&mut s, &id)["chat"]["runs"].as_array().unwrap().len(), 2);
}

/// A kept script's code is checked as the function's body it is: `params` is its own, and its
/// places are counted by the code's own lines.
#[test]
fn check_script_checks_a_kept_scripts_code() {
    let (mut s, _, q, _) = scripting("script-check-kept");
    let code = "let days = params.days;\nlet before = now() - days * 86400\nbefore";
    calls(
        &mut s,
        q,
        "",
        &[("check_script", json!({"script": code, "kept": true})), ("check_script", json!({"script": "params.days", "kept": true}))],
    );
    let (_, asked) = question(&mut s);
    let said = results(&asked);
    assert!(unfenced(&said[0].content).contains("- line 3, column 1: Expecting ';' to terminate this statement"), "{}", said[0].content);
    assert_eq!(unfenced(&said[1].content), "It compiles: nothing was run.");
}

/// A script that doesn't compile as it's run, or as it's kept, is told each place too: no
/// check is needed to learn them.
#[test]
fn a_script_run_or_kept_that_doesnt_compile_is_told_each_place() {
    let (mut s, _, q, _) = scripting("script-check-run");
    let script = "let a = null;\nlet b = a ? 1 : 2;\nb";
    let keep = json!({"name": "pick", "about": "Picks one", "script": "let picked = None;\npicked"});
    calls(&mut s, q, "", &[("run_script", json!({"script": script})), ("keep_script", keep)]);
    let (_, asked) = question(&mut s);
    let said = results(&asked);
    assert!(said[0].error && said[1].error);
    let run = unfenced(&said[0].content);
    assert!(run.contains("the script doesn't compile:\n- line 1, column 9: `null`") && run.contains("- line 2, column 11: `?`"), "{run}");
    let kept = unfenced(&said[1].content);
    assert!(kept.contains("it doesn't compile:\n- line 1, column 14: `None`: Rhai has no null"), "{kept}");
}

/// A model not let run scripts isn't told the check, and one it calls anyway checks nothing.
#[test]
fn a_model_not_let_run_scripts_checks_none() {
    let mut s = ready("script-check-off");
    send(&mut s, None, "Does this compile?");
    let (q, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name == "check_script"));
    calls(&mut s, q, "", &[("check_script", json!({"script": "1 + 1"}))]);
    let (_, asked) = question(&mut s);
    let said = &results(&asked)[0];
    assert!(said.error && said.content.contains("may not run scripts"), "{}", said.content);
}

/// What a model that may run scripts is told with every question stays small, with the web and
/// the browser on and every example in it; `check_script` is a fraction of it.
#[test]
fn the_script_tools_stay_small() {
    let mut s = ready("script-tools-size");
    scripts_on(&mut s);
    s.run("ai.scriptWeb", &json!({"on": true})).unwrap();
    s.prefs.ai.script_browser_on = true;
    send(&mut s, None, "How big?");
    let (_, asked) = question(&mut s);
    let told = |name: &str| asked.tools.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("{name} told"));
    let (run, check) = (bytes(told("run_script")), bytes(told("check_script")));
    eprintln!("run_script {run} bytes, check_script {check}");
    assert!(told("run_script").description.contains("browser(#{action") && told("run_script").description.contains("api.example.com"));
    assert!(check <= CHECK_BYTES_MOST, "check_script takes {check} bytes");
    assert!(run + check <= SCRIPT_TOOLS_BYTES_MOST, "the script tools take {} bytes", run + check);
}
