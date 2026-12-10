//! A folder the assistant proposes (`create_folder`): made only once the person approves it, and
//! the moves into it proposed with it (in one reply or one script) made after it, never into a
//! folder that isn't there; refused for an account whose mail may not go to the model, and for
//! names a folder can't have.

use super::script::{results, scripts_on};
use super::*;

mod rule_changes;
mod rules;

const ALERTS: &str = "Workflow Alerts";

/// The runs of chat `c`, each its tool and its state.
fn states(s: &mut Session, c: &str) -> Vec<(String, String)> {
    let v = chat(s, c);
    let runs = v["chat"]["runs"].as_array().unwrap().clone();
    runs.iter().map(|r| (r["tool"].as_str().unwrap().to_string(), r["state"].as_str().unwrap().to_string())).collect()
}

fn in_alerts(s: &mut Session) -> bool {
    s.folder("sample", ALERTS).is_some() && s.folder_state("sample", ALERTS).messages.iter().any(|m| m.subject == STORYBOARD)
}

/// The tool is offered, and the model is told a folder can be made; proposed, nothing is made
/// until the person approves it; approved, the folder is there.
#[test]
fn a_folder_is_made_only_once_approved() {
    let mut s = ready("new-folder-approved");
    let c = send(&mut s, None, "Make a folder for workflow alerts");
    let (q, asked) = question(&mut s);
    let tool = asked.tools.iter().find(|t| t.name == "create_folder").expect("offered");
    assert!(tool.description.contains("nothing is made until they do"), "{}", tool.description);
    assert!(asked.system.contains("making a folder") && asked.system.contains("create_folder"), "{}", asked.system);
    calls(&mut s, q, "", &[("create_folder", json!({"name": format!("  {ALERTS} ")}))]);
    assert!(questions(&mut s).is_empty(), "nothing asked while the person decides");
    let v = chat(&mut s, &c);
    assert_eq!(v["waitsOnYou"], true);
    assert_eq!(v["chat"]["runs"][0]["what"], format!("New folder “{ALERTS}” in account sample"));
    assert!(s.folder("sample", ALERTS).is_none(), "nothing made before it's approved");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(s.folder("sample", ALERTS).is_some_and(|f| f.selectable), "made");
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(r.content.starts_with("Approved. Done: folder “Workflow Alerts” made") && !r.error, "{}", r.content);
}

/// Proposed in one reply, a move into the new folder (named before it, even) is accepted beside
/// it; approved together, the folder is made first and the mail moved into it.
#[test]
fn a_folder_and_a_move_into_it_proposed_in_one_reply_are_made_in_order() {
    let mut s = ready("new-folder-reply");
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "File Zoe's storyboard mail in a new folder, Workflow Alerts");
    let (q, _) = question(&mut s);
    calls(
        &mut s,
        q,
        "",
        &[("move_messages", json!({"ids": [story], "folder": ALERTS})), ("create_folder", json!({"name": ALERTS, "account": "sample"}))],
    );
    let runs = states(&mut s, &c);
    assert!(runs.iter().all(|(_, state)| state == "proposed"), "{runs:?}");
    assert!(s.folder("sample", ALERTS).is_none() && s.list.iter().any(|m| m.key.to_id() == story), "nothing changed yet");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(in_alerts(&mut s), "made, and the mail moved into it");
    let (q, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(results.iter().all(|r| r.content.starts_with("Approved.")), "{results:?}");
    // Asked for it again, it's there: said so, and a move into it is a move as any.
    answer(&mut s, q, "Done.");
    send(&mut s, Some(&c), "And again");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("create_folder", json!({"name": ALERTS}))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(r.error && r.content.contains("has a folder “Workflow Alerts” already") && r.content.contains("move_messages"), "{}", r.content);
}

