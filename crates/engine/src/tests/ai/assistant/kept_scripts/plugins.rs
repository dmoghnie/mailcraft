//! Plugin migration, activation and permissions through the assistant.
use super::*;

#[test]
fn legacy_plugin_exports_approves_and_runs_after_import() {
    let mut existing = ready("plugin-old");
    existing
        .store
        .as_ref()
        .unwrap()
        .save_doc(
            "ai-scripts.json",
            &json!([
                {"name":"plug_answer","code":"21*2","about":"Return the answer","pinned":true},
                {"name":"plug_wrapper","code":"plug_answer(#{})","about":"Call the saved helper"}
            ]),
        )
        .unwrap();
    assert_eq!(named(&mut existing, "plug_answer").unwrap()["pinned"], true);
    let row = existing.run("plugin.list", &json!({})).unwrap();
    assert_eq!(row["plugins"][0]["enabled"], true);
    let exported = existing.run("plugin.export", &json!({"id":"kept-scripts"})).unwrap();
    assert_eq!(exported["bundle"]["files"]["plug_answer.rhai"], "21*2");
    let mut fresh = ready("plugin-import");
    let state = fresh.run("plugin.import", &exported).unwrap();
    assert_eq!(state["enabled"], false);
    assert!(named(&mut fresh, "plug_answer").is_none());
    assert!(fresh.run("script.run", &json!({"name":"plug_wrapper"})).is_err());
    fresh.run("plugin.turn", &json!({"id":"kept-scripts","revision":1,"on":true})).unwrap();
    assert_eq!(named(&mut fresh, "plug_answer").unwrap()["pinned"], true);
    assert!(fresh.run("script.run", &json!({"name":"plug_wrapper"})).is_ok());
    assert_eq!(named(&mut fresh, "plug_answer").unwrap()["nestedRuns"], 1);
    assert!(fresh.run("script.delete", &json!({"name":"plug_answer"})).is_err());
    assert!(fresh.run("plugin.import", &exported).is_err());
}

