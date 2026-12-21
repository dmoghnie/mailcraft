//! Always allow's settings commands, on the sample mailbox.

use std::collections::BTreeSet;

use serde_json::json;

use crate::allowing::{AllowSource, Allowable, covering};
use crate::tests::sample_session;
use crate::{CmdError, Session};

fn add_local(s: &mut Session, email: &str) -> String {
    s.run("account.add", &json!({"email": email, "local": true})).unwrap()["account"].as_str().unwrap().to_string()
}

fn accounts(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_rule_is_made_listed_and_forgotten() {
    let mut s = sample_session("always-made");
    let shown = s.run("assistant.allow", &json!({"action": "moveMessages", "accounts": ["sample"]})).unwrap();
    let rules = shown["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0]["action"], json!({"kind": "moveMessages"}));
    assert_eq!(rules[0]["source"], json!({"kind": "chats"}), "chats when no source is given");
    let email = s.account("sample").unwrap().config.email.clone();
    assert_eq!(rules[0]["label"], json!(format!("Moving messages in {email}, in chats")));
    assert!(shown["alwaysAsked"].as_str().unwrap().starts_with("Sending"));
    assert_eq!(s.prefs.ai.always[0].since, s.clock.now);
    // As an object too.
    s.run("assistant.allow", &json!({"action": {"kind": "flag"}, "accounts": ["sample"]})).unwrap();
    assert_eq!(s.run("assistant.allowed", &json!({})).unwrap()["rules"].as_array().unwrap().len(), 2);
    let left = s.run("assistant.allow", &json!({"action": "moveMessages", "accounts": ["sample"], "on": false})).unwrap();
    assert_eq!(left["rules"].as_array().unwrap().len(), 1);
    assert_eq!(s.prefs.ai.always[0].action, Allowable::Flag);
}

#[test]
fn all_accounts_are_those_there_now() {
    let mut s = sample_session("always-all");
    let work = add_local(&mut s, "work@studio.example");
    s.run("assistant.allow", &json!({"action": "markRead", "accounts": "all"})).unwrap();
    assert_eq!(s.prefs.ai.always[0].accounts, accounts(&["sample", &work]));
    let later = add_local(&mut s, "later@studio.example");
    let rule = &s.prefs.ai.always[0];
    assert!(!rule.accounts.contains(&later), "an account added later isn't covered");
    assert_eq!(covering(&s.prefs.ai.always, &Allowable::MarkRead, &accounts(&[&later]), &AllowSource::Chats), None);
}

#[test]
fn what_cannot_be_a_rule_is_refused() {
    let mut s = sample_session("always-refused");
    let refused = |s: &mut Session, v: serde_json::Value| match s.run("assistant.allow", &v) {
        Err(CmdError::Params(why)) => why,
        other => panic!("{v}: {other:?}"),
    };
    let undo_only = refused(&mut s, json!({"action": "send", "accounts": ["sample"]}));
    assert!(undo_only.starts_with("Always allow covers only changes Undo puts back"), "{undo_only}");
    for kind in ["deleteForGood", "delete", "rule", "settings", "junk"] {
        assert_eq!(refused(&mut s, json!({"action": kind, "accounts": ["sample"]})), undo_only, "{kind}");
    }
    assert_eq!(refused(&mut s, json!({"accounts": ["sample"]})), "`action` is required");
    assert_eq!(refused(&mut s, json!({"action": "flag", "accounts": ["nobody"]})), "no account `nobody`");
    assert_eq!(refused(&mut s, json!({"action": "flag", "accounts": []})), "choose at least one account");
    assert!(refused(&mut s, json!({"action": "flag", "accounts": [3]})).starts_with("`accounts` is a list"));
    assert!(refused(&mut s, json!({"action": "flag"})).starts_with("`accounts` is a list"));
    let many: Vec<String> = (0..1001).map(|i| format!("a{i}")).collect();
    assert!(refused(&mut s, json!({"action": "flag", "accounts": many})).starts_with("`accounts` is a list"));
    let source = json!({"kind": "automation", "name": "Morning sort"});
    assert_eq!(refused(&mut s, json!({"action": "flag", "accounts": ["sample"], "source": source})), "no automation named Morning sort");
    assert!(refused(&mut s, json!({"action": "flag", "accounts": ["sample"], "source": "chats"})).starts_with("`source` is"));
    let command = refused(&mut s, json!({"action": {"kind": "command", "id": "mail.flag"}, "accounts": ["sample"]}));
    // On the window's selection, MailCraft's AI never runs it (`allowing/tests/run_command.rs`).
    assert!(command.starts_with("running mail.flag can't be always allowed"), "{command}");
    assert!(s.prefs.ai.always.is_empty(), "nothing was kept");
}

#[test]
fn the_pause_switch() {
    let mut s = sample_session("always-pause");
    assert_eq!(s.run("assistant.allowPause", &json!({})).unwrap(), json!({"paused": true}));
    assert!(s.prefs.ai.always_paused);
    assert_eq!(s.run("assistant.allowPause", &json!({"on": true})).unwrap(), json!({"paused": true}));
    assert_eq!(s.run("assistant.allowPause", &json!({})).unwrap(), json!({"paused": false}));
    assert_eq!(s.run("assistant.allowed", &json!({})).unwrap()["paused"], json!(false));
}

#[test]
fn a_removed_account_leaves_the_rules() {
    let mut s = sample_session("always-removed");
    let work = add_local(&mut s, "work@studio.example");
    s.run("assistant.allow", &json!({"action": "flag", "accounts": ["sample", work]})).unwrap();
    s.run("assistant.allow", &json!({"action": "addTask", "accounts": [work]})).unwrap();
    s.run("account.remove", &json!({"account": work})).unwrap();
    assert_eq!(s.prefs.ai.always.len(), 1, "the rule for it alone went");
    assert_eq!(s.prefs.ai.always[0].accounts, accounts(&["sample"]));
}

/// A Microsoft account moved to Graph keeps its id (its keys and drafts go with it), but starts
/// again from the server: the rules of Always allow that covered it go, and are asked for again.
/// Its id is never given to an account added later while MailCraft runs, which no rule covers.
#[test]
fn an_account_moved_to_graph_leaves_the_rules_and_its_id_given_again_is_not_covered() {
    let mut s = sample_session("always-graph");
    s.oauth_available = vec!["microsoft".into()];
    let zoe = s.run("account.add", &json!({"email": "zoe@hotmail.com", "oauth": "microsoft"})).unwrap()["account"].as_str().unwrap().to_string();
    s.run("assistant.allow", &json!({"action": "moveMessages", "accounts": [zoe]})).unwrap();
    let graph = s.run("account.useGraph", &json!({"account": zoe})).unwrap()["account"].as_str().unwrap().to_string();
    assert_eq!(graph, zoe, "the same id");
    assert!(s.account(&zoe).is_some_and(|a| a.config.graph.is_some()));
    assert!(s.prefs.ai.always.iter().all(|r| !r.accounts.contains(&zoe)), "{:?}", s.prefs.ai.always);
    assert_eq!(covering(&s.prefs.ai.always, &Allowable::MoveMessages, &accounts(&[&zoe]), &AllowSource::Chats), None);
    // Removed, its id isn't given again to someone else's account, which no rule covers.
    s.run("account.remove", &json!({"account": graph})).unwrap();
    let later = add_local(&mut s, "later@studio.example");
    assert_ne!(later, zoe, "the freed id isn't given again while MailCraft runs");
    assert_eq!(covering(&s.prefs.ai.always, &Allowable::MoveMessages, &accounts(&[&later]), &AllowSource::Chats), None);
}

#[test]
fn an_automation_renamed_keeps_its_rules_and_deleted_loses_them() {
    let mut s = sample_session("always-automations");
    s.run("automation.save", &json!({"name": "Morning sort", "job": "Sort the Inbox"})).unwrap();
    let morning = json!({"kind": "automation", "name": "Morning sort"});
    s.run("assistant.allow", &json!({"action": "moveMessages", "accounts": ["sample"], "source": morning})).unwrap();
    s.run("assistant.allow", &json!({"action": "moveMessages", "accounts": ["sample"]})).unwrap();
    s.run("automation.save", &json!({"name": "Daily sort", "job": "Sort the Inbox", "was": "Morning sort"})).unwrap();
    let daily = AllowSource::Automation { name: "Daily sort".into() };
    assert_eq!(s.prefs.ai.always[0].source, daily, "carried over");
    assert_eq!(s.prefs.ai.always[1].source, AllowSource::Chats);
    // Changed but not renamed: as it was.
    s.run("automation.save", &json!({"name": "Daily sort", "job": "Sort it all", "was": "Daily sort"})).unwrap();
    assert_eq!(s.prefs.ai.always[0].source, daily);
    s.run("automation.delete", &json!({"name": "Daily sort"})).unwrap();
    assert_eq!(s.prefs.ai.always.len(), 1);
    assert_eq!(s.prefs.ai.always[0].source, AllowSource::Chats);
    // One made again under the old name starts with no rule.
    s.run("automation.save", &json!({"name": "Daily sort", "job": "Sort the Inbox"})).unwrap();
    assert!(!s.prefs.ai.always.iter().any(|r| r.source == daily));
}

#[test]
fn only_the_person_grants_always_allow() {
    let s = sample_session("always-person");
    for id in ["assistant.allow", "assistant.allowPause"] {
        let why = s.agent_command(id).unwrap_err();
        assert!(why.starts_with("Only the person using MailCraft says what its AI may do without asking"), "{id}: {why}");
    }
    assert!(s.agent_command("assistant.allowed").is_ok(), "reading them is no grant");
}

#[test]
fn the_rules_are_kept_with_the_settings() {
    let mut s = sample_session("always-kept");
    s.run("assistant.allow", &json!({"action": "changeTask", "accounts": ["sample"]})).unwrap();
    s.run("assistant.allowPause", &json!({"on": true})).unwrap();
    let v = serde_json::to_value(&s.prefs.ai).unwrap();
    assert_eq!(v["always"][0]["action"], json!({"kind": "changeTask"}));
    assert_eq!(v["alwaysPaused"], json!(true));
    let back: crate::AiPrefs = serde_json::from_value(v).unwrap();
    assert_eq!(back, s.prefs.ai);
    let none = serde_json::to_value(crate::AiPrefs::default()).unwrap();
    assert!(none.get("always").is_none() && none.get("alwaysPaused").is_none(), "nothing written when nothing is set: {none}");
}
