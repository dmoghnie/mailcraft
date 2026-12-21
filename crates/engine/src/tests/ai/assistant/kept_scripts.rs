//! Scripts kept to run again: kept once the person approves (or as they write them), each a
//! tool of its own and a function of every script, listed, changed, turned off and deleted.

use super::script::{results, scripts_on};
use super::*;

/// A script that finds the storyboard mail and gives its subject.
const SUBJECT_OF: &str = r#"let found = find_messages(#{query: params.about});
found.messages[0].subject"#;

fn listed(s: &mut Session) -> Vec<Value> {
    s.run("script.list", &json!({})).unwrap()["scripts"].as_array().unwrap().clone()
}

/// The kept script named `name`, as listed.
fn named(s: &mut Session, name: &str) -> Option<Value> {
    listed(s).into_iter().find(|k| k["name"] == name)
}

fn inspect_revision(s: &mut Session, question_id: u64, name: &str) -> (u64, Value) {
    calls(s, question_id, "", &[("inspect-script", json!({"name":name}))]);
    let (next, prompt) = question(s);
    let inspected: Value = serde_json::from_str(&results(&prompt)[0].content).unwrap();
    (next, inspected["revision"].clone())
}

/// MailCraft's own scripts.
const SHIPPED: [&str; 5] = ["waiting_on_me", "waiting_on_them", "person_history", "today", "tidy"];

fn save(s: &mut Session, name: &str, code: &str) -> Result<Value, crate::CmdError> {
    s.run("script.save", &json!({"name": name, "about": "The subject of the newest message about something", "params": [{"name": "about", "about": "words it's about"}], "code": code}))
}

/// Kept, a script is listed and kept in the data folder; changed, renamed, turned off and
/// deleted as the person says; one that doesn't compile, or takes a tool's name, is refused.
#[test]
fn kept_scripts_are_listed_changed_and_deleted() {
    let mut s = ready("kept-scripts");
    save(&mut s, "subject_of", SUBJECT_OF).unwrap();
    let store = s.store.clone().unwrap();
    let mut again = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    let kept = named(&mut again, "subject_of").expect("kept");
    assert_eq!(kept["creator"], "person");
    assert_eq!(named(&mut again, "tidy").unwrap()["creator"], "mailCraft");
    assert_eq!(kept["params"][0]["name"], "about");
    assert_eq!(listed(&mut again).len(), SHIPPED.len() + 1, "after MailCraft's own");
    let e = save(&mut again, "broken", "let x = ;").unwrap_err().to_string();
    assert!(e.contains("doesn't compile"), "{e}");
    let e = save(&mut again, "find_messages", "1").unwrap_err().to_string();
    assert!(e.contains("name already"), "{e}");
    let e = save(&mut again, "Not A Name", "1").unwrap_err().to_string();
    assert!(e.contains("lower-case"), "{e}");
    let v = json!({"name": "subject", "was": "subject_of", "about": "Renamed", "code": SUBJECT_OF});
    again.run("script.save", &v).unwrap();
    again.run("script.turn", &json!({"name": "subject", "on": false})).unwrap();
    assert!(named(&mut again, "subject_of").is_none());
    assert_eq!(named(&mut again, "subject").expect("renamed")["off"], true);
    again.run("script.delete", &json!({"name": "subject"})).unwrap();
    again.run("script.delete", &json!({"name": "tidy"})).unwrap();
    let names: Vec<Value> = listed(&mut again).iter().map(|k| k["name"].clone()).collect();
    assert_eq!(names, ["waiting_on_me", "waiting_on_them", "person_history", "today"], "one of MailCraft's own deleted stays deleted");
    assert!(again.run("script.delete", &json!({"name": "subject"})).is_err());
}

#[test]
fn older_script_creation_records_survive_edits_and_reopening() {
    let mut s = ready("script-creators");
    s.store
        .as_ref()
        .unwrap()
        .save_doc(
            "ai-scripts.json",
            &json!([
                {"name":"tidy","about":"Unattributed copy","code":"1"},
                {"name":"helper","about":"An older proposal","code":"2","agentCreated":true,"originChat":"older-chat"}
            ]),
        )
        .unwrap();
    assert_eq!(named(&mut s, "tidy").unwrap()["creator"], "unknown");
    s.run("script.save", &json!({"name":"renamed","was":"helper","about":"Edited","code":"3","creator":"person","originChat":"forged"})).unwrap();
    let mut reopened = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    let helper = named(&mut reopened, "renamed").unwrap();
    assert_eq!(helper["creator"], "assistant");
    assert_eq!(helper["originChat"], "older-chat");
    reopened.run("script.installReviewer", &json!({})).unwrap();
    assert_eq!(named(&mut reopened, "review_saved_script").unwrap()["creator"], "mailCraft");
}

#[test]
fn named_invocations_survive_edits_renames_and_reopening() {
    let mut s = ready("kept-usage");
    save(&mut s, "counted", "42").unwrap();
    assert!(named(&mut s, "counted").unwrap()["lastDirectUse"].is_null());
    s.run("script.run", &json!({"name":"counted"})).unwrap();
    s.run("script.save", &json!({"was":"counted","name":"renamed","about":"Updated","code":"41"})).unwrap();
    let mut reopened = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW + 60, 0));
    let script = named(&mut reopened, "renamed").unwrap();
    assert_eq!(script["directRuns"], 1);
    assert_eq!(script["lastDirectUse"], NOW);
    reopened.run("script.run", &json!({"name":"renamed"})).unwrap();
    let script = named(&mut reopened, "renamed").unwrap();
    assert_eq!(script["directRuns"], 2);
    assert_eq!(script["lastDirectUse"], NOW + 60);
}

