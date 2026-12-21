//! A model per kind of work (issue #230): a chat's scripts and browser work go to the model
//! chosen for them, from the reply's first such call until it ends; held to the accounts its
//! mail may go to and to its budget; and with none chosen, nothing changes.

use super::*;

/// The chat's own model, and the one for scripts and the browser: both on this computer, both
/// let run scripts. The ids of the two.
fn two_models(s: &mut Session) -> (String, String) {
    scripts_on(s);
    let own = s.prefs.ai.profiles[0].id.clone();
    let strong = json!({"name": "Strong", "api": "openAi", "url": "http://localhost:8080/v1", "model": "strong", "scripts": true});
    let strong = s.run("ai.saveProfile", &strong).unwrap()["id"].as_str().unwrap().to_string();
    s.run("ai.use", &json!({"task": "scripting", "profile": strong})).unwrap();
    (own, strong)
}

/// The one question queued: its id, and the model it's asked of.
fn asked_of(s: &mut Session) -> (u64, String) {
    let mut all = asked(s);
    assert_eq!(all.len(), 1, "one question");
    let (q, _, endpoint, _) = all.remove(0);
    (q, endpoint.model)
}

/// Chat `c`'s run of `tool`, the last.
fn run_of(s: &mut Session, c: &str, tool: &str) -> Value {
    chat(s, c)["chat"]["runs"].as_array().unwrap().iter().rev().find(|r| r["tool"] == tool).cloned().unwrap_or_else(|| panic!("{tool} ran"))
}

const COUNT: &str = "find_messages(#{query: \"storyboard\"}).total";

/// A chat goes to the model for scripts at its first script call, which that model's steps
/// follow, and back to its own once the reply ends: the call's card names the model and its
/// provider.
#[test]
fn a_chat_goes_to_the_scripting_model_at_its_first_script_and_back_after() {
    let mut s = ready("switch-script");
    two_models(&mut s);
    let c = send(&mut s, None, "How many messages are about the storyboard?");
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "llama3.2", "the chat's own model first");
    // Finding mail is no scripting: its own model goes on.
    calls(&mut s, q, "", &[("find_messages", json!({"query": "from:zoe"}))]);
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "llama3.2");
    assert!(run_of(&mut s, &c, "find_messages").get("nextModel").is_none());
    calls(&mut s, q, "", &[("run_script", json!({"script": COUNT}))]);
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "strong", "the next step is the scripting model's");
    let run = run_of(&mut s, &c, "run_script");
    assert_eq!(run["state"], "ran", "{run}");
    assert_eq!(run["nextModel"], json!({"name": "Strong", "provider": "localhost:8080"}), "said on its card");
    // Its steps go on with it, whatever they call; said once.
    calls(&mut s, q, "", &[("find_messages", json!({"query": "frames"})), ("run_script", json!({"script": COUNT, "what": "Count again"}))]);
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "strong");
    assert!(run_of(&mut s, &c, "run_script").get("nextModel").is_none(), "said at the first alone");
    assert_eq!(s.ai_traces(Some(&c))[0].profile, "Strong", "the reply's record names the model last asked");
    answer(&mut s, q, "Two messages.");
    assert!(asked(&mut s).is_empty());
    // The reply ended: what's said next is asked of the chat's own model.
    send(&mut s, Some(&c), "And who sent them?");
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "llama3.2", "back on its own model");
    // And over again at its next script.
    calls(&mut s, q, "", &[("check_script", json!({"script": COUNT}))]);
    assert_eq!(asked_of(&mut s).1, "strong");
    assert_eq!(run_of(&mut s, &c, "check_script")["nextModel"]["name"], "Strong");
}

/// Keeping a script and running a kept one are scripting too; a reply that stopped (its model
/// failed) is taken up again on the chat's own model.
#[test]
fn keeping_and_kept_scripts_hand_over_and_a_reply_asked_again_begins_on_the_chats_model() {
    let mut s = ready("switch-kept");
    two_models(&mut s);
    let c = send(&mut s, None, "What waits on me?");
    let (q, _) = asked_of(&mut s);
    calls(&mut s, q, "", &[("waiting_on_me", json!({"days": 1}))]);
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "strong", "a kept script's own tool");
    fail(&mut s, q, "the server is down");
    s.run("assistant.retry", &json!({"chat": c})).unwrap();
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "llama3.2", "asked again: a reply begins on the chat's own model");
    let keep = json!({"name": "count_storyboard", "about": "How many messages are about the storyboard", "script": COUNT});
    calls(&mut s, q, "", &[("keep_script", keep)]);
    assert!(asked(&mut s).is_empty(), "it waits for the person");
    assert_eq!(run_of(&mut s, &c, "keep_script")["nextModel"]["name"], "Strong");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert_eq!(asked_of(&mut s).1, "strong", "what the person decided goes to the model that proposed it");
}

