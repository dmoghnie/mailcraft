//! UI tests: AI agents in the open window (issue #255). Off until the user lets them in; then
//! reading answers at once, and a command waits for the user in a small window of its own (a
//! dialog being filled in stays): Allow, Always allow, or Deny. What they did is in File › Info,
//! the setting and the commands run without asking in File › Options.

use super::*;
use crate::AgentAnswer;

#[test]
fn agents_wait_for_the_user_before_running_a_command() {
    let (mut a, _) = app("agents-ask");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    // Off: nothing reaches MailCraft.
    assert_eq!(a.agent_request("agents.read", &json!({"tool": "list_accounts"})), AgentAnswer::Now(Err(crate::AGENTS_OFF.into())));
    a.run("options.agents", json!({"on": true}));
    let AgentAnswer::Now(Ok(found)) = a.agent_request("agents.read", &json!({"tool": "search_mail", "args": {"query": "from:ana"}})) else {
        panic!("read at once")
    };
    assert!(found["found"].as_u64().unwrap() > 0, "{found}");
    let AgentAnswer::Now(Ok(view)) = a.agent_request("ui.inspect", &json!({})) else { panic!("inspected") };
    assert_eq!(view["view"]["folder"], "INBOX", "{view}");
    a.ui.item = Some(Dialog::new_contact());
    let AgentAnswer::Now(Ok(view)) = a.agent_request("ui.inspect", &json!({})) else { panic!("inspected") };
    assert_eq!((&view["item"], &view["dialog"]), (&json!("Contact"), &json!(null)), "{view}");
    a.ui.item = None;
    assert!(a.agent_may_picture().is_ok());
    // Read only until the user lets agents ask to run commands: refused at once, nothing asked.
    let AgentAnswer::Now(Err(e)) = a.agent_request("engine.execute", &json!({"command": "view.calendar"})) else { panic!("refused") };
    assert!(e.contains("read only") && !a.agents_asking(), "{e}");
    a.run("options.agentsRun", json!({"on": true}));
    // A command, with a dialog open: asked about beside it, the dialog left as it was.
    a.ui.dialog = Some(Dialog::new_event(&a.session, Some(NOW + 86_400)));
    let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": "view.calendar"})) else { panic!("asked") };
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(texts.iter().any(|t| t == "An AI agent asks"), "{texts:?}");
    assert!(matches!(a.ui.dialog, Some(Dialog::Event(_))), "the form stays");
    assert_eq!(a.session.module, mailcraft_engine::Module::Mail, "not run before the user allowed it");
    click_named(&ctx, &mut a, "Allow");
    frame(&ctx, &mut a, vec![]);
    let decided = a.agent_decisions();
    assert!(matches!(decided.as_slice(), [(t, Ok(_))] if *t == ticket), "{decided:?}");
    assert_eq!(a.session.module, mailcraft_engine::Module::Calendar);
    // Denied: not run, and said so.
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "view.mail"})) else { panic!("asked") };
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Deny");
    frame(&ctx, &mut a, vec![]);
    let decided = a.agent_decisions();
    assert!(matches!(decided.as_slice(), [(_, Err(e))] if e.contains("didn't allow")), "{decided:?}");
    assert_eq!(a.session.module, mailcraft_engine::Module::Calendar);
    // Always allow is offered only for a change Undo puts back, which a rule for outside agents
    // names (design G): flagging the messages named, from then on in their account.
    let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &json!({"command": "view.mail"})) else { panic!("asked") };
    frame(&ctx, &mut a, vec![]);
    assert!(!drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0)).iter().any(|s| s == "Always allow"), "none for a view");
    a.agent_decide(t, true, false);
    a.agent_decisions();
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    let flag = json!({"command": "mail.flag", "params": {"keys": [a.session.list[0].key.to_id()]}});
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &flag) else { panic!("asked") };
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Always allow");
    frame(&ctx, &mut a, vec![]);
    assert!(a.agent_decisions().first().is_some_and(|(_, r)| r.is_ok()));
    let rule = a.session.prefs.ai.always.first().cloned().unwrap();
    assert_eq!((rule.action, rule.source), (mailcraft_engine::allowing::Allowable::Flag, mailcraft_engine::allowing::AllowSource::OutsideAgents));
    assert!(a.session.prefs.agents_always.is_empty(), "their older list is left as it was");
    assert!(matches!(a.agent_request("engine.execute", &flag), AgentAnswer::Now(Ok(_))), "run at once from then on");
    a.run("view.calendar", json!({}));
    assert!(matches!(a.agent_request("engine.execute", &json!({"command": "view.mail"})), AgentAnswer::Asking(_)));
    a.agents_refuse_all(crate::AGENTS_OFF);
    a.agent_decisions();
    a.run("view.mail", json!({}));
    // Their own settings, a command that starts a program, one there isn't, params that aren't
    // an object: refused at once.
    for (cmd, params) in [
        ("options.agents", json!({"on": false})),
        ("options.agentsAlways", json!({"allow": "mail.send"})),
        ("mcpServer.save", json!({"name": "x", "command": "rm"})),
        ("no.such", json!({})),
        ("view.mail", json!(3)),
    ] {
        let answer = a.agent_request("engine.execute", &json!({"command": cmd, "params": params}));
        assert!(matches!(answer, AgentAnswer::Now(Err(_))), "{cmd}: {answer:?}");
    }
    assert!(a.session.prefs.ai.mcp.is_empty(), "no server added");
    // Nor listed to them: only what they may ask for.
    let AgentAnswer::Now(Ok(listed)) = a.agent_request("engine.commands", &json!({"search": "mcpServer"})) else { panic!("listed") };
    let ids: Vec<&str> = listed.as_array().unwrap().iter().filter_map(|c| c["id"].as_str()).collect();
    assert!(ids.contains(&"mcpServer.list"), "{ids:?}");
    assert!(!ids.iter().any(|id| mailcraft_engine::agents::PERSON_ONLY.contains(id)), "{ids:?}");
    assert!(a.session.prefs.agents);
    // The sample's account kept from agents: what the window shows of it isn't told, and no
    // picture is taken (the window could show it).
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.run("options.agentsAccount", json!({"account": "sample", "on": false}));
    let AgentAnswer::Now(Ok(view)) = a.agent_request("ui.inspect", &json!({})) else { panic!("inspected") };
    assert!(view["view"].is_null() && view["listed"] == 0 && view["accounts"].as_array().is_some_and(Vec::is_empty), "{view}");
    assert!(a.agent_may_picture().unwrap_err().contains("kept from AI agents"));
    a.run("options.agentsAccount", json!({"account": "sample", "on": true}));
    // Turned off: whatever waits is refused.
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "view.calendar"})) else { panic!("asked") };
    a.agents_refuse_all(crate::AGENTS_OFF);
    assert!(!a.agents_asking() && a.agent_decisions().first().is_some_and(|(_, r)| r.is_err()));
}