#[test]
fn script_list_combines_filters_and_distinguishes_unknown_history() {
    let mut s = ready("script-list-filters");
    for name in ["review_a", "review_b"] {
        save(&mut s, name, "1").unwrap();
    }
    s.run("script.pin", &json!({"name":"review_b","pinned":true})).unwrap();
    s.run("script.run", &json!({"name":"review_b"})).unwrap();
    s.run("script.turn", &json!({"name":"review_a","on":false})).unwrap();
    let mut names = |filters| {
        s.run("script.list", &filters).unwrap()["scripts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(json!({"query":"REVIEW_", "sort":"lastDirectUse"})), ["review_b", "review_a"]);
    assert_eq!(names(json!({"query":"review_", "enabled":false,"hasDirectUse":false})), ["review_a"]);
    assert_eq!(names(json!({"query":"review_", "usedBefore":NOW+1,"pinned":true})), ["review_b"]);
    assert!(names(json!({"query":"review_","usedBefore":NOW})).is_empty());
}

/// A kept script is a tool of its own for a model that may run scripts, and a function of a
/// script it writes; turned off, it's neither.
#[test]
fn a_kept_script_is_a_tool_and_a_function() {
    let mut s = ready("kept-scripts-tool");
    save(&mut s, "subject_of", SUBJECT_OF).unwrap();
    let first = send(&mut s, None, "Anything about the storyboard?");
    let (q, _) = question(&mut s);
    assert!(s.assistant_tool(&first, "subject_of").is_none(), "a model that may not run scripts isn't told of them");
    calls(&mut s, q, "", &[("subject_of", json!({"about": "storyboard"}))]);
    let (q, asked) = question(&mut s);
    assert!(results(&asked)[0].error, "nor runs one");
    answer(&mut s, q, "No.");
    scripts_on(&mut s);
    let c = send(&mut s, None, "Anything about the storyboard?");
    let (q, asked) = question(&mut s);
    let tool = s.assistant_tool(&c, "subject_of").expect("told of it");
    assert_eq!(tool.schema["properties"]["about"]["description"], "words it's about");
    assert!(asked.tools.iter().any(|t| t.name == "run_script" && t.description.contains("subject_of")));
    calls(&mut s, q, "", &[("subject_of", json!({"about": "storyboard"}))]);
    let (q, asked) = question(&mut s);
    let r = &results(&asked)[0];
    assert!(!r.error && r.content.contains(STORYBOARD), "{}", r.content);
    let v = chat(&mut s, &c);
    let runs = v["chat"]["runs"].as_array().unwrap();
    assert!(runs.iter().any(|r| r["tool"] == "subject_of" && r["state"] == "ran"), "{runs:?}");
    assert!(runs.iter().any(|r| r["tool"] == "find_messages" && r["partOf"].is_string()), "its call under its card: {runs:?}");
    let script = r#"subject_of(#{about: "storyboard"})"#;
    calls(&mut s, q, "", &[("run_script", json!({"script": script}))]);
    let (q, asked) = question(&mut s);
    let r = &results(&asked)[0];
    assert!(!r.error && r.content.contains(STORYBOARD), "{}", r.content);
    answer(&mut s, q, "Found it.");
    s.run("script.turn", &json!({"name": "subject_of", "on": false})).unwrap();
    send(&mut s, Some(&c), "Again?");
    let (q, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name == "subject_of") && s.assistant_tool(&c, "subject_of").is_none());
    calls(&mut s, q, "", &[("run_script", json!({"script": script}))]);
    let (_, asked) = question(&mut s);
    assert!(results(&asked)[0].error, "off: no function of that name");
}

/// Keeping a script is a proposal: its card waits for the person, and only approved is it kept.
#[test]
fn keeping_a_script_is_approved_by_the_person() {
    let mut s = ready("kept-scripts-keep");
    scripts_on(&mut s);
    let c = send(&mut s, None, "Keep that as a script");
    let (q, _) = question(&mut s);
    assert!(s.assistant_tool(&c, "keep_script").is_some());
    let keep = json!({"name": "subject_of", "about": "The subject of the newest message about something", "params": [{"name": "about", "about": "words"}], "script": SUBJECT_OF});
    calls(&mut s, q, "", &[("keep_script", keep.clone())]);
    assert!(questions(&mut s).is_empty(), "it waits for the person");
    assert!(named(&mut s, "subject_of").is_none(), "not kept yet");
    let v = chat(&mut s, &c);
    assert_eq!(v["chat"]["runs"][0]["state"], "proposed");
    assert!(v["chat"]["runs"][0]["what"].as_str().unwrap().contains("subject_of"), "{}", v["chat"]["runs"][0]["what"]);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert_eq!(named(&mut s, "subject_of").unwrap()["creator"], "assistant");
    assert_eq!(named(&mut s, "subject_of").unwrap()["agentCreated"], true);
    let mut reopened = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    assert_eq!(named(&mut reopened, "subject_of").unwrap()["originChat"], c);
    let (q, asked) = question(&mut s);
    assert!(results(&asked)[0].content.contains("Kept"), "{}", results(&asked)[0].content);
    // Again, under a name kept already: refused before the person sees it.
    calls(&mut s, q, "", &[("keep_script", keep.clone())]);
    let (q, asked) = question(&mut s);
    let r = &results(&asked)[0];
    assert!(r.error && r.content.contains("kept already"), "{}", r.content);
    s.run("script.pin", &json!({"name":"subject_of","pinned":true})).unwrap();
    s.run("script.turn", &json!({"name":"subject_of","on":false})).unwrap();
    let mut update = keep;
    update["replace"] = json!(true);
    update["script"] = json!("42");
    calls(&mut s, q, "", &[("keep_script", update.clone())]);
    let (q, refused) = question(&mut s);
    assert!(results(&refused)[0].error && results(&refused)[0].content.contains("inspect-script"));
    let (q, revision) = inspect_revision(&mut s, q, "subject_of");
    update["revision"] = revision;
    calls(&mut s, q, "", &[("keep_script", update)]);
    assert_eq!(named(&mut s, "subject_of").unwrap()["code"], SUBJECT_OF);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let updated = named(&mut s, "subject_of").unwrap();
    assert_eq!(updated["code"], "42");
    assert_eq!(updated["pinned"], true);
    assert_eq!(updated["off"], true);
}

/// MailCraft's own scripts are kept at first, and each runs on the sample mailbox as a tool:
/// what it gives back is no error.
#[test]
fn mailcrafts_own_scripts_run() {
    let mut s = ready("kept-scripts-shipped");
    scripts_on(&mut s);
    let names: Vec<Value> = listed(&mut s).iter().map(|k| k["name"].clone()).collect();
    assert_eq!(names, SHIPPED);
    let c = send(&mut s, None, "Run them all");
    let (q, _) = question(&mut s);
    let run: [(&str, Value); 5] = [
        ("waiting_on_me", json!({"days": 1})),
        ("waiting_on_them", json!({})),
        ("person_history", json!({"who": "zoe"})),
        ("today", json!({})),
        ("tidy", json!({"days": 1})),
    ];
    calls(&mut s, q, "", &run);
    // Tidy proposes a move when there's mail from lists to move: declined.
    let asked = match questions(&mut s).pop() {
        Some((_, asked)) => asked,
        None => {
            s.run("assistant.decide", &json!({"chat": c, "approve": false})).unwrap();
            question(&mut s).1
        }
    };
    for (r, (name, _)) in results(&asked).iter().zip(&run) {
        assert!(!r.error && r.content.contains("It came to: "), "{name}: {}", r.content);
    }
}

/// The CLI runs a kept script or code of its own at once (`script.run`), to read: it reads every
/// account, whatever MailCraft's AI may read; code of its own takes params, as a kept script
/// does; a change it calls for fails, as a question to a model does; one turned off isn't run.
#[test]
fn script_run_runs_a_script_that_only_reads() {
    let mut s = ready("kept-scripts-agent");
    s.run("ai.allow", &json!({"account": "sample", "reach": "off"})).unwrap();
    save(&mut s, "subject_of", SUBJECT_OF).unwrap();
    let v = s.run("script.run", &json!({"name": "subject_of", "params": {"about": "storyboard"}})).unwrap();
    assert!(v["value"].as_str().is_some_and(|t| t.contains(STORYBOARD)), "{v}");
    let v = s.run("script.run", &json!({"code": r#"print("found"); subject_of(#{about: "storyboard"})"#})).unwrap();
    assert!(v["value"].as_str().is_some_and(|t| t.contains(STORYBOARD)) && v["printed"].as_str().is_some_and(|p| p.contains("found")), "{v}");
    // Code of its own takes params too, as the script dialog's Try runs what's being written.
    let v = s.run("script.run", &json!({"code": "print(params.about); params.days * 2", "params": {"about": "x", "days": 7}})).unwrap();
    assert_eq!((&v["value"], v["printed"].as_str().map(str::trim)), (&json!(14), Some("x")), "{v}");
    for (code, why) in [(r#"move_messages(#{ids: ["m1"], folder: "archive"})"#, "only reads"), (r#"ask("Which?", "text")"#, "no model")] {
        let e = s.run("script.run", &json!({"code": code})).unwrap_err().to_string();
        assert!(e.contains(why), "{e}");
    }
    s.run("script.turn", &json!({"name": "subject_of", "on": false})).unwrap();
    assert!(s.run("script.run", &json!({"name": "subject_of"})).is_err(), "off");
    assert!(s.run("script.run", &json!({"name": "today", "code": "1"})).is_err(), "a name or code, not both");
}

#[test]
fn http_from_a_kept_script_waits_once_and_records_only_metadata() {
    let mut s = ready("kept-http");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"any"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    let code = r#"http(#{url:"https://api.example/v1?key=private-query", method:"POST", body:"private-body"}).body"#;
    save(&mut s, "lookup", code).unwrap();
    send(&mut s, None, "Look it up");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("lookup", json!({}))]);
    let id = s
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::ScriptHttp { id, request, hosts } } => {
                assert_eq!(request.body, "private-body");
                assert!(hosts.is_empty());
                assert!(!format!("{request:?}").contains("private"));
                Some(id)
            }
            _ => None,
        })
        .expect("a request from the approved script");
    let response = mailcraft_model::ScriptHttpResponse { status: 200, headers: Default::default(), body: "result-value".into(), file: None };
    s.apply(Event::Ai { done: AiDone::ScriptHttp { id, result: Ok(response) } });
    let (q, next) = question(&mut s);
    assert!(results(&next)[0].content.contains("result-value"));
    let lookup = named(&mut s, "lookup").unwrap();
    assert_eq!(lookup["directRuns"], 1);
    assert_eq!(lookup["lastDirectUse"], s.clock.now);
    let logs = s.run("ai.log", &json!({})).unwrap();
    let row = logs["entries"].as_array().unwrap().iter().find(|v| v["purpose"] == "script HTTP").unwrap();
    assert_eq!(row["server"], "api.example");
    assert_eq!(row["profile"], "lookup");
    assert_eq!(row["outcome"], "answered");
    assert_eq!(row["received"], 12);
    assert!(!row.to_string().contains("private"));
    assert!(!row.to_string().contains("result-value"));
    // A model's ad hoc script cannot borrow access by calling even a genuine kept function.
    calls(&mut s, q, "", &[("run_script", json!({"script":"lookup(#{})"}))]);
    let (_, next) = question(&mut s);
    assert!(results(&next)[0].error);
    assert!(results(&next)[0].content.contains("approved kept script"));
}