/// A browser call hands over too, also to a model not let run scripts; a script call doesn't
/// hand over to one, which couldn't run it.
#[test]
fn a_browser_call_hands_over_and_a_script_only_to_a_model_let_run_scripts() {
    let mut s = ready("switch-browser");
    let (_, strong) = two_models(&mut s);
    let v = json!({"id": strong, "name": "Strong", "api": "openAi", "url": "http://localhost:8080/v1", "model": "strong", "scripts": false});
    s.run("ai.saveProfile", &v).unwrap();
    let c = send(&mut s, None, "Count, then look at my cart");
    let (q, _) = asked_of(&mut s);
    calls(&mut s, q, "", &[("run_script", json!({"script": COUNT}))]);
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "llama3.2", "Strong may not run scripts: the chat's own model goes on");
    assert!(run_of(&mut s, &c, "run_script").get("nextModel").is_none());
    // Chrome's tools are a chat's that holds a connection: called without one, the call fails,
    // and the browser work is the browser model's all the same.
    calls(&mut s, q, "", &[("chrome_tabs", json!({}))]);
    assert_eq!(asked_of(&mut s).1, "strong");
    assert_eq!(run_of(&mut s, &c, "chrome_tabs")["nextModel"], json!({"name": "Strong", "provider": "localhost:8080"}));
}

/// The account gate holds: a chat whose mail may go only to a model on this computer never
/// hands over to one in the cloud, holding that mail yet or not (handed over, it could read
/// none of it); and one whose mail may go anywhere does.
#[test]
fn a_chat_hands_over_only_to_a_model_its_mail_may_go_to() {
    let mut s = ready("switch-gate");
    scripts_on(&mut s);
    let cloud = json!({"name": "Cloud", "api": "openAi", "url": "https://models.example/v1", "model": "cloud", "scripts": true});
    let cloud = s.run("ai.saveProfile", &cloud).unwrap()["id"].as_str().unwrap().to_string();
    s.take_jobs();
    s.run("ai.use", &json!({"task": "scripting", "profile": cloud})).unwrap();
    let c = send(&mut s, None, "How many messages are about the storyboard?");
    let (q, _) = asked_of(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "from:zoe"}))]);
    let (q, _) = asked_of(&mut s);
    assert_eq!(chat(&mut s, &c)["chat"]["accounts"], json!(["sample"]), "the account's mail is in the chat");
    calls(&mut s, q, "", &[("run_script", json!({"script": COUNT}))]);
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "llama3.2", "this mail goes only to a model on this computer");
    let run = run_of(&mut s, &c, "run_script");
    assert!(run.get("nextModel").is_none() && run["state"] == "ran", "{run}");
    answer(&mut s, q, "Two.");
    // Nor does a chat holding no mail yet: the cloud model could read none of the account the
    // chat's own model reads, and the script would find nothing.
    let c = send(&mut s, None, "Count them with a script");
    let (q, _) = asked_of(&mut s);
    calls(&mut s, q, "", &[("run_script", json!({"script": COUNT}))]);
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "llama3.2");
    let run = run_of(&mut s, &c, "run_script");
    assert!(run.get("nextModel").is_none() && run["state"] == "ran", "its own model's script read the mail: {run}");
    answer(&mut s, q, "Two.");
    // Let go anywhere, the account's mail goes to the cloud model too.
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    let c = send(&mut s, None, "Count them now");
    let (q, _) = asked_of(&mut s);
    calls(&mut s, q, "", &[("run_script", json!({"script": COUNT}))]);
    assert_eq!(asked_of(&mut s).1, "cloud");
    assert_eq!(run_of(&mut s, &c, "run_script")["state"], "ran");
}