/// A script proposes the folder, then the move into it: both proposed, made in order once
/// approved.
#[test]
fn a_script_proposes_a_folder_and_a_move_into_it() {
    let mut s = ready("new-folder-script");
    scripts_on(&mut s);
    let id = send(&mut s, None, "File the storyboard mail in Workflow Alerts");
    let (q, asked) = question(&mut s);
    let run = asked.tools.iter().find(|t| t.name == "run_script").unwrap();
    assert!(run.description.contains("create_folder("), "the scripts are told of it: {}", run.description);
    let script = r#"
        let ids = find_messages(#{query: "storyboard"}).messages.map(|m| m.id);
        print(create_folder(#{name: "Workflow Alerts"}).proposed);
        print(move_messages(#{ids: ids, folder: "Workflow Alerts"}).proposed);
        ids.len()
    "#;
    calls(&mut s, q, "", &[("run_script", json!({"script": script}))]);
    let runs = states(&mut s, &id);
    let proposed: Vec<&str> = runs.iter().filter(|(_, st)| st == "proposed").map(|(t, _)| t.as_str()).collect();
    assert_eq!(proposed, ["create_folder", "move_messages"], "{runs:?}");
    assert!(s.folder("sample", ALERTS).is_none());
    s.run("assistant.decide", &json!({"chat": id, "approve": true})).unwrap();
    assert!(in_alerts(&mut s), "made, and the mail moved into it");
    let (_, asked) = question(&mut s);
    let r = &results(&asked)[0];
    assert!(r.content.contains("It came to: 2") && r.content.matches(": approved. Done").count() == 2, "{}", r.content);
}

/// The folder declined, the move into it, approved, moves nothing: it says why, and the mail
/// stays where it was. In a script, a move into a folder neither there nor proposed is refused.
#[test]
fn a_move_into_a_folder_declined_moves_nothing() {
    let mut s = ready("new-folder-declined");
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "File Zoe's storyboard mail in a new folder, Workflow Alerts");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("create_folder", json!({"name": ALERTS})), ("move_messages", json!({"ids": [story], "folder": ALERTS}))]);
    let v = chat(&mut s, &c);
    let ids: Vec<String> = v["chat"]["runs"].as_array().unwrap().iter().map(|r| r["call"].as_str().unwrap().to_string()).collect();
    s.run("assistant.decide", &json!({"chat": c, "call": ids[0], "approve": false})).unwrap();
    s.run("assistant.decide", &json!({"chat": c, "call": ids[1], "approve": true})).unwrap();
    assert!(s.folder("sample", ALERTS).is_none(), "not made");
    assert!(s.folder_state("sample", "INBOX").messages.iter().any(|m| m.subject == STORYBOARD), "still in the Inbox");
    let v = chat(&mut s, &c);
    let moved = &v["chat"]["runs"][1];
    assert_eq!(moved["state"], "failed", "{moved}");
    assert!(moved["result"].as_str().unwrap().contains("nothing moved"), "{moved}");
    // Not there, and not proposed: refused as it's proposed.
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("move_messages", json!({"ids": [story], "folder": ALERTS}))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(r.error && r.content.contains("create_folder proposes a new one"), "{}", r.content);
}

/// An account whose mail may not go to the model gets no folder from it: refused as it's
/// proposed, said or not.
#[test]
fn a_folder_for_an_account_the_model_may_not_reach_is_refused() {
    let mut s = sample_session("new-folder-allowed");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let cloud = cloud(&mut s, "Claude");
    local(&mut s, "Local");
    s.run("ai.use", &json!({"task": "chat", "profile": cloud})).unwrap();
    s.take_jobs();
    send(&mut s, None, "Make a folder");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("create_folder", json!({"name": ALERTS, "account": "sample"})), ("create_folder", json!({"name": "Other"}))]);
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(results.iter().all(|r| r.error && r.content.contains("may not go to Claude")), "{results:?}");
    assert!(s.folder("sample", ALERTS).is_none() && s.folder("sample", "Other").is_none());
}