#[test]
fn script_http_explains_which_permission_stopped_the_request() {
    let code = r#"http(#{url:"https://api.example/domain/example.com"}).status"#;
    let mut s = ready("script-http-permissions");
    scripts_on(&mut s);
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    save(&mut s, "domain_lookup", code).unwrap();
    let err = s.run("script.run", &json!({"name":"domain_lookup"})).unwrap_err();
    assert!(err.to_string().contains("called by name in an assistant chat"), "{err}");
    for (local_only, reach, why) in
        [(true, "off", ""), (true, "local", "Local models"), (true, "any", ""), (false, "local", "Local models"), (false, "off", "")]
    {
        s.run("ai.localOnly", &json!({"on":local_only})).unwrap();
        s.run("ai.allow", &json!({"account":"sample","reach":reach})).unwrap();
        send(&mut s, None, "Look up a public domain");
        let (q, _) = question(&mut s);
        calls(&mut s, q, "", &[("domain_lookup", json!({}))]);
        if why.is_empty() {
            assert!(s.take_jobs().iter().any(|j| matches!(j, Job::Ai { work: AiWork::ScriptHttp { .. } })));
        } else {
            let (_, next) = question(&mut s);
            assert!(results(&next)[0].error && results(&next)[0].content.contains(why));
        }
    }
}