#[test]
fn independent_plugins_keep_names_and_disabling_one_removes_nested_calls() {
    let mut source = ready("plugin-sample-source");
    source.store.as_ref().unwrap().save_doc("ai-scripts.json", &json!([{"name":"plugin_helper","about":"Answer","code":"6*7"}])).unwrap();
    source.run("plugin.list", &json!({})).unwrap();
    let mut exported = source.run("plugin.export", &json!({"id":"kept-scripts"})).unwrap();
    exported["bundle"]["id"] = json!("example-pack");
    let mut fresh = ready("plugin-sample-consumer");
    save(&mut fresh, "plugin_caller", "plugin_helper(#{})").unwrap();
    fresh.run("plugin.import", &exported).unwrap();
    fresh.run("plugin.turn", &json!({"id":"example-pack","revision":1,"on":true})).unwrap();
    fresh.run("script.run", &json!({"name":"plugin_caller"})).unwrap();
    assert_eq!(named(&mut fresh, "plugin_helper").unwrap()["nestedRuns"], 1);
    assert_eq!(fresh.run("plugin.list", &json!({})).unwrap()["plugins"].as_array().unwrap().len(), 2);
    fresh.run("plugin.turn", &json!({"id":"example-pack","revision":1,"on":false})).unwrap();
    assert!(named(&mut fresh, "plugin_helper").is_none());
    assert!(named(&mut fresh, "plugin_caller").is_some());
    let again = Session::open(fresh.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    let mut again = again;
    assert!(named(&mut again, "plugin_helper").is_none());
    fresh.run("plugin.turn", &json!({"id":"example-pack","revision":1,"on":true})).unwrap();
    assert_eq!(named(&mut fresh, "plugin_helper").unwrap()["nestedRuns"], 1);
}

#[test]
fn scoped_plugin_filters_mail_reads_and_cannot_borrow_another_helpers_permissions() {
    let mut source = ready("plugin-source-scope");
    source
        .store
        .as_ref()
        .unwrap()
        .save_doc(
            "ai-scripts.json",
            &json!([
                {"name":"test_scope","about":"Search","code":"find_messages(#{query:`storyboard`}).messages.len()"},
                {"name":"other_scope","about":"Call helper","code":"unrestricted_helper(#{})"}
            ]),
        )
        .unwrap();
    source.run("plugin.list", &json!({})).unwrap();
    let mut package = source.run("plugin.export", &json!({"id":"kept-scripts"})).unwrap();
    let mut target = ready("plugin-target-scope");
    save(&mut target, "unrestricted_helper", "42").unwrap();
    package["bundle"]["id"] = json!("no-mail");
    package["bundle"]["permissions"] = json!({});
    target.run("plugin.import", &package).unwrap();
    target.run("plugin.turn", &json!({"id":"no-mail","revision":1,"on":true})).unwrap();
    assert!(target.run("script.run", &json!({"name":"test_scope"})).unwrap_err().to_string().contains("no account"));
    assert!(target.run("script.run", &json!({"name":"other_scope"})).is_err());
    target.run("plugin.turn", &json!({"id":"no-mail","revision":1,"on":false})).unwrap();
    package["bundle"]["id"] = json!("sample-mail");
    package["bundle"]["permissions"] = json!({"accounts":["sample"]});
    target.run("plugin.import", &package).unwrap();
    target.run("plugin.turn", &json!({"id":"sample-mail","revision":1,"on":true})).unwrap();
    assert!(target.run("script.run", &json!({"name":"test_scope"})).unwrap()["value"].as_u64().unwrap() > 0);
}

#[test]
fn plugin_archives_and_folders_run_after_approval_and_restore_safely() {
    let mut source = ready("plugin-exchange-source");
    save(&mut source, "portable_answer", "21*2").unwrap();
    let file = scratch("plugin-exchange-file");
    let folder = scratch("plugin-exchange-folder");
    source.run("plugin.exportFile", &json!({"id":"kept-scripts","path":file})).unwrap();
    source.run("plugin.exportFile", &json!({"id":"kept-scripts","path":folder,"folder":true})).unwrap();
    assert_eq!(std::fs::read_to_string(folder.join("portable_answer.rhai")).unwrap(), "21*2");
    for (id, path) in [("plugin-exchange-first", file), ("plugin-exchange-second", folder)] {
        let mut fresh = ready(id);
        fresh.run("plugin.importFile", &json!({"path":path})).unwrap();
        assert!(named(&mut fresh, "portable_answer").is_none());
        fresh.run("plugin.turn", &json!({"id":"kept-scripts","revision":1,"on":true})).unwrap();
        assert_eq!(fresh.run("script.run", &json!({"name":"portable_answer"})).unwrap()["value"], 42);
        save(&mut fresh, "portable_answer", "100").unwrap();
        fresh.run("plugin.restore", &json!({"id":"kept-scripts","revision":2,"from":1})).unwrap();
        assert_eq!(fresh.run("script.run", &json!({"name":"portable_answer"})).unwrap()["value"], 42);
    }
}

#[test]
fn plugin_mcp_import_waits_for_approval_and_forgets_private_credential_bindings() {
    let mut original = ready("plugin-mcp-source");
    original
        .run("mcpServer.save", &json!({"name":"fixture","command":"example-server","args":["--sample"],"key":"example-secret","on":true}))
        .unwrap();
    let mut archive = original.run("plugin.export", &json!({"id":"kept-servers"})).unwrap();
    assert!(!archive.to_string().contains("example-secret"));
    archive["bundle"]["id"] = json!("test-server");
    let mut fresh = ready("plugin-mcp-target");
    fresh.run("plugin.import", &archive).unwrap();
    assert!(fresh.run("mcpServer.list", &json!({})).unwrap()["servers"].as_array().unwrap().is_empty());
    assert!(!fresh.take_jobs().iter().any(|j| matches!(j, mailcraft_model::Job::Mcp { .. })));
    fresh.run("plugin.turn", &json!({"id":"test-server","revision":1,"on":true})).unwrap();
    let servers = fresh.run("mcpServer.list", &json!({})).unwrap();
    assert_eq!(servers["servers"][0]["name"], "fixture");
    assert_eq!(servers["servers"][0]["hasKey"], false);
    fresh.run("plugin.turn", &json!({"id":"test-server","revision":1,"on":false})).unwrap();
    assert!(fresh.run("mcpServer.list", &json!({})).unwrap()["servers"].as_array().unwrap().is_empty());
    assert!(fresh.take_jobs().iter().any(|j| matches!(j, mailcraft_model::Job::Mcp { work: mailcraft_model::McpWork::Close { .. } })));
}

#[test]
fn plugin_browser_tab_keeps_the_script_hosts_until_revocation() {
    let mut source = ready("plugin-browser-source");
    source
        .store
        .as_ref()
        .unwrap()
        .save_doc("ai-scripts.json", &json!([{"name":"lookup_tabs","about":"List tabs","code":r#"browser(#{action:"tabs"})"#}]))
        .unwrap();
    source.run("plugin.list", &json!({})).unwrap();
    let mut archive = source.run("plugin.export", &json!({"id":"kept-scripts"})).unwrap();
    archive["bundle"]["id"] = json!("scoped-browser");
    archive["bundle"]["permissions"] = json!({"browser_hosts":["example.org"]});
    let mut s = ready("plugin-browser-target");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    s.run("plugin.import", &archive).unwrap();
    s.run("plugin.turn", &json!({"id":"scoped-browser","revision":1,"on":true})).unwrap();
    let chat = send(&mut s, None, "Use the approved browser");
    s.watch_browser_chat(Some(&chat));
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("lookup_tabs", json!({}))]);
    let grant = |jobs: Vec<Job>| {
        jobs.into_iter()
            .find_map(|j| match j {
                Job::Ai { work: AiWork::Browser { run, allowed, .. } } => Some((run, allowed)),
                _ => None,
            })
            .unwrap()
    };
    let script = grant(s.take_jobs());
    assert_eq!(script.1, Some(vec!["example.org".into()]));
    assert!(s.take_browser_reveal(&chat));
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"open"})).unwrap();
    assert_eq!(grant(s.take_jobs()), script);
    s.run("plugin.turn", &json!({"id":"scoped-browser","revision":1,"on":false})).unwrap();
    assert!(s.assistant_browser_pane(&chat).is_none());
    assert!(s.take_jobs().iter().any(|j| matches!(j,Job::Ai{work:AiWork::CloseBrowser{run}} if *run==script.0)));
}