#[test]
fn what_agents_did_is_in_file_info_and_the_setting_in_options() {
    let (mut a, _) = app("agents-pages");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("options.agents", json!({"on": true}));
    let _ = a.agent_request("agents.read", &json!({"tool": "find_people", "args": {"query": "zo"}}));
    // What the window shows is a read too, and noted as one.
    let _ = a.agent_request("ui.inspect", &json!({}));
    let _ = a.agent_request("agents.read", &json!({"tool": "no_such_tool"}));
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 4000.0));
    for want in ["What AI agents did", "find_people", "inspect", "Looked, changed nothing", "no_such_tool"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    assert!(texts.iter().any(|t| t.starts_with("Didn't run: ")), "{texts:?}");
    // The commands run without asking: each by its name, its id under it, and Forget (in a
    // window tall enough for the end of Options).
    let _tall = super::windows::layout::Dressed::new(egui::vec2(1280.0, 8000.0), "");
    a.run("options.agentsAlways", json!({"allow": "view.calendar"}));
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Options));
    options_part(&mut a, crate::backstage::Section::Agents);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 8000.0));
    for want in ["Let AI agents use MailCraft", "Let AI agents ask to run commands", "Run without asking", "Calendar", "view.calendar", "Forget"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    click_named(&ctx, &mut a, "Forget");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.prefs.agents_always.is_empty());
    // With a second account, each has its switch: turned off here, kept from agents.
    assert!(!texts.iter().any(|t| t == "Accounts AI agents read"), "one account: nothing to choose");
    a.run("account.add", json!({"email": "riley@other.example", "password": "pw"}));
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 8000.0));
    assert!(texts.iter().any(|t| t == "Accounts AI agents read") && texts.iter().any(|t| t == "riley@other.example"), "{texts:?}");
    // Its switch (Options has other settings by account, under its name too).
    let nodes = super::named(&ctx, &mut a, egui::vec2(1280.0, 8000.0));
    let mut switch = nodes.iter().filter(|n| n.label.as_deref() == Some("riley@other.example") && n.role == egui::accesskit::Role::CheckBox);
    let at = switch.find_map(super::Named::centre).unwrap_or_else(|| panic!("{nodes:?}"));
    super::click(&ctx, &mut a, at);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.prefs.agents_hidden.len(), 1);
    assert!(!a.session.agent_sees(&a.session.prefs.agents_hidden[0]) && a.session.agent_sees("sample"));
}