#[test]
fn a_refused_script_host_names_the_setting_and_keeps_url_details_private() {
    let mut s = ready("script-http-host-help");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBlockedHosts", &json!({"hosts":["registry.example"]})).unwrap();
    let script = r#"http(#{url:"https://registry.example/private-path?secret-query"})"#;
    save(&mut s, "registry_lookup", script).unwrap();
    send(&mut s, None, "Look up a domain");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("registry_lookup", json!({}))]);
    let (_, next) = question(&mut s);
    let result = &results(&next)[0];
    assert!(result.error && result.content.contains("registry.example") && result.content.contains("Assistant → Scripts"));
    assert!(!result.content.contains("private-path") && !result.content.contains("secret-query"));
}

#[test]
fn browser_result_resumes_the_kept_script_and_closes_its_page() {
    let mut s = ready("browser-script-job");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true})).unwrap();
    save(&mut s, "page_title", r#"browser(#{action:"evaluate",expression:"document.title"})"#).unwrap();
    send(&mut s, None, "Get the title");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("page_title", json!({}))]);
    let (id, run) = s
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::Browser { id, run, action, .. } } if action.name() == "evaluate" => Some((id, run)),
            _ => None,
        })
        .expect("queued a browser action");
    s.apply(Event::Ai { done: AiDone::Browser { id, result: mailcraft_model::job::BrowserResult(Ok(json!("fixture title"))) } });
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j,Job::Ai{work:AiWork::CloseBrowser{run:r}} if *r==run)));
    assert!(jobs.iter().any(|j| matches!(j,Job::Ai{work:AiWork::Ask{chat,..}} if results(chat).iter().any(|r|r.content.contains("fixture title")))));
}

mod agent_drafts;
mod browser_internals;
mod browser_readiness;
mod browser_recovery;
mod chrome;
mod chrome_files;
mod chrome_forms;
mod chrome_page;
mod chrome_steps;
mod contracts;
mod http_files;
mod page_handles;
mod secrets;
mod store_calls;

#[test]
fn a_saved_script_uses_the_model_answer_returned_by_another_saved_script() {
    let mut s = ready("kept-nested-ask");
    scripts_on(&mut s);
    save(&mut s, "classify", r#"ask("Choose a label", params.about)"#).unwrap();
    save(&mut s, "label_subject", r#"let label = classify(#{about: params.about}); "label=" + label"#).unwrap();
    send(&mut s, None, "Label the subject");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("label_subject", json!({"about": "fixture subject"}))]);
    let (q, prompt) = question(&mut s);
    assert!(prompt.tools.is_empty());
    assert!(prompt.turns[0].text.contains("fixture subject"));
    answer(&mut s, q, "follow-up");
    let (_, back) = question(&mut s);
    let r = &results(&back)[0];
    assert!(!r.error && r.content.contains("label=follow-up"), "{}", r.content);
}

#[test]
fn pinned_script_survives_edit_restart_and_delete_request() {
    let mut s = ready("kept-pin");
    save(&mut s, "helper", "1").unwrap();
    s.run("script.pin", &json!({"name":"helper","pinned":true})).unwrap();
    save(&mut s, "helper", "2").unwrap();
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    assert!(again.run("script.delete", &json!({"name":"helper"})).is_err());
    assert_eq!(named(&mut again, "helper").unwrap()["pinned"], true);
    again.run("script.pin", &json!({"name":"helper","pinned":false})).unwrap();
    again.run("script.delete", &json!({"name":"helper"})).unwrap();
}

#[test]
fn stale_edit_after_another_chats_approval_preserves_the_newer_script() {
    let mut s = ready("kept-competing-edits");
    scripts_on(&mut s);
    save(&mut s, "helper", "1").unwrap();
    let mut propose = |code: &str| {
        let chat = send(&mut s, None, "Edit helper");
        let (q, _) = question(&mut s);
        let (q, revision) = inspect_revision(&mut s, q, "helper");
        calls(&mut s, q, "", &[("keep_script", json!({"name":"helper","about":"Calculate","script":code,"replace":true,"revision":revision}))]);
        chat
    };
    let older = propose("2");
    let newer = propose("3");
    s.run("assistant.decide", &json!({"chat":newer,"approve":true})).unwrap();
    let store = s.store.clone().unwrap();
    s.take_jobs();
    store.flush_docs();
    let mut s = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    s.run("assistant.decide", &json!({"chat":older,"approve":true})).unwrap();
    assert_eq!(named(&mut s, "helper").unwrap()["code"], "3");
    assert_eq!(chat(&mut s, &older)["chat"]["runs"].as_array().unwrap().last().unwrap()["state"], "failed");
}

#[test]
fn approving_a_pinned_script_edit_preserves_intervening_manual_changes() {
    let mut s = ready("kept-manual-edit");
    scripts_on(&mut s);
    save(&mut s, "helper", "1").unwrap();
    s.run("script.pin", &json!({"name":"helper","pinned":true})).unwrap();
    let c = send(&mut s, None, "Propose an edit");
    let (q, _) = question(&mut s);
    let (q, revision) = inspect_revision(&mut s, q, "helper");
    calls(&mut s, q, "", &[("keep_script", json!({"name":"helper","about":"Calculate","script":"2","replace":true,"revision":revision}))]);
    save(&mut s, "helper", "3").unwrap();
    s.run("assistant.decide", &json!({"chat":c,"approve":true})).unwrap();
    let script = named(&mut s, "helper").unwrap();
    assert_eq!(script["code"], "3");
    assert_eq!(script["pinned"], true);
    assert_eq!(chat(&mut s, &c)["chat"]["runs"].as_array().unwrap().last().unwrap()["state"], "failed");
}