/// What a folder can't be called, or be, is refused, never a crash, and nothing is made.
#[test]
fn a_folder_the_tool_is_given_junk_for_is_refused() {
    let mut s = ready("new-folder-junk");
    send(&mut s, None, "Try things");
    let (q, _) = question(&mut s);
    let junk = [
        (json!({}), "`name` is required"),
        (json!({"name": "   "}), "`name` is required"),
        (json!({"name": 7}), "`name` is required"),
        (json!({"name": "Alerts/Workflow"}), "can't hold `/`"),
        (json!({"name": "x".repeat(201)}), "at most 200 characters"),
        (json!({"name": "Bad\u{7}"}), "can't be used"),
        (json!({"name": "Archive"}), "has a folder “Archive” already"),
        (json!({"name": "New", "account": "nobody"}), "no account nobody"),
        (json!({"name": ["New"], "account": 5}), "`name` is required"),
        (json!({"name": "New", "parent": "Nowhere"}), "no folder `Nowhere`"),
    ];
    let made: Vec<(&str, Value)> = junk.iter().map(|(input, _)| ("create_folder", input.clone())).collect();
    calls(&mut s, q, "", &made);
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert_eq!(results.len(), junk.len());
    for ((input, why), r) in junk.iter().zip(results) {
        assert!(r.error && r.content.contains(why), "{input}: {}", r.content);
    }
    assert!(s.folder("sample", "New").is_none());
}

/// With a root folder set (`Mail`), a name alone in a move names both a folder of that name at
/// the server's top and the one create_folder proposes in the root: refused as it's proposed,
/// rather than filed in the top one beside a new folder made empty. Its path names it.
#[test]
fn a_move_by_a_name_two_folders_have_is_refused() {
    let mut s = ready("new-folder-two-named");
    let story = id_of(&s, STORYBOARD);
    s.create_folder("sample", None, "Alerts").unwrap();
    s.create_folder("sample", None, "Mail").unwrap();
    // The sample has no server settings to change: its root folder set as an IMAP account's is.
    s.accounts.iter_mut().find(|a| a.config.id == "sample").unwrap().config.root_folder = Some("Mail".into());
    assert_eq!(s.top_parent("sample").as_deref(), Some("Mail"));
    s.take_jobs();
    let c = send(&mut s, None, "File Zoe's storyboard mail in a new folder, Alerts");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("create_folder", json!({"name": "Alerts"})), ("move_messages", json!({"ids": [story], "folder": "Alerts"}))]);
    let runs = states(&mut s, &c);
    assert_eq!(runs, [("create_folder".into(), "proposed".into()), ("move_messages".into(), "failed".into())], "{runs:?}");
    let v = chat(&mut s, &c);
    let why = v["chat"]["runs"][1]["result"].as_str().unwrap().to_string();
    assert!(why.contains("names two folders") && why.contains("`Alerts`") && why.contains("`Mail/Alerts`"), "{why}");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(s.folder("sample", "Mail/Alerts").is_some());
    let at_top = |s: &mut Session| s.folder_state("sample", "Alerts").messages.iter().any(|m| m.subject == STORYBOARD);
    assert!(!at_top(&mut s), "nothing filed in the folder at the top");
    // By its path, it's the one.
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("move_messages", json!({"ids": [story], "folder": "Mail/Alerts"}))]);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(s.folder_state("sample", "Mail/Alerts").messages.iter().any(|m| m.subject == STORYBOARD) && !at_top(&mut s));
}

/// A folder proposed in another (the Inbox), and a move into it by its name, as the tool says:
/// the move is proposed beside it, and approved, the mail goes into it once it's made.
#[test]
fn a_move_into_a_new_folder_in_another_by_its_name_is_made_after_it() {
    let mut s = ready("new-folder-parent");
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "File Zoe's storyboard mail in a new folder in the Inbox, Workflow Alerts");
    let (q, _) = question(&mut s);
    calls(
        &mut s,
        q,
        "",
        &[("create_folder", json!({"name": ALERTS, "parent": "inbox"})), ("move_messages", json!({"ids": [story], "folder": ALERTS}))],
    );
    let runs = states(&mut s, &c);
    assert!(runs.iter().all(|(_, state)| state == "proposed"), "{runs:?}");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let path = format!("INBOX/{ALERTS}");
    assert!(s.folder_state("sample", &path).messages.iter().any(|m| m.subject == STORYBOARD), "made, and the mail moved into it");
    assert!(s.folder("sample", ALERTS).is_none(), "nothing made at the top");
}