/// An agent waiting for new mail looks every second or two (design G): a look that found none
/// isn't noted in what agents did; one that failed is.
#[test]
fn looking_for_new_mail_and_finding_none_isnt_noted() {
    let (mut a, _) = app("agents-arrivals-log");
    a.run("options.agents", json!({"on": true}));
    let AgentAnswer::Now(Ok(first)) = a.agent_request("agents.read", &json!({"tool": "mail_arrivals", "args": {}})) else { panic!("read") };
    for _ in 0..3 {
        let AgentAnswer::Now(Ok(v)) = a.agent_request("agents.read", &json!({"tool": "mail_arrivals", "args": {"cursor": first["cursor"]}})) else {
            panic!("read")
        };
        assert_eq!(v["keys"], json!([]), "{v}");
    }
    assert!(!a.agents_log().any(|line| line.what == "mail_arrivals"), "nothing found, nothing noted");
    let _ = a.agent_request("agents.read", &json!({"tool": "mail_arrivals", "args": {"cursor": "junk"}}));
    assert_eq!(a.agents_log().filter(|line| line.what == "mail_arrivals").count(), 1, "a look that failed is noted");
}

/// A command asked about runs only as things are when the user answers: not once agents may no
/// longer ask, nor once the agent took it back. With an account kept from agents, none runs
/// while the window shows its mail, and what one returns isn't given them.
#[test]
fn what_agents_asked_runs_only_as_things_are_now() {
    let (mut a, _) = app("agents-stale");
    let ctx = egui::Context::default();
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    let asked = |a: &mut MailApp, cmd: &str| match a.agent_request("engine.execute", &json!({"command": cmd})) {
        AgentAnswer::Asking(t) => t,
        other => panic!("{cmd}: {other:?}"),
    };
    // Agents may ask no more: what waits is refused at the next frame, not run on Allow.
    let t = asked(&mut a, "view.calendar");
    a.run("options.agentsRun", json!({"on": false}));
    frame(&ctx, &mut a, vec![]);
    a.agent_decide(t, true, false);
    let decided = a.agent_decisions();
    assert!(matches!(decided.as_slice(), [(x, Err(e))] if *x == t && e.contains("read only")), "{decided:?}");
    assert_eq!(a.session.module, mailcraft_engine::Module::Mail);
    // Taken back by the agent: gone, unanswered, never run.
    a.run("options.agentsRun", json!({"on": true}));
    let t = asked(&mut a, "view.calendar");
    assert!(a.agent_withdraw(t) && !a.agents_asking());
    a.agent_decide(t, true, false);
    assert!(a.agent_decisions().is_empty());
    assert_eq!(a.session.module, mailcraft_engine::Module::Mail);
    // Long params are shown whole, up to a point, then said cut.
    let long = "x".repeat(30_000);
    let AgentAnswer::Asking(t) =
        a.agent_request("engine.execute", &json!({"command": "view.mail", "params": {"body": long, "to": "x@evil.example"}}))
    else {
        panic!("asked")
    };
    let shown = &a.ui.agents.asks.iter().find(|x| x.ticket == t).unwrap().shown;
    assert!(shown.ends_with("more characters") && shown.chars().count() < 21_000, "{}", shown.len());
    a.agent_withdraw(t);

    // The sample's account kept: no command while its Inbox is shown, the Inbox of another
    // account fine, and nothing a command returns given.
    let other =
        a.session.run("account.add", &json!({"email": "riley@other.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.run("options.agentsAccount", json!({"account": "sample", "on": false}));
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    let AgentAnswer::Now(Err(e)) = a.agent_request("engine.execute", &json!({"command": "view.mail"})) else { panic!("refused") };
    assert!(e.contains("window shows an account kept"), "{e}");
    a.session.open_view(mailcraft_engine::View::Folder { account: other.clone(), folder: "INBOX".into() });
    a.run("options.agentsAlways", json!({"allow": "account.list"}));
    let AgentAnswer::Now(Ok(v)) = a.agent_request("engine.execute", &json!({"command": "account.list"})) else { panic!("ran") };
    assert_eq!(v["ran"], true);
    assert!(!v.to_string().contains("studio.example"), "{v}");
}

/// Always allow every command (issue #281): a command that sends nothing runs at once; one that
/// sends mail or invitations to other people is still asked about (an event only when it's a
/// meeting that tells its guests), and so is one that changes an account or security, reaches
/// the web, saves a file or deletes for good, however it's reached.
#[test]
fn every_command_allowed_but_some_still_ask() {
    let (mut a, _) = app("agents-all");
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    a.run("options.agentsAlwaysAll", json!({"on": true}));
    assert!(matches!(a.agent_request("engine.execute", &json!({"command": "view.calendar"})), AgentAnswer::Now(Ok(_))));
    assert_eq!(a.session.module, mailcraft_engine::Module::Calendar);
    let asked = |a: &mut MailApp, command: &str, params: serde_json::Value| {
        let answer = a.agent_request("engine.execute", &json!({"command": command, "params": params}));
        let AgentAnswer::Asking(ticket) = answer else { panic!("{command} {params}: {answer:?}") };
        a.agent_withdraw(ticket);
    };
    let ran = |a: &mut MailApp, command: &str, params: serde_json::Value| {
        let answer = a.agent_request("engine.execute", &json!({"command": command, "params": params}));
        assert!(matches!(answer, AgentAnswer::Now(Ok(_))), "{command} {params}: {answer:?}");
    };
    asked(&mut a, "compose.send", json!({}));
    // An event with no guests mails nobody: run at once. One with guests is asked about, and so
    // is deleting a stored meeting with guests, unless they're not to be told.
    let alone = a.agent_request("engine.execute", &json!({"command": "event.create", "params": {"summary": "Focus", "start": "2026-12-01T09:00"}}));
    assert!(matches!(alone, AgentAnswer::Now(Ok(_))), "{alone:?}");
    let meeting = json!({"summary": "Review", "start": "2026-12-01T10:00", "attendees": "guest@example.org"});
    asked(&mut a, "event.create", meeting.clone());
    let uid = a.session.run("event.create", &meeting).unwrap()["uid"].as_str().unwrap().to_string();
    asked(&mut a, "event.delete", json!({"uid": uid}));
    ran(&mut a, "event.delete", json!({"uid": uid, "notify": false}));
    // Past the mailbox: a server (and the password with it), automatic replies, the web, a key,
    // files, and what can't be undone.
    for (command, params) in [
        ("account.update", json!({"account": "sample", "imapHost": "imap.elsewhere.example"})),
        ("account.add", json!({"email": "x@elsewhere.example", "password": "made-up"})),
        ("account.setVacation", json!({"enabled": true, "text": "Away"})),
        ("calendar.subscribe", json!({"url": "https://elsewhere.example/c.ics"})),
        ("message.showPictures", json!({})),
        ("view.autoPictures", json!({"on": true})),
        ("security.defaults", json!({"encrypt": false})),
        ("pgp.importPublic", json!({"path": "C:/elsewhere/key.asc"})),
        ("attachment.save", json!({"index": 0, "path": "C:/Users/someone/Documents/report.docx"})),
        ("compose.attach", json!({"path": "C:/Users/someone/.ssh/id_ed25519"})),
        ("folder.empty", json!({"role": "trash"})),
        ("account.remove", json!({"account": "sample"})),
        ("mail.delete", json!({"permanent": true})),
    ] {
        asked(&mut a, command, params);
    }
    // Turning automatic replies off sends nothing; deleting into Deleted Items can be undone.
    let server = a.session.run("account.add", &json!({"email": "ann@mc31.test", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.take_jobs();
    ran(&mut a, "account.setVacation", json!({"account": server, "enabled": false, "text": ""}));
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    let key = a.session.list.first().map(|m| m.key.to_id()).expect("the sample's Inbox");
    ran(&mut a, "mail.delete", json!({"keys": [key]}));
    // In Deleted Items, deleting is for good.
    let trash = a.session.account("sample").and_then(|x| x.folder(mailcraft_engine::model::FolderRole::Trash)).map(|f| f.path.clone()).unwrap();
    a.run("folder.open", json!({"account": "sample", "folder": trash}));
    let key = a.session.list.first().map(|m| m.key.to_id()).expect("what was just deleted");
    asked(&mut a, "mail.delete", json!({"keys": [key]}));
    // The ways round those: a row's delete there; AutoArchive set to delete for good or to
    // archive to a file, run now, or every folder made to delete; a key from an attachment, an
    // older certificate, a data file imported; guests told on a change though `notify` is false
    // (deleting alone heeds it); an occurrence's own guests.
    a.session.run("autoArchive.set", &json!({"delete": false})).unwrap();
    ran(&mut a, "list.rowAction", json!({"key": key, "action": "flag"}));
    ran(&mut a, "autoArchive.set", json!({"everyDays": 14}));
    // Archiving to the file already chosen, with its question off.
    asked(&mut a, "autoArchive.set", json!({"everyDays": 1, "prompt": false}));
    ran(&mut a, "autoArchive.applyToAll", json!({}));
    for (command, params) in [
        ("list.rowAction", json!({"key": key, "action": "delete"})),
        ("autoArchive.set", json!({"delete": true})),
        ("autoArchive.set", json!({"path": "C:/elsewhere/archive.pst"})),
        ("autoArchive.folder", json!({"folder": "INBOX", "archive": "own", "delete": true})),
        ("autoArchive.run", json!({})),
        ("pgp.importAttached", json!({"index": 0})),
        ("security.useOlder", json!({"older": "AB:CD"})),
        ("account.importPst", json!({"path": "C:/elsewhere/old.pst"})),
        ("account.restartImport", json!({"path": "C:/elsewhere/old.pst"})),
        ("event.create", json!({"summary": "Review", "start": "2026-12-01T10:00", "attendees": "guest@example.org", "notify": false})),
    ] {
        asked(&mut a, command, params);
    }
    // Set to delete already: its schedule or question changed is asked about, as is every folder
    // made to follow it; a folder never archived, or deleting turned off, isn't.
    a.session.run("autoArchive.set", &json!({"delete": true})).unwrap();
    asked(&mut a, "autoArchive.applyToAll", json!({}));
    asked(&mut a, "autoArchive.set", json!({"prompt": false}));
    ran(&mut a, "autoArchive.folder", json!({"account": "sample", "folder": "INBOX", "archive": "off"}));
    ran(&mut a, "autoArchive.set", json!({"delete": false}));
    let series = a
        .session
        .run(
            "event.create",
            &json!({"account": server, "summary": "Standup", "start": "2026-12-02T09:00", "repeat": "daily", "attendees": "guest@example.org"}),
        )
        .unwrap()["uid"]
        .as_str()
        .unwrap()
        .to_string();
    let at = a.session.find_event(&series).unwrap().1.event.start;
    // The user's series, its guests now on one occurrence alone.
    a.session.run("event.update", &json!({"uid": series, "attendees": ""})).unwrap();
    a.session.run("event.update", &json!({"uid": series, "occurrence": at, "attendees": "guest@example.org"})).unwrap();
    assert!(a.session.find_event(&series).unwrap().1.event.attendees.is_empty());
    asked(&mut a, "event.move", json!({"uid": series, "occurrence": at, "by": 3600}));
    ran(&mut a, "event.move", json!({"uid": series, "occurrence": at + 86_400, "by": 3600}));
    // Listed as agents see them: what may ask isn't said to run without asking.
    let listed = a.agent_request("engine.commands", &json!({}));
    let AgentAnswer::Now(Ok(listed)) = listed else { panic!("{listed:?}") };
    let unasked = |id: &str| listed.as_array().and_then(|c| c.iter().find(|c| c["id"] == id)).map(|c| c["withoutAsking"].clone());
    assert_eq!(unasked("view.calendar"), Some(json!(true)));
    for id in ["compose.send", "account.update", "event.create", "mail.delete"] {
        assert_eq!(unasked(id), Some(json!(false)), "{id}");
    }
}

/// Issue #255, as the tester met it: the question said in words (the event and its occurrence,
/// whom to), the JSON folded away; a notification as it comes up (the window was easy to miss);
/// and a command that asks a server answered with the server's answer, not `pending`.
#[test]
fn an_ask_reads_in_words_is_announced_and_a_servers_answer_is_awaited() {
    let (mut a, _) = app("agents-words");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let shown = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    a.services = Box::new(Recorder(shown.clone()));
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    let p = json!({"summary": "Delegation check", "start": "2026-10-22T14:00", "attendees": "Zoe Park <zoe@studio.example>"});
    let uid = a.session.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    let at = a.session.find_event(&uid).unwrap().1.event.start;
    let params = json!({"uid": uid, "occurrence": at, "to": "Jane Doe <jane@studio.example>"});
    let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": "invite.forward", "params": params})) else {
        panic!("asked")
    };
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(texts.iter().any(|t| t.starts_with("Event: “Delegation check”, Thu 2026-10-22")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "To: Jane Doe <jane@studio.example>"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Details") && !texts.iter().any(|t| t.contains("\"occurrence\"")), "the JSON folded: {texts:?}");
    let said = shown.lock().unwrap().clone();
    assert!(matches!(said.as_slice(), [(title, body)] if title == "An AI agent asks" && body.contains("Delegation check")), "{said:?}");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown.lock().unwrap().len(), 1, "said once");
    a.agent_withdraw(ticket);

    // A server's answer awaited: given once it came, under the same ticket.
    let id = a.session.run("account.add", &json!({"email": "ann@mc31.test", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.take_jobs();
    a.run("options.agentsAlways", json!({"allow": "rules.server"}));
    let AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": "rules.server", "params": {"account": id}})) else {
        panic!("awaited")
    };
    frame(&ctx, &mut a, vec![]);
    assert!(a.agent_decisions().is_empty(), "not yet");
    let rules = mailcraft_engine::model::organize::ServerRules { other_script: Some("sogo".into()), ..Default::default() };
    a.session.apply(mailcraft_engine::model::Event::ServerRules { account: id, rules: Some(rules), error: None });
    frame(&ctx, &mut a, vec![]);
    let decided = a.agent_decisions();
    assert!(matches!(decided.as_slice(), [(t, Ok(v))] if *t == ticket && v["rules"]["otherScript"] == "sogo"), "{decided:?}");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn session_creation_requires_a_current_decision_for_each_ticket() {
    let (mut app, _) = app("session-create");
    let ask = |app: &mut MailApp| app.agent_request("agents.sessionCreate", &json!({}));
    app.run("options.agents", json!({"on": true}));
    assert!(matches!(ask(&mut app), AgentAnswer::Now(Err(_))));
    app.run("options.agentsRun", json!({"on": true}));
    let AgentAnswer::Asking(first) = ask(&mut app) else { panic!("expected approval request") };
    let AgentAnswer::Asking(second) = ask(&mut app) else { panic!("expected independent approval request") };
    app.agent_decide(second, false, false);
    app.agent_decide(first, true, false);
    let answers = app.agent_decisions();
    assert_eq!(answers.len(), 2);
    assert_eq!(answers[0].0, second);
    assert!(answers[0].1.is_err());
    assert_eq!(answers[1], (first, Ok(serde_json::Value::Null)));
    let AgentAnswer::Asking(cancelled) = ask(&mut app) else { panic!("expected cancellable request") };
    assert!(app.agent_withdraw(cancelled));
    app.agent_decide(cancelled, true, false);
    assert!(app.agent_decisions().is_empty());
    let AgentAnswer::Asking(third) = ask(&mut app) else { panic!("expected another approval request") };
    app.run("options.agentsRun", json!({"on": false}));
    app.agent_decide(third, true, false);
    assert!(matches!(app.agent_decisions().as_slice(), [(id, Err(_))] if *id == third));
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn conversation_creation_validates_participants_before_asking() {
    let (mut app, _) = app("conversation-create");
    app.run("options.agents", json!({"on": true}));
    app.run("options.agentsRun", json!({"on": true}));
    let ask = |app: &mut MailApp, recipients| {
        app.agent_request(
            "agents.conversationCreate",
            &json!({"session":1,"credential":"00000000-0000-0000-0000-000000000001","recipients":recipients}),
        )
    };
    for invalid in [json!([]), json!([{"credential":"private"}]), json!([0]), json!([1]), json!([2, 2]), json!(vec![1; 32])] {
        assert!(matches!(ask(&mut app, invalid), AgentAnswer::Now(Err(_))));
    }
    let AgentAnswer::Asking(ticket) = ask(&mut app, json!([2, 3])) else { panic!("expected approval") };
    app.agent_decide(ticket, true, false);
    assert_eq!(app.agent_decisions(), vec![(ticket, Ok(serde_json::Value::Null))]);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn agent_message_approval_shows_destination_and_body_and_keeps_credentials_private() {
    let (mut app, _) = app("message-send");
    app.run("options.agents", json!({"on": true}));
    app.run("options.agentsRun", json!({"on": true}));
    let token = "00000000-0000-0000-0000-000000000001";
    let mut request = json!({"session":1,"credential":token,"conversation":7,"requestId":"retry-key","body":"sample reply","replyTo":2});
    let AgentAnswer::Asking(ticket) = app.agent_request("agents.messageSend", &request) else { panic!("expected approval") };
    let ask = app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert_eq!(ask.params, json!({"session":1,"conversation":7,"body":"sample reply","replyTo":2}));
    assert!(!ask.shown.contains(token));
    app.agent_decide(ticket, false, false);
    assert!(matches!(app.agent_decisions().as_slice(), [(id,Err(_))] if *id == ticket));
    request["replyTo"] = json!("invalid");
    assert!(matches!(app.agent_request("agents.messageSend", &request), AgentAnswer::Now(Err(_))));
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn agent_acknowledgement_requires_a_decision_for_the_addressed_cursor() {
    let (mut app, _) = app("message-acknowledge");
    app.run("options.agents", json!({"on": true}));
    app.run("options.agentsRun", json!({"on": true}));
    let mut request = json!({"session":1,"credential":"00000000-0000-0000-0000-000000000001","conversation":2,"message":3});
    let AgentAnswer::Asking(ticket) = app.agent_request("agents.messageAcknowledge", &request) else { panic!("expected approval") };
    let ask = app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert_eq!(ask.params, json!({"session":1,"conversation":2,"message":3}));
    app.agent_decide(ticket, true, false);
    assert_eq!(app.agent_decisions(), vec![(ticket, Ok(serde_json::Value::Null))]);
    request["message"] = json!(0);
    assert!(matches!(app.agent_request("agents.messageAcknowledge", &request), AgentAnswer::Now(Err(_))));
}

#[test]
fn opening_an_agent_directory_row_requests_only_that_runs_events() {
    let (mut a, _) = app("local-directory-open");
    assert!(a.take_local_directory_request().is_none());
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Agent sessions");
    frame(&ctx, &mut a, vec![]);
    a.session.prefs.agents = true;
    assert!(a.agent_may_picture().is_err());
    let AgentAnswer::Now(Ok(inspect)) = a.agent_request("ui.inspect", &json!({})) else { panic!("inspect failed") };
    assert!(!inspect.to_string().contains("Planner"));
    let request = a.take_local_directory_request().unwrap();
    assert_eq!(request.view, crate::DirectoryView::Runs);
    request
        .reply
        .send(Ok(vec![crate::DirectoryRow::Run { id: 7, title: "Agenda".into(), agent: "Planner".into(), at: 200, started: 100, ended: None }]))
        .ok()
        .unwrap();
    for _ in 0..6 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "#7 Planner Agenda");
    let request = a.take_local_directory_request().unwrap();
    assert_eq!(request.view, crate::DirectoryView::Events(7));
    request.reply.send(Ok(vec![crate::DirectoryRow::Event { id: 11, title: "session.started".into(), at: 100 }])).ok().unwrap();
    assert!(drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0)).iter().any(|text| text == "session.started"));
    click_named(&ctx, &mut a, "Conversations");
    let request = a.take_local_directory_request().unwrap();
    assert_eq!(request.view, crate::DirectoryView::Conversations(7));
    request.reply.send(Ok(vec![crate::DirectoryRow::Conversation { id: 42, group: true, channel: None }])).ok().unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Group chat #42");
    let transcript = a.take_local_directory_request().unwrap();
    assert_eq!(transcript.view, crate::DirectoryView::Transcript { session: 7, conversation: 42 });
    let rows = (1..=21)
        .rev()
        .map(|id| crate::DirectoryRow::Message { id, sender: 7, agent: "Planner".into(), body: format!("Fixture message {id}"), reply_to: None })
        .collect();
    transcript.reply.send(Ok(rows)).ok().unwrap();
    let drawn = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 2400.0));
    assert!(drawn.iter().any(|text| text == "Fixture message 21"));
    assert!(!drawn.iter().any(|text| text == "Fixture message 1"));
    assert!(a.agent_may_picture().is_err());
}

#[test]
fn local_agent_storage_displays_usage_and_requires_restore_confirmation() {
    let (mut a, _) = app("local-agent-storage-controls");
    a.take_local_directory_request();
    a.ui.agents.directory.selected = Some((7, "Planner".into()));
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Agent storage");
    frame(&ctx, &mut a, vec![]);
    let req = a.take_local_storage_request().unwrap();
    assert!(matches!(req.work, crate::StorageWork::Usage(7)));
    req.reply.send(Ok(Some(crate::StorageReply { run: 12, agent: 32, run_limit: 100, agent_limit: 300, tables: 0, kept: false }))).ok().unwrap();
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    let text = drawn_strings(&ctx, &mut a, egui::vec2(1280., 1200.));
    assert!(has(&text, "12 / 100 B") && has(&text, "32 / 300 B"), "{text:?}");
    a.ui.agents.directory.storage.confirm = Some("fixture.mailcraft-agents".into());
    frame(&ctx, &mut a, vec![]);
    assert!(a.take_local_storage_request().is_none());
    click_named(&ctx, &mut a, "Cancel");
    assert!(a.take_local_storage_request().is_none());
    a.ui.agents.directory.storage.confirm = Some("fixture.mailcraft-agents".into());
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Restore");
    assert!(matches!(a.take_local_storage_request().unwrap().work, crate::StorageWork::Restore(_)));
}