#[test]
fn a_fresh_chat_reads_a_pinned_script_and_refuses_to_edit_an_outdated_copy() {
    let mut s = ready("kept-inspection");
    scripts_on(&mut s);
    let original = "if params.about == 1 { 8 } else { 19 }";
    save(&mut s, "helper", original).unwrap();
    s.run("script.pin", &json!({"name":"helper","pinned":true})).unwrap();
    let chat_id = send(&mut s, None, "Fix helper");
    let (q, _) = question(&mut s);
    assert!(s.assistant_tool(&chat_id, "inspect-script").is_some());
    calls(&mut s, q, "", &[("inspect-script", json!({"name":"helper"}))]);
    let (q, prompt) = question(&mut s);
    let result = &results(&prompt)[0];
    assert!(!result.error, "{}", result.content);
    let inspected: Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!(inspected["definition"]["code"], original);
    assert_eq!(inspected["definition"]["pinned"], true);
    assert_eq!(inspected["revision"].as_str().unwrap().len(), 64);
    save(&mut s, "helper", "20").unwrap();
    let edit = json!({"name":"helper","about":"Calculate","script":original.replace("{ 8 }","{ 9 }"),
        "replace":true,"revision":inspected["revision"]});
    calls(&mut s, q, "", &[("keep_script", edit)]);
    let (_, prompt) = question(&mut s);
    let result = &results(&prompt)[0];
    assert!(result.error && result.content.contains("changed"), "{}", result.content);
    assert_eq!(named(&mut s, "helper").unwrap()["code"], "20");
}

#[test]
fn an_approved_edit_from_a_fresh_chat_preserves_the_other_branch_and_pin() {
    let mut s = ready("kept-inspected-edit");
    scripts_on(&mut s);
    let original = "if params.about == 1 { 8 } else { 19 }";
    save(&mut s, "helper", original).unwrap();
    s.run("script.pin", &json!({"name":"helper","pinned":true})).unwrap();
    let c = send(&mut s, None, "Change the first result to nine");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("inspect-script", json!({"name":"helper"}))]);
    let (q, prompt) = question(&mut s);
    let inspected: Value = serde_json::from_str(&results(&prompt)[0].content).unwrap();
    let def = &inspected["definition"];
    let edit = json!({"name":def["name"],"about":def["about"],"params":def["params"],
        "script":def["code"].as_str().unwrap().replace("{ 8 }","{ 9 }"),"revision":inspected["revision"],"replace":true});
    calls(&mut s, q, "", &[("keep_script", edit)]);
    assert_eq!(named(&mut s, "helper").unwrap()["code"], original);
    s.run("assistant.decide", &json!({"chat":c,"approve":true})).unwrap();
    let saved = named(&mut s, "helper").unwrap();
    assert_eq!(saved["code"], "if params.about == 1 { 9 } else { 19 }");
    assert_eq!(saved["params"], def["params"]);
    assert_eq!(saved["pinned"], true);
}

#[test]
fn task_assessment_is_explicit_and_remains_attached_to_the_reviewed_definition() {
    let mut s = ready("script-assessment");
    scripts_on(&mut s);
    save(&mut s, "helper", "42").unwrap();
    s.run("script.run", &json!({"name":"helper"})).unwrap();
    assert!(named(&mut s, "helper").unwrap()["assessment"].is_null());
    send(&mut s, None, "Review helper");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("inspect-script", json!({"name":"helper"}))]);
    let (_, prompt) = question(&mut s);
    let inspected: Value = serde_json::from_str(&results(&prompt)[0].content).unwrap();
    let evidence = json!({"name":"helper","revision":inspected["revision"],"solved":false,"lesson":"It returned a constant when the question required a count."});
    s.run("script.assess", &evidence).unwrap();
    save(&mut s, "helper", "43").unwrap();
    assert!(s.run("script.assess", &evidence).is_err());
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    let script = named(&mut again, "helper").unwrap();
    assert_eq!(script["assessment"]["solved"], false);
    assert_eq!(script["assessment"]["lesson"], evidence["lesson"]);
    assert_eq!(script["assessment"]["revision"], inspected["revision"]);
}

#[test]
fn a_parent_calls_the_same_helper_before_and_after_a_model_answer() {
    let mut s = ready("kept-helper-resumed");
    scripts_on(&mut s);
    save(&mut s, "decorate", r#""[" + params.about + "]""#).unwrap();
    save(
        &mut s,
        "decorate_answer",
        r#"
        let first = decorate(#{about:params.about});
        let response = ask("Return a label", first);
        first + decorate(#{about:response})
    "#,
    )
    .unwrap();
    send(&mut s, None, "Label this");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("decorate_answer", json!({"about":"sample"}))]);
    let (q, model) = question(&mut s);
    assert!(model.turns[0].text.contains("[sample]"));
    answer(&mut s, q, "reviewed");
    let (_, back) = question(&mut s);
    let result = &results(&back)[0];
    assert!(!result.error && result.content.contains("[sample][reviewed]"), "{}", result.content);
    assert_eq!(named(&mut s, "decorate_answer").unwrap()["directRuns"], 1);
    assert_eq!(named(&mut s, "decorate").unwrap()["directRuns"], 0);
    assert_eq!(named(&mut s, "decorate").unwrap()["nestedRuns"], 2);
}

#[test]
fn helper_usage_is_attributed_only_to_generated_function_entries() {
    let mut s = ready("helper-entry-site");
    save(&mut s, "sample_helper", "4").unwrap();
    let _ = s.run("script.run", &json!({"code":"\n__mailcraft_entry();"}));
    assert_eq!(named(&mut s, "waiting_on_me").unwrap()["nestedRuns"], 0);
    s.run("script.run", &json!({"code":"sample_helper(#{}) + sample_helper(#{})"})).unwrap();
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW + 60, 0));
    let helper = named(&mut again, "sample_helper").unwrap();
    assert_eq!(helper["nestedRuns"], 2);
    assert_eq!(helper["lastNestedUse"], NOW);
}