/// The same in a script: a folder proposed in the Inbox, then a move into it by its name.
#[test]
fn a_script_moves_into_a_new_folder_in_another_by_its_name() {
    let mut s = ready("new-folder-parent-script");
    scripts_on(&mut s);
    let id = send(&mut s, None, "File the storyboard mail in Workflow Alerts, in the Inbox");
    let (q, _) = question(&mut s);
    let script = r#"
        let ids = find_messages(#{query: "storyboard"}).messages.map(|m| m.id);
        create_folder(#{name: "Workflow Alerts", parent: "inbox"});
        move_messages(#{ids: ids, folder: "Workflow Alerts"}).proposed
    "#;
    calls(&mut s, q, "", &[("run_script", json!({"script": script}))]);
    let runs = states(&mut s, &id);
    let proposed: Vec<&str> = runs.iter().filter(|(_, st)| st == "proposed").map(|(t, _)| t.as_str()).collect();
    assert_eq!(proposed, ["create_folder", "move_messages"], "{runs:?}");
    s.run("assistant.decide", &json!({"chat": id, "approve": true})).unwrap();
    let path = format!("INBOX/{ALERTS}");
    assert!(s.folder_state("sample", &path).messages.iter().any(|m| m.subject == STORYBOARD), "made, and the mail moved into it");
}

/// The cards of a folder only proposed, and of what's proposed in it or moved into it, say its
/// name as the person reads it, never the server's path (`Caf&AOk-`).
#[test]
fn a_folder_only_proposed_is_named_as_it_reads() {
    let mut s = ready("new-folder-shown");
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "File Zoe's storyboard mail in a new folder, Café");
    let (q, _) = question(&mut s);
    calls(
        &mut s,
        q,
        "",
        &[
            ("create_folder", json!({"name": "Café"})),
            ("create_folder", json!({"name": "2026", "parent": "Caf&AOk-"})),
            ("move_messages", json!({"ids": [story], "folder": "Café"})),
        ],
    );
    let v = chat(&mut s, &c);
    let what: Vec<&str> = v["chat"]["runs"].as_array().unwrap().iter().map(|r| r["what"].as_str().unwrap()).collect();
    assert_eq!(what, ["New folder “Café” in account sample", "New folder “2026” in Café", &format!("Move “{STORYBOARD}” to Café")], "{v}");
}

/// A plugin's kept script granted changes proposes a folder only in an account it names and
/// the grant lets: never in the one there is, unsaid, nor in one outside the grant.
#[test]
fn a_plugin_script_proposes_a_folder_only_in_an_account_it_names_and_is_granted() {
    for (tag, accounts, input, made) in [
        ("named", vec!["sample"], r#"#{name: "Receipts", account: "sample"}"#, true),
        ("unsaid", vec!["sample"], r#"#{name: "Receipts"}"#, false),
        ("outside", vec![], r#"#{name: "Receipts", account: "sample"}"#, false),
    ] {
        let mut s = ready(&format!("new-folder-plugin-{tag}"));
        scripts_on(&mut s);
        let bundle = json!({"id": "folder-maker", "name": "Folder maker", "kind": "scripts", "author": "fixture", "version": "1",
            "about": "Make a folder", "permissions": {"accounts": accounts, "propose_changes": true},
            "files": {"resources.json": r#"[{"name":"make_receipts","about":"Make the Receipts folder"}]"#,
                "make_receipts.rhai": format!("create_folder({input})")}});
        s.run("plugin.import", &json!({"bundle": bundle})).unwrap();
        s.run("plugin.turn", &json!({"id": "folder-maker", "revision": 1, "on": true})).unwrap();
        let c = send(&mut s, None, "Make the Receipts folder");
        let (q, _) = question(&mut s);
        calls(&mut s, q, "", &[("make_receipts", json!({}))]);
        assert_eq!(chat(&mut s, &c)["waitsOnYou"], made, "{tag}");
        if made {
            s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
        }
        assert_eq!(s.folder("sample", "Receipts").is_some(), made, "{tag}");
    }
}