/// Budgets and fallbacks hold as for any task: a scripting model past its budget isn't asked,
/// the one it falls back to is; with none, the chat's own model goes on.
#[test]
fn a_scripting_model_past_its_budget_gives_way() {
    let mut s = ready("switch-budget");
    let (_, strong) = two_models(&mut s);
    let limited = |fallback: Option<&str>| {
        json!({"id": strong, "name": "Strong", "api": "openAi", "url": "http://localhost:8080/v1", "model": "strong", "scripts": true,
            "budget": 100, "fallback": fallback})
    };
    s.run("ai.saveProfile", &limited(None)).unwrap();
    let c = send(&mut s, None, "How many messages are about the storyboard?");
    let (q, _) = asked_of(&mut s);
    calls(&mut s, q, "", &[("run_script", json!({"script": COUNT}))]);
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "strong", "within its budget");
    // Its answer takes it past its budget: the reply's next step is the chat's own model's.
    let spent = AiAnswer {
        calls: vec![AiToolCall { id: "again".into(), name: "run_script".into(), input: json!({"script": COUNT}) }],
        input_tokens: Some(150),
        output_tokens: Some(0),
        ..AiAnswer::default()
    };
    s.apply(Event::Ai { done: AiDone::Answered { id: q, answer: Some(spent), error: None } });
    assert!(s.ai_over_budget(s.prefs.ai.profile(&strong).unwrap()));
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "llama3.2", "past its budget, with nothing to fall back to");
    answer(&mut s, q, "Two.");
    // With a model to fall back to, that one takes the scripts.
    let spare = json!({"name": "Spare", "api": "openAi", "url": "http://localhost:9090/v1", "model": "spare", "scripts": true});
    let spare = s.run("ai.saveProfile", &spare).unwrap()["id"].as_str().unwrap().to_string();
    s.run("ai.saveProfile", &limited(Some(&spare))).unwrap();
    send(&mut s, Some(&c), "Count again");
    let (q, _) = asked_of(&mut s);
    calls(&mut s, q, "", &[("run_script", json!({"script": COUNT}))]);
    assert_eq!(asked_of(&mut s).1, "spare");
    assert_eq!(run_of(&mut s, &c, "run_script")["nextModel"], json!({"name": "Spare", "provider": "localhost:9090"}));
}

/// None chosen for scripts and the browser, a chat keeps its model through its scripts, as
/// before; nor does a chat on the scripting model itself say it hands over.
#[test]
fn with_none_chosen_a_chat_keeps_its_model() {
    let mut s = ready("switch-unset");
    let (_, strong) = two_models(&mut s);
    s.run("ai.use", &json!({"task": "scripting", "profile": ""})).unwrap();
    let c = send(&mut s, None, "How many messages are about the storyboard?");
    let (q, _) = asked_of(&mut s);
    calls(&mut s, q, "", &[("run_script", json!({"script": COUNT}))]);
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "llama3.2", "its own model goes on");
    assert!(run_of(&mut s, &c, "run_script").get("nextModel").is_none());
    answer(&mut s, q, "Two.");
    // Chosen, and the chat's own: there's nothing to hand over.
    s.run("ai.use", &json!({"task": "scripting", "profile": strong})).unwrap();
    s.run("assistant.model", &json!({"chat": c, "profile": strong})).unwrap();
    send(&mut s, Some(&c), "Again");
    let (q, model) = asked_of(&mut s);
    assert_eq!(model, "strong");
    calls(&mut s, q, "", &[("run_script", json!({"script": COUNT}))]);
    assert_eq!(asked_of(&mut s).1, "strong");
    assert!(run_of(&mut s, &c, "run_script").get("nextModel").is_none());
}

/// The task is one of AI settings' own: chosen and cleared by its code, and kept with the
/// settings.
#[test]
fn the_scripting_task_is_chosen_and_kept() {
    let mut s = ready("switch-setting");
    let (_, strong) = two_models(&mut s);
    assert_eq!(s.run("ai.settings", &json!({})).unwrap()["uses"]["scripting"], strong);
    let kept = serde_json::to_value(&s.prefs.ai).unwrap();
    assert_eq!(serde_json::from_value::<crate::AiPrefs>(kept).unwrap().uses.get(&crate::AiTask::Scripting), Some(&strong));
    assert_eq!(crate::AiTask::from_code("scripting"), Some(crate::AiTask::Scripting));
    assert!(crate::AiTask::ALL.contains(&crate::AiTask::Scripting));
    s.run("ai.removeProfile", &json!({"id": strong})).unwrap();
    assert!(!s.prefs.ai.uses.contains_key(&crate::AiTask::Scripting), "a model removed is chosen for nothing");
}