#[test]
fn retirement_queries_include_nested_use_and_keep_unknown_history_separate() {
    let mut s = ready("helper-last-used");
    for name in ["review_old", "review_recent", "review_unknown"] {
        save(&mut s, name, "1").unwrap();
    }
    s.run("script.run", &json!({"name":"review_old"})).unwrap();
    s.run("script.run", &json!({"name":"review_recent"})).unwrap();
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW + 100, 0));
    again.run("script.run", &json!({"code":"review_recent(#{})"})).unwrap();
    let mut names = |mut filters: Value| {
        filters["query"] = json!("review_");
        let v = again.run("script.list", &filters).unwrap();
        v["scripts"].as_array().unwrap().iter().map(|k| k["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(names(json!({"lastUsedBefore":NOW+50})), ["review_old"]);
    assert_eq!(names(json!({"hasUse":false})), ["review_unknown"]);
    assert_eq!(names(json!({"sort":"lastUse"})), ["review_recent", "review_old", "review_unknown"]);
}

#[test]
fn dependency_queries_preserve_observed_helpers_until_the_parent_code_changes() {
    let mut s = ready("script-dependencies");
    save(&mut s, "leaf", "1").unwrap();
    save(&mut s, "middle", "leaf(#{})").unwrap();
    save(&mut s, "parent", "middle(#{}) + leaf(#{})").unwrap();
    s.run("script.run", &json!({"name":"parent"})).unwrap();
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    let parent = named(&mut again, "parent").unwrap();
    assert_eq!(parent["observedHelpers"], json!(["leaf", "middle"]));
    let query = json!({"usesHelper":"leaf"});
    assert_eq!(again.run("script.list", &query).unwrap()["scripts"][0]["name"], "parent");
    again.run("script.save", &json!({"name":"parent","about":"New description","code":"middle(#{}) + leaf(#{})"})).unwrap();
    assert_eq!(named(&mut again, "parent").unwrap()["observedHelpers"], parent["observedHelpers"]);
    save(&mut again, "parent", "2").unwrap();
    assert_eq!(again.run("script.list", &query).unwrap()["scripts"], json!([]));
}

#[test]
fn retirement_keeps_code_and_usage_and_cannot_retire_a_pin() {
    let mut s = ready("script-retirement");
    save(&mut s, "helper", "42").unwrap();
    s.run("script.run", &json!({"name":"helper"})).unwrap();
    s.run("script.pin", &json!({"name":"helper","pinned":true})).unwrap();
    assert!(s.run("script.retire", &json!({"name":"helper"})).is_err());
    s.run("script.pin", &json!({"name":"helper","pinned":false})).unwrap();
    scripts_on(&mut s);
    let _chat = send(&mut s, None, "Review helper");
    let (q, _) = question(&mut s);
    let (_, reviewed) = inspect_revision(&mut s, q, "helper");
    save(&mut s, "helper", "40 + 2").unwrap();
    assert!(s.run("script.retire", &json!({"name":"helper","revision":reviewed})).is_err());
    assert!(
        s.run("script.list", &json!({"query":"helper","retired":false})).unwrap()["scripts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k["name"] == "helper")
    );
    s.run("script.retire", &json!({"name":"helper"})).unwrap();
    save(&mut s, "helper", "43").unwrap();
    let mut reopened = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    let retired = reopened.run("script.list", &json!({"retired":true})).unwrap();
    assert_eq!(retired["scripts"][0]["code"], "43");
    assert_eq!(retired["scripts"][0]["directRuns"], 1);
    assert!(reopened.run("script.run", &json!({"code":"helper(#{})"})).is_err());
    assert!(reopened.run("script.run", &json!({"name":"helper"})).is_err());
    reopened.run("script.turn", &json!({"name":"helper","on":true})).unwrap();
    assert_eq!(reopened.run("script.run", &json!({"name":"helper"})).unwrap()["value"], 43);
    assert_eq!(reopened.run("script.list", &json!({"retired":true})).unwrap()["scripts"], json!([]));
}

#[test]
fn a_pinned_reviewer_asks_the_configured_model_about_an_unpinned_script() {
    let mut s = ready("script-reviewer");
    scripts_on(&mut s);
    save(&mut s, "helper", "41 + 1").unwrap();
    s.run("script.installReviewer", &json!({})).unwrap();
    assert!(s.run("script.installReviewer", &json!({})).is_err());
    assert!(s.run("script.retire", &json!({"name":"review_saved_script"})).is_err());
    send(&mut s, None, "Review helper");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("review_saved_script", json!({"name":"helper"}))]);
    let (q, prompt) = question(&mut s);
    assert!(prompt.tools.is_empty());
    assert!(prompt.turns[0].text.contains("nestedRuns"));
    assert!(!prompt.turns[0].text.contains("41 + 1"));
    answer(&mut s, q, "Collect more evidence.");
    let (_, back) = question(&mut s);
    assert!(results(&back)[0].content.contains("Collect more evidence."));
    assert_eq!(named(&mut s, "helper").unwrap()["code"], "41 + 1");
}

#[test]
fn retirement_proposal_rechecks_callers_and_waits_for_approval() {
    let mut s = ready("review-retire");
    scripts_on(&mut s);
    save(&mut s, "helper", "7").unwrap();
    save(&mut s, "parent", "helper(#{})").unwrap();
    for changed in [true, false] {
        let chat_id = send(&mut s, None, "Review helper for retirement");
        let (q, _) = question(&mut s);
        assert!(s.assistant_tool(&chat_id, "retire-script").is_some());
        calls(&mut s, q, "", &[("inspect-script", json!({"name":"helper"}))]);
        let (q, prompt) = question(&mut s);
        let facts: Value = serde_json::from_str(&results(&prompt)[0].content).unwrap();
        calls(&mut s, q, "", &[("retire-script", json!({"name":"helper","revision":facts["revision"],"observedParents":facts["observedParents"]}))]);
        assert_ne!(named(&mut s, "helper").unwrap()["retired"], true);
        if changed {
            s.run("script.run", &json!({"name":"parent"})).unwrap();
        }
        s.run("assistant.decide", &json!({"chat":chat_id,"approve":true})).unwrap();
        assert_eq!(named(&mut s, "helper").unwrap()["retired"] == true, !changed);
        s.take_jobs();
    }
}

#[test]
fn pinning_after_the_reviewers_recommendation_protects_the_script_at_approval() {
    let mut s = ready("review-retire-pin");
    scripts_on(&mut s);
    save(&mut s, "helper", "42").unwrap();
    s.run("script.installReviewer", &json!({})).unwrap();
    let chat_id = send(&mut s, None, "Review helper and propose retiring it if appropriate");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("review_saved_script", json!({"name":"helper"}))]);
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Recommend retirement.");
    let (q, prompt) = question(&mut s);
    assert!(results(&prompt)[0].content.contains("Recommend retirement."));
    calls(&mut s, q, "", &[("inspect-script", json!({"name":"helper"}))]);
    let (q, prompt) = question(&mut s);
    let facts: Value = serde_json::from_str(&results(&prompt)[0].content).unwrap();
    calls(&mut s, q, "", &[("retire-script", json!({"name":"helper","revision":facts["revision"],"observedParents":facts["observedParents"]}))]);
    s.run("script.pin", &json!({"name":"helper","pinned":true})).unwrap();
    s.run("assistant.decide", &json!({"chat":chat_id,"approve":true})).unwrap();
    let history = chat(&mut s, &chat_id);
    assert_eq!(history["chat"]["runs"].as_array().unwrap().last().unwrap()["state"], "failed");
    assert_eq!(s.run("script.run", &json!({"name":"helper"})).unwrap()["value"], 42);
}