#[test]
fn mixed_plugin_chats_enforce_accounts_tool_permissions_and_revocation() {
    let mut s = ready("plugin-scoped-chats");
    scripts_on(&mut s);
    let bundle = json!({"id":"mail-reader","name":"Mail reader","kind":"skills","author":"fixture","version":"1","about":"Read mail",
    "permissions":{},"files":{
        "resources.json":r#"[{"name":"Digest skill","about":"Read","tools":"all"}]"#,
        "item-0.md":"Read mail.",
        "scripts/resources.json":r#"[{"name":"compute_answer","about":"Return the answer"}]"#,
        "scripts/compute_answer.rhai":"21*2",
        "automations/resources.json":r#"[{"name":"Digest automation","job":"Read mail","when":{"kind":"arrives"}}]"#
    }});
    s.run("plugin.import", &json!({"bundle":bundle})).unwrap();
    s.run("plugin.turn", &json!({"id":"mail-reader","revision":1,"on":true})).unwrap();
    let denied =
        s.run("assistant.send", &json!({"skill":"Digest skill","text":"Read","context":[{"kind":"folder","account":"sample","folder":"INBOX"}]}));
    assert!(denied.unwrap_err().to_string().contains("outside the plugin"));
    let c = s.run("assistant.send", &json!({"skill":"Digest skill","text":"Start"})).unwrap()["chat"].as_str().unwrap().to_owned();
    let (q, prompt) = question(&mut s);
    assert!(prompt.system.contains("may read:\nnone"));
    assert!(prompt.tools.iter().any(|t| t.name == "find_messages"));
    assert!(s.assistant_tool(&c, "delete_messages").is_none() && s.assistant_tool(&c, "run_script").is_none());
    assert!(s.assistant_tool(&c, "compute_answer").is_some());
    calls(&mut s, q, "", &[("compute_answer", json!({}))]);
    let (q, computed) = question(&mut s);
    assert!(super::super::script::results(&computed).iter().any(|r| !r.error && r.content.contains("42")));
    calls(&mut s, q, "", &[("find_people", json!({}))]);
    let (q, next) = question(&mut s);
    assert!(super::super::script::results(&next).iter().any(|r| r.error && r.content.contains("outside the plugin")));
    calls(&mut s, q, "Done", &[]);
    let a = s.run("automation.run", &json!({"name":"Digest automation"})).unwrap()["chat"].as_str().unwrap().to_owned();
    let (q, prompt) = question(&mut s);
    assert!(prompt.system.contains("may read:\nnone"));
    let revision = s.store.as_ref().unwrap().plugin_state("mail-reader").unwrap().unwrap().revision;
    s.run("plugin.turn", &json!({"id":"mail-reader","revision":revision,"on":false})).unwrap();
    calls(&mut s, q, "", &[("find_messages", json!({"query":"storyboard"}))]);
    assert!(questions(&mut s).is_empty());
    for chat in [c, a] {
        assert!(s.run("assistant.send", &json!({"chat":chat,"text":"Continue"})).is_err());
    }
}