#[test]
fn changing_the_browser_default_preserves_the_running_page_but_disabling_it_stops_access() {
    let mut s = ready("browser-default-in-flight");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"127.0.0.1:9222"})).unwrap();
    save(&mut s, "page_steps", r#"browser(#{action:"tabs"}); browser(#{action:"tabs"}); browser(#{action:"tabs"})"#).unwrap();
    send(&mut s, None, "Read the browser tabs");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("page_steps", json!({}))]);
    let next = |s: &mut Session| {
        s.take_jobs()
            .into_iter()
            .find_map(|job| match job {
                Job::Ai { work: AiWork::Browser { id, run, endpoint, .. } } => Some((
                    id,
                    run,
                    match endpoint {
                        mailcraft_model::job::BrowserTarget::Endpoint(address) => address.port(),
                        _ => panic!("expected a configured address"),
                    },
                )),
                _ => None,
            })
            .unwrap()
    };
    let (id, run, port) = next(&mut s);
    assert_eq!(port, 9222);
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"127.0.0.1:9333"})).unwrap();
    let finish =
        |s: &mut Session, id| s.apply(Event::Ai { done: AiDone::Browser { id, result: mailcraft_model::job::BrowserResult(Ok(json!([]))) } });
    finish(&mut s, id);
    let (id, same, port) = next(&mut s);
    assert_eq!((same, port), (run, 9222));
    s.run("ai.scriptBrowser", &json!({"on":false})).unwrap();
    finish(&mut s, id);
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|job| matches!(job, Job::Ai { work: AiWork::Browser { .. } })));
    assert!(jobs.iter().any(|job| matches!(job, Job::Ai {work:AiWork::CloseBrowser {run:r}} if *r==run)));
}

#[test]
fn two_chats_select_different_configured_browsers() {
    let mut s = ready("chat-browser-choice");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"127.0.0.1:9222","alternate":"127.0.0.1:9333"})).unwrap();
    save(&mut s, "page_tabs", r#"browser(#{action:"tabs"})"#).unwrap();
    let mut ids = Vec::new();
    for alternate in [true, false] {
        let started = s.run("assistant.send", &json!({"text":"Inspect tabs","alternateBrowser":alternate})).unwrap();
        let id = started["chat"].as_str().unwrap().to_owned();
        let (q, _) = question(&mut s);
        calls(&mut s, q, "", &[("page_tabs", json!({}))]);
        let endpoint = s
            .take_jobs()
            .into_iter()
            .find_map(|job| match job {
                Job::Ai { work: AiWork::Browser { endpoint, .. } } => Some(endpoint),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            match endpoint {
                mailcraft_model::job::BrowserTarget::Endpoint(address) => address.port(),
                _ => panic!("expected a configured address"),
            },
            if alternate { 9333 } else { 9222 }
        );
        ids.push(id);
    }
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let mut reopened = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    assert_eq!(chat(&mut reopened, &ids[0])["chat"]["alternateBrowser"], true);
    assert_ne!(chat(&mut reopened, &ids[1])["chat"]["alternateBrowser"], true);
}

#[test]
fn browser_pane_inputs_keep_order_and_chat_ownership() {
    use mailcraft_model::job::{BrowserAction, BrowserPaneAction, BrowserResult};
    let mut s = ready("pane-ownership");
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    let a = send(&mut s, None, "First page");
    let b = send(&mut s, None, "Second page");
    s.take_jobs();
    assert!(s.agent_command("assistant.browserPane").is_err());
    let command = |s: &mut Session, chat: &str, mut v: Value| {
        v["chat"] = json!(chat);
        s.run("assistant.browserPane", &v).unwrap()
    };
    let job = |s: &mut Session| {
        let jobs = s.take_jobs();
        assert_eq!(jobs.len(), 1);
        match jobs.into_iter().next().unwrap() {
            Job::Ai { work: AiWork::Browser { id, run, action: BrowserAction::Pane { input }, .. } } => (id, run, input),
            other => panic!("unexpected {other:?}"),
        }
    };
    let answer = |s: &mut Session, id, label: &str| {
        s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Ok(json!({"title":label,"image":"aGVsbG8="}))) } })
    };
    command(&mut s, &a, json!({"action":"open"}));
    let (first, a_run, _) = job(&mut s);
    command(&mut s, &b, json!({"action":"open"}));
    let (second, b_run, _) = job(&mut s);
    assert_ne!(a_run, b_run);
    command(&mut s, &a, json!({"action":"frame"}));
    command(&mut s, &a, json!({"action":"type","text":"hello"}));
    command(&mut s, &a, json!({"action":"key","key":"Enter"}));
    assert!(s.take_jobs().is_empty());
    answer(&mut s, first, "one");
    let (typed, run, input) = job(&mut s);
    assert_eq!(run, a_run);
    assert!(matches!(input,BrowserPaneAction::Type{text} if text=="hello"));
    answer(&mut s, typed, "typed");
    let (key, _, input) = job(&mut s);
    assert!(matches!(input,BrowserPaneAction::Key{key} if key=="Enter"));
    command(&mut s, &a, json!({"action":"close"}));
    assert!(matches!(s.take_jobs().as_slice(), [Job::Ai{work:AiWork::CloseBrowser{run}}] if *run==a_run));
    answer(&mut s, key, "late");
    assert!(s.assistant_browser_pane(&a).is_none());
    answer(&mut s, second, "two");
    let url = "https://example.test/final";
    command(&mut s, &b, json!({"action":"frame"}));
    let (frame, _, _) = job(&mut s);
    s.apply(Event::Ai { done: AiDone::Browser { id: frame, result: BrowserResult(Ok(json!({"url":url,"title":"two","image":"aGVsbG8="}))) } });
    for (snapshot, expected) in [
        (json!({"text":"wrong page","title":"B","url":"https://example.test/old"}), None),
        (json!({"text":"x".repeat(4097),"title":"B","url":url}), None),
        (json!({"text":"Selected\npassage","title":"Source B","url":url}), Some("> Selected\n> passage\n\nSource B\nhttps://example.test/final")),
    ] {
        command(&mut s, &b, json!({"action":"quote","url":url}));
        let (qid, run, _) = job(&mut s);
        assert_eq!(run, b_run);
        s.watch_browser_chat(Some(&a));
        s.apply(Event::Ai { done: AiDone::Browser { id: qid, result: BrowserResult(Ok(snapshot)) } });
        assert!(s.take_browser_quote(&a).is_none());
        assert_eq!(s.take_browser_quote(&b).as_deref(), expected);
        assert!(s.take_browser_quote(&b).is_none());
    }
    let pane = s.assistant_browser_pane(&b).unwrap();
    assert!(!pane.pending());
    assert_eq!(pane.frame.as_ref().unwrap()["title"], "two");
    s.run("ai.scriptWeb", &json!({"on":false})).unwrap();
    assert!(s.assistant_browser_pane(&b).is_none());
    assert!(matches!(s.take_jobs().as_slice(), [Job::Ai{work:AiWork::CloseBrowser{run}}] if *run==b_run));
}