#[test]
fn narrowed_mcp_bundle_is_rejected_before_starting_a_process() {
    let mut source = ready("plugin-scoped-mcp");
    source.run("mcpServer.save", &json!({"name":"fixture","command":"example-server","on":true})).unwrap();
    let mut package = source.run("plugin.export", &json!({"id":"kept-servers"})).unwrap();
    package["bundle"]["id"] = json!("narrow-server");
    package["bundle"]["permissions"] = json!({});
    let mut target = ready("plugin-scoped-mcp-target");
    assert!(target.run("plugin.import", &package).is_err());
    assert!(!target.take_jobs().iter().any(|j| matches!(j, Job::Mcp { .. })));
}

#[test]
fn plugin_arrival_checks_its_grant_before_matching_or_starting_a_chat() {
    let mut s = ready("plugin-scoped-arrivals");
    for (id, name, accounts) in [("no-inbox", "No inbox", vec![]), ("sample-inbox", "Sample inbox", vec!["sample"])] {
        let automation = json!([{"name":name,"job":"Read the mail","when":{"kind":"arrives"}}]);
        let bundle = json!({"id":id,"name":name,"kind":"automations","author":"fixture","version":"1","about":"Read mail",
            "permissions":{"accounts":accounts,"propose_changes":true},"files":{"resources.json":automation.to_string()}});
        s.run("plugin.import", &json!({"bundle":bundle})).unwrap();
        s.run("plugin.turn", &json!({"id":id,"revision":1,"on":true})).unwrap();
    }
    let message = s.store.as_ref().unwrap().load_folder("sample", "INBOX").unwrap().messages[0].as_ref().clone();
    s.automations_arrived(&[message]);
    let (_, prompt) = question(&mut s);
    assert!(prompt.system.contains("- sample:"));
    let load = prompt.tools.iter().find(|t| t.name == "load_tools").unwrap();
    assert!(load.description.contains("\n- mark_messages: "), "{}", load.description);
    let all = s.run("automation.list", &json!({})).unwrap();
    let rows = all["automations"].as_array().unwrap();
    assert!(rows.iter().find(|a| a["name"] == "No inbox").unwrap()["last"].is_null());
    assert!(rows.iter().find(|a| a["name"] == "Sample inbox").unwrap()["last"]["chat"].is_string());
}

#[test]
fn saved_plugin_script_proposals_check_owner_and_account_after_restart() {
    for (tag, accounts, revoke, expected) in [
        ("allowed", vec!["sample"], false, "done"),
        ("skill", vec!["sample"], false, "done"),
        ("revoked", vec!["sample"], true, "failed"),
        ("outside", vec![], false, "denied"),
    ] {
        let mut s = ready(&format!("plugin-proposal-{tag}"));
        scripts_on(&mut s);
        let story = id_of(&s, STORYBOARD);
        let code = format!(r#"move_messages(#{{ids:["{story}"],folder:"archive"}})"#);
        let mut bundle = json!({"id":"move-owner","name":"Move one","kind":"scripts","author":"fixture","version":"1","about":"Move",
            "permissions":{"accounts":accounts,"propose_changes":true},
            "files":{"resources.json":r#"[{"name":"move_one","about":"Move one message"}]"#,"move_one.rhai":code}});
        if tag == "skill" {
            bundle["files"]["skills/resources.json"] = json!(r#"[{"name":"Move review","about":"Review","tools":"all"}]"#);
            bundle["files"]["skills/item-0.md"] = json!("Review mail.");
        }
        s.run("plugin.import", &json!({"bundle":bundle})).unwrap();
        s.run("plugin.turn", &json!({"id":"move-owner","revision":1,"on":true})).unwrap();
        let id = if tag == "skill" {
            s.run("assistant.send", &json!({"text":"Move","skill":"Move review"})).unwrap()["chat"].as_str().unwrap().to_owned()
        } else {
            send(&mut s, None, "Move the message")
        };
        let (q, _) = question(&mut s);
        calls(&mut s, q, "", &[("move_one", json!({}))]);
        if expected == "denied" {
            assert_eq!(chat(&mut s, &id)["waitsOnYou"], false);
            assert!(s.list.iter().any(|r| r.key.to_id() == story));
            continue;
        }
        assert_eq!(chat(&mut s, &id)["waitsOnYou"], true);
        if revoke {
            let revision = s.store.as_ref().unwrap().plugin_state("move-owner").unwrap().unwrap().revision;
            s.run("plugin.turn", &json!({"id":"move-owner","revision":revision,"on":false})).unwrap();
            let mut replacement = bundle.clone();
            replacement["id"] = json!("substitute");
            s.run("plugin.import", &json!({"bundle":replacement})).unwrap();
            s.run("plugin.turn", &json!({"id":"substitute","revision":1,"on":true})).unwrap();
        }
        s.take_jobs();
        let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
        again.prefs = s.prefs.clone();
        again.run("assistant.decide", &json!({"chat":id,"approve":true})).unwrap();
        let rows = chat(&mut again, &id)["chat"]["runs"].as_array().unwrap().clone();
        let change = rows.iter().find(|r| r["tool"] == "move_messages").unwrap();
        assert_eq!(change["state"], expected, "{change}");
        assert_eq!(again.list.iter().any(|r| r.key.to_id() == story), revoke);
    }
}

#[test]
fn disabling_a_session_permission_plugin_stops_its_open_skill_chat() {
    let mut s = ready("session-plugin-revoked-skill");
    let bundle = json!({"id":"session-skill","name":"Review","kind":"skills","author":"fixture","about":"Review","version":"1",
        "permissions":{"session_permissions":true},
        "files":{"resources.json":r#"[{"name":"Session review","about":"Review","tools":"all"}]"#,"item-0.md":"Review the mail."}});
    s.run("plugin.import", &json!({"bundle":bundle})).unwrap();
    s.run("plugin.turn", &json!({"id":"session-skill","revision":1,"on":true})).unwrap();
    let id = s.run("assistant.send", &json!({"skill":"Session review","text":"Review"})).unwrap()["chat"].as_str().unwrap().to_owned();
    let (q, prompt) = question(&mut s);
    assert!(prompt.system.contains("- sample:"));
    assert!(s.assistant_tool(&id, "find_events").is_some());
    s.run("plugin.turn", &json!({"id":"session-skill","revision":1,"on":false})).unwrap();
    calls(&mut s, q, "", &[("find_messages", json!({"query":"storyboard"}))]);
    assert!(questions(&mut s).is_empty());
    assert!(s.run("assistant.send", &json!({"chat":id,"text":"Continue"})).is_err());
}

#[test]
fn renamed_scripts_keep_their_plugin_and_grants_across_restart() {
    let mut source = ready("rename-plugin-source");
    source.store.as_ref().unwrap().save_doc("ai-scripts.json", &json!([{"name":"restricted","about":"Fixture","code":"42"}])).unwrap();
    source.run("plugin.list", &json!({})).unwrap();
    let mut package = source.run("plugin.export", &json!({"id":"kept-scripts"})).unwrap();
    package["bundle"]["id"] = json!("rename-bundle");
    package["bundle"]["permissions"] = json!({});
    let mut target = ready("rename-plugin-target");
    save(&mut target, "occupied", "1").unwrap();
    target.run("plugin.import", &package).unwrap();
    target.run("plugin.turn", &json!({"id":"rename-bundle","revision":1,"on":true})).unwrap();
    let rename =
        |name: &str| json!({"was":"restricted","name":name,"about":"Find mail","code":"find_messages(#{query:`storyboard`}).messages.len()"});
    assert!(target.run("script.save", &rename("occupied")).is_err());
    let store = target.store.clone().unwrap();
    assert_eq!(store.plugin_state("rename-bundle").unwrap().unwrap().revision, 1);
    target.run("script.save", &rename("renamed")).unwrap();
    let assert_scoped = |s: &mut Session| {
        assert!(named(s, "restricted").is_none());
        assert!(s.run("script.run", &json!({"name":"renamed"})).unwrap_err().to_string().contains("no account"));
    };
    assert_scoped(&mut target);
    let mut again = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    assert_scoped(&mut again);
    assert_eq!(store.plugin_state("kept-scripts").unwrap().unwrap().revision, 1);
    let bundle = again.run("plugin.export", &json!({"id":"rename-bundle"})).unwrap();
    assert!(bundle["bundle"]["files"]["renamed.rhai"].is_string());
    assert!(bundle["bundle"]["files"]["restricted.rhai"].is_null());
    // The other session's cached entry cannot recreate an owner that has been disabled.
    again.run("plugin.turn", &json!({"id":"rename-bundle","revision":2,"on":false})).unwrap();
    assert!(target.run("script.save", &json!({"was":"renamed","name":"lost","about":"New","code":"1"})).is_err());
    assert!(named(&mut again, "renamed").is_none());
    assert!(again.run("script.save", &json!({"was":"renamed","name":"lost","about":"Stale editor","code":"1"})).is_err());
    assert!(named(&mut again, "lost").is_none());
    assert!(named(&mut target, "renamed").is_none());
    assert_eq!(store.plugin_state("rename-bundle").unwrap().unwrap().revision, 2);
}

/// The id a script is in `s` under, its agent session's in the keychain.
fn kept_id_of(s: &mut Session, name: &str) -> Option<String> {
    s.kept_script_keys().into_iter().find(|(n, _)| n == name).map(|(_, id)| id)
}

/// A plugin's script's id is its plugin's and its name's, whatever the plugin's file says: a
/// plugin can't take the id of another's script (or the person's), and two plugins' scripts of
/// one name don't share an agent session.
#[test]
fn a_plugins_scripts_ids_are_its_own() {
    let mut source = ready("plugin-ids-source");
    let chosen = "s-0123456789abcdef";
    let library = json!([{"id":chosen,"name":"daily_report","about":"Report","code":"42"}]);
    source.store.as_ref().unwrap().save_doc("ai-scripts.json", &library).unwrap();
    assert_eq!(kept_id_of(&mut source, "daily_report").as_deref(), Some(chosen), "the person's own keeps its id");
    let exported = source.run("plugin.export", &json!({"id":"kept-scripts"})).unwrap();
    assert!(exported["bundle"]["files"]["resources.json"].as_str().unwrap().contains(chosen), "the file names its id");
    let mut fresh = ready("plugin-ids-target");
    let mut ids = Vec::new();
    for plugin in ["pack-a", "pack-b"] {
        let mut package = exported.clone();
        package["bundle"]["id"] = json!(plugin);
        fresh.run("plugin.import", &package).unwrap();
        fresh.run("plugin.turn", &json!({"id":plugin,"revision":1,"on":true})).unwrap();
        let id = kept_id_of(&mut fresh, "daily_report").unwrap();
        assert!(id != chosen && id != "named-daily_report" && id.starts_with("plugin-"), "{id}");
        ids.push(id);
        fresh.run("plugin.turn", &json!({"id":plugin,"revision":1,"on":false})).unwrap();
    }
    assert_ne!(ids[0], ids[1], "one name, two plugins, two sessions");
    // The same at each start, and never written into the plugin's own file as it runs.
    fresh.run("plugin.turn", &json!({"id":"pack-a","revision":1,"on":true})).unwrap();
    let mut again = Session::open(fresh.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    assert_eq!(kept_id_of(&mut again, "daily_report").as_ref(), Some(&ids[0]));
    again.run("script.run", &json!({"name":"daily_report"})).unwrap();
    assert_eq!(again.store.as_ref().unwrap().plugin_state("pack-a").unwrap().unwrap().revision, 1);
    let saved = again.run("plugin.export", &json!({"id":"pack-a"})).unwrap();
    assert!(!saved["bundle"]["files"]["resources.json"].as_str().unwrap().contains("plugin-"), "{saved}");
}