#[test]
fn browser_pane_shows_its_running_script_until_the_user_closes_it() {
    use mailcraft_model::job::{BrowserAction, BrowserResult};
    let mut s = ready("pane-script-owner");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    save(&mut s, "browser_owner", r#"browser(#{action:"tabs"})"#).unwrap();
    let chat = send(&mut s, None, "Open a sample page");
    s.watch_browser_chat(Some(&chat));
    let (question, _) = question(&mut s);
    calls(&mut s, question, "", &[("browser_owner", json!({}))]);
    let script = s
        .take_jobs()
        .into_iter()
        .find_map(|job| match job {
            Job::Ai { work: AiWork::Browser { id, run, .. } } => Some((id, run)),
            _ => None,
        })
        .unwrap();
    assert!(s.take_browser_reveal(&chat));
    assert!(!s.take_browser_reveal(&chat));
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"open"})).unwrap();
    let pane_jobs = s.take_jobs();
    assert!(matches!(pane_jobs.as_slice(),[Job::Ai{work:AiWork::Browser{run,action:BrowserAction::Pane{..},..}}] if *run==script.1));
    s.apply(Event::Ai { done: AiDone::Browser { id: script.0, result: BrowserResult(Ok(json!([]))) } });
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Ai { work: AiWork::CloseBrowser { .. } })));
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"close"})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(),[Job::Ai{work:AiWork::CloseBrowser{run}}] if *run==script.1));
}

mod plugins;

#[test]
fn taking_control_waits_for_the_active_action_and_returns_to_the_same_chat() {
    use mailcraft_model::job::{BrowserAction, BrowserResult};
    let mut s = ready("browser-takeover");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    save(&mut s, "page_owner", r#"browser(#{action:"tabs"}); browser(#{action:"evaluate",expression:"document.title"})"#).unwrap();
    let chat = send(&mut s, None, "Background page");
    s.watch_browser_chat(Some("another-chat"));
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("page_owner", json!({}))]);
    let jobs = s.take_jobs();
    let (id, run) =
        jobs.iter().find_map(|job| if let Job::Ai { work: AiWork::Browser { id, run, .. } } = job { Some((*id, *run)) } else { None }).unwrap();
    assert!(!s.take_browser_reveal(&chat));
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().script_name.as_deref(), Some("page_owner"));
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"takeControl"})).unwrap();
    let navigate = json!({"chat":chat,"action":"navigate","url":"https://example.com/"});
    assert!(s.run("assistant.browserPane", &navigate).is_err());
    s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Ok(json!([]))) } });
    assert!(s.take_jobs().is_empty());
    assert!(s.assistant_browser_pane(&chat).unwrap().manual_ready());
    s.run("assistant.browserPane", &navigate).unwrap();
    assert!(s.run("assistant.browserPane", &json!({"chat":chat,"action":"resume"})).is_err());
    let jobs = s.take_jobs();
    let manual = jobs
        .iter()
        .find_map(|j| {
            if let Job::Ai { work: AiWork::Browser { id, run: r, action: BrowserAction::Pane { .. }, .. } } = j {
                assert_eq!(*r, run);
                Some(*id)
            } else {
                None
            }
        })
        .unwrap();
    s.apply(Event::Ai { done: AiDone::Browser { id: manual, result: BrowserResult(Ok(json!({"image":"","title":"Manual page"}))) } });
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"frame"})).unwrap();
    let preview = s.take_jobs();
    assert!(matches!(&preview[..], [Job::Ai { work: AiWork::Browser { action: BrowserAction::Pane { .. }, .. } }]));
    assert!(s.assistant_browser_pane(&chat).unwrap().resume_ready());
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"resume"})).unwrap();
    let jobs = s.take_jobs();
    let next = jobs
        .iter()
        .find_map(|j| {
            if let Job::Ai { work: AiWork::Browser { id, run: r, .. } } = j {
                assert_eq!(*r, run);
                Some(*id)
            } else {
                None
            }
        })
        .unwrap();
    s.apply(Event::Ai { done: AiDone::Browser { id: next, result: BrowserResult(Ok(json!("Manual page"))) } });
    assert!(!s.assistant_browser_pane(&chat).unwrap().script_active());
    assert!(s.assistant_browser_pane("another-chat").is_none());
}
