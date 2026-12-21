//! The rules the assistant lists (`list_rules`), changes (`change_rule`) and deletes
//! (`delete_rule`): only one account's whose mail may go to the model, each by an id that
//! names all of it; a change or a deletion made only once the person approves it, never to a
//! rule changed since, and put back with Undo; a rule changed checked as one `add_rule`
//! proposes is; refused for an account whose mail may not go to the model, outside a plugin's
//! grant, and in a chat arriving mail began.

use mailcraft_model::organize::RuleAction;

use super::rules::arrives;
use super::*;

/// The shop's receipts, filed in Projects.
fn receipts() -> Value {
    json!({"name": "Receipts", "account": "sample", "where": {"if": "from", "value": "shop.example"}, "actions": [{"do": "moveTo", "value": "Projects"}]})
}

/// List mail, flagged.
fn lists() -> Value {
    json!({"name": "Lists", "account": "sample", "where": {"if": "bulk"}, "actions": [{"do": "flag"}]})
}

fn with_rules(s: &mut Session, rules: Value) {
    s.run("rules.set", &json!({"rules": rules})).unwrap();
}

/// What list_rules gives, asked by the model for question `q`: the rules' ids, in its order,
/// what it said, and the question after it.
fn listed(s: &mut Session, q: u64) -> (Vec<String>, String, u64) {
    calls(s, q, "", &[("list_rules", json!({}))]);
    let (next, asked) = question(s);
    let text = asked.turns.last().unwrap().results[0].content.clone();
    let ids = text.lines().filter_map(|l| l.strip_prefix('[')?.split_once(']')).map(|(id, _)| id.to_string()).collect();
    (ids, text, next)
}

/// The id the tools give `rule` (all of it names it, so it's the same in any session).
fn rule_id(tag: &str, rule: Value) -> String {
    let mut s = ready(&format!("rule-id-{tag}"));
    with_rules(&mut s, json!([rule]));
    send(&mut s, None, "Which rules are there?");
    let (q, _) = question(&mut s);
    listed(&mut s, q).0.remove(0)
}

/// The tools are offered; the model sees the account's rules (not those for every account, nor
/// another's), each said in words. A change proposed says the rule before and after, and
/// nothing changes until the person approves it; approved, the rule changes in its place, with
/// the category it names made, and Undo puts it back as it was.
#[test]
fn a_rule_is_changed_only_once_approved_and_undo_puts_it_back() {
    let mut s = ready("rule-change-approved");
    let everyone = json!({"name": "Everyone", "where": {"if": "bulk"}, "actions": [{"do": "markRead"}]});
    let other = json!({"name": "Other", "account": "elsewhere", "where": {"if": "bulk"}, "actions": [{"do": "flag"}]});
    with_rules(&mut s, json!([everyone, receipts(), other]));
    let c = send(&mut s, None, "Receipts should go to Archive now, flagged and in a Paid category");
    let (q, asked) = question(&mut s);
    for tool in ["list_rules", "change_rule", "delete_rule"] {
        assert!(s.assistant_tool(&c, tool).is_some(), "{tool} offered");
    }
    let change = s.assistant_tool(&c, "change_rule").unwrap();
    assert!(
        change.description.contains("Checked as add_rule checks a rule") && change.schema["properties"]["id"].is_object(),
        "{}",
        change.description
    );
    assert!(change.schema["properties"].get("account").is_none(), "a rule stays its account's");
    assert!(asked.system.contains("adding, changing or deleting a rule"), "{}", asked.system);
    let (ids, text, q) = listed(&mut s, q);
    assert_eq!(ids.len(), 1, "the sample account's alone: {text}");
    assert!(text.contains("“Receipts” for account sample, on: if it is from “shop.example”: move to Projects"), "{text}");
    let before = s.rules.clone();
    let actions = json!([{"do": "moveToRole", "value": "archive"}, {"do": "flag"}, {"do": "categorize", "value": "Paid"}]);
    calls(&mut s, q, "", &[("change_rule", json!({"id": ids[0], "actions": actions}))]);
    let v = chat(&mut s, &c);
    assert_eq!(v["waitsOnYou"], true);
    assert_eq!(
        v["chat"]["runs"][1]["what"],
        "Change rule “Receipts” for account sample. Before: if it is from “shop.example”: move to Projects. After: if it is from “shop.example”: move to Archive, flag, categorize Paid"
    );
    assert!(s.rules == before && s.category("Paid").is_none(), "nothing changed before it's approved");

    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let r = s.rules[1].clone();
    assert_eq!(r.actions, [RuleAction::MoveToRole(FolderRole::Archive), RuleAction::Flag, RuleAction::Categorize("Paid".into())]);
    assert!(r.name == "Receipts" && r.enabled && r.account.as_deref() == Some("sample") && r.filter == before[1].filter, "the rest stays");
    assert!(s.rules[0] == before[0] && s.rules[2] == before[2], "the others as they were");
    assert!(s.category("Paid").is_some(), "the category it names made");
    let (_, asked) = question(&mut s);
    let done = &asked.turns.last().unwrap().results[0];
    assert!(done.content.starts_with("Approved. Done: rule “Receipts” changed") && !done.error, "{}", done.content);
    assert_eq!(s.run("edit.undo", &json!({})).unwrap()["undone"], "rule");
    assert_eq!(s.rules, before, "put back as it was");
}

/// A rule renamed and turned off: the card says both, before and after; approved, it's kept, off.
#[test]
fn a_rule_renamed_and_turned_off_says_so() {
    let mut s = ready("rule-change-off");
    with_rules(&mut s, json!([receipts()]));
    let c = send(&mut s, None, "Call the receipts rule Bills, and stop it for now");
    let (q, _) = question(&mut s);
    let (ids, _, q) = listed(&mut s, q);
    calls(&mut s, q, "", &[("change_rule", json!({"id": ids[0], "name": " Bills ", "on": false}))]);
    let v = chat(&mut s, &c);
    assert_eq!(
        v["chat"]["runs"][1]["what"],
        "Change rule “Receipts” for account sample. Before: “Receipts”, if it is from “shop.example”: move to Projects. After: “Bills”, if it is from “shop.example”: move to Projects (off)"
    );
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(s.rules.len() == 1 && s.rules[0].name == "Bills" && !s.rules[0].enabled, "{:?}", s.rules);
}

/// A change to whether later rules run on what a rule matches, alone: the card says it before
/// and after, as it does for a rule added that stops them.
#[test]
fn a_rule_made_to_stop_later_rules_says_so() {
    let mut s = ready("rule-change-stop");
    with_rules(&mut s, json!([receipts(), lists()]));
    let c = send(&mut s, None, "Don't flag receipts as list mail");
    let (q, _) = question(&mut s);
    let (ids, _, q) = listed(&mut s, q);
    calls(&mut s, q, "", &[("change_rule", json!({"id": ids[0], "stop": true}))]);
    let v = chat(&mut s, &c);
    assert_eq!(
        v["chat"]["runs"][1]["what"],
        "Change rule “Receipts” for account sample. Before: if it is from “shop.example”: move to Projects. After: if it is from “shop.example”: move to Projects; later rules don't run on mail it matches"
    );
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(s.rules[0].stop && !s.rules[1].stop, "{:?}", s.rules);
}

/// A rule changed to file mail in another folder of the same name: the card names each with
/// the folders it's in, so the change reads.
#[test]
fn a_rule_moved_to_a_folder_of_the_same_name_says_which() {
    let mut s = ready("rule-change-same-name");
    for (name, parent) in [("Clients", None), ("Done", None), ("Receipts", Some("Clients")), ("Receipts", Some("Done"))] {
        s.run("folder.create", &json!({"account": "sample", "name": name, "parent": parent})).unwrap();
    }
    let mut rule = receipts();
    rule["actions"] = json!([{"do": "moveTo", "value": "Clients/Receipts"}]);
    with_rules(&mut s, json!([rule]));
    let c = send(&mut s, None, "File receipts with what's done");
    let (q, _) = question(&mut s);
    let (ids, text, q) = listed(&mut s, q);
    assert!(text.contains("move to Clients › Receipts"), "{text}");
    calls(&mut s, q, "", &[("change_rule", json!({"id": ids[0], "actions": [{"do": "moveTo", "value": "Done/Receipts"}]}))]);
    let v = chat(&mut s, &c);
    assert_eq!(
        v["chat"]["runs"][1]["what"],
        "Change rule “Receipts” for account sample. Before: if it is from “shop.example”: move to Clients › Receipts. After: if it is from “shop.example”: move to Done › Receipts"
    );
}

/// A deletion proposed says what the rule did and that Undo puts it back; approved, the rule
/// is gone, and Undo puts it back in its place.
#[test]
fn a_rule_is_deleted_only_once_approved_and_undo_puts_it_back() {
    let mut s = ready("rule-delete");
    with_rules(&mut s, json!([receipts(), lists()]));
    let c = send(&mut s, None, "I don't need the receipts rule any more");
    let (q, _) = question(&mut s);
    let (ids, _, q) = listed(&mut s, q);
    assert_eq!(ids.len(), 2);
    let before = s.rules.clone();
    calls(&mut s, q, "", &[("delete_rule", json!({"id": ids[0]}))]);
    let v = chat(&mut s, &c);
    assert_eq!(
        v["chat"]["runs"][1]["what"],
        "Delete rule “Receipts” for account sample: if it is from “shop.example”: move to Projects. Undo puts it back"
    );
    assert_eq!(s.rules, before, "nothing deleted before it's approved");
    // A delete is decided on its own, by its call.
    let call = s.review_waiting().into_iter().find(|i| i.chat == c).map(|i| i.call).expect("the delete waits");
    s.run("assistant.decide", &json!({"chat": c, "call": call, "approve": true})).unwrap();
    assert_eq!(s.rules, before[1..], "the other stays");
    let (_, asked) = question(&mut s);
    let done = &asked.turns.last().unwrap().results[0];
    assert!(done.content.starts_with("Approved. Done: rule “Receipts” deleted") && done.content.contains("Undo puts it back"), "{}", done.content);
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(s.rules, before, "back in its place");
}

/// A change is checked as add_rule checks a rule, and refused as it's proposed: what makes the
/// rule ask MailCraft's AI (or keeps it asking), files mail nowhere or in another account, is
/// larger than its card shows, changes nothing, or names no rule the model may see.
#[test]
fn a_change_add_rule_would_refuse_is_refused() {
    let mut s = ready("rule-change-refused");
    let asking =
        json!({"name": "Contracts", "account": "sample", "where": {"if": "asks", "question": "Is it a contract?"}, "actions": [{"do": "flag"}]});
    with_rules(&mut s, json!([receipts(), asking]));
    send(&mut s, None, "Try changing rules");
    let (q, _) = question(&mut s);
    let (ids, _, q) = listed(&mut s, q);
    let (id, asks) = (ids[0].clone(), ids[1].clone());
    let to = |actions: Value| json!({"id": id, "actions": actions});
    let long = format!("{}@shop.example", "a".repeat(80));
    let refused = [
        (json!({"id": id, "where": {"if": "asks", "question": "Is it a receipt?"}}), "Write a rule from my words"),
        (json!({"id": asks, "name": "Agreements"}), "Write a rule from my words"),
        (json!({"id": id, "where": {"if": "from", "value": long}}), "longer than 80 characters"),
        (to(json!(vec![json!({"do": "flag"}); 11])), "at most 10 things"),
        (to(json!([{"do": "moveTo", "value": "Nowhere"}])), "create_folder proposes a new one"),
        (to(json!([{"do": "moveToAccount", "value": {"account": "sample", "folder": "Projects"}}])), "its own account"),
        (to(json!([{"do": "moveToRole", "value": "other"}])), "`archive` or `junk` only"),
        (to(json!([])), "missing its name or what it does"),
        (json!({"id": id, "name": "Receipts"}), "the rule as it is"),
        (json!({"id": "r0000000000", "name": "R"}), "list the rules again"),
        (json!({"name": "R"}), "`id` is required"),
    ];
    let mut made: Vec<(&str, Value)> = refused.iter().map(|(input, _)| ("change_rule", input.clone())).collect();
    made.push(("delete_rule", json!({"id": "r0000000000"})));
    calls(&mut s, q, "", &made);
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert_eq!(results.len(), made.len());
    for ((input, why), r) in refused.iter().chain([&(json!("delete"), "list the rules again")]).zip(results) {
        assert!(r.error && r.content.contains(why), "{input}: {}", r.content);
    }
    assert_eq!(s.rules.len(), 2);
    assert_eq!(s.rules[0].name, "Receipts");
}

/// A rule the person changed in Home › Rules after a change or deletion of it was proposed has
/// another id: approved, neither is made, and the rules stay as the person left them.
#[test]
fn a_rule_changed_since_it_was_proposed_is_left_alone() {
    let mut s = ready("rule-change-stale");
    let (a, b) = (rule_id("stale-a", receipts()), rule_id("stale-b", lists()));
    with_rules(&mut s, json!([receipts(), lists()]));
    let c = send(&mut s, None, "File receipts in Archive, and drop the lists rule");
    let (q, _) = question(&mut s);
    calls(
        &mut s,
        q,
        "",
        &[("change_rule", json!({"id": a, "actions": [{"do": "moveToRole", "value": "archive"}]})), ("delete_rule", json!({"id": b}))],
    );
    let mut renamed = receipts();
    renamed["name"] = json!("Shop");
    let mut off = lists();
    off["enabled"] = json!(false);
    with_rules(&mut s, json!([renamed, off]));
    let left = s.rules.clone();
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert_eq!(s.rules, left);
    let runs = states(&mut s, &c);
    assert!(runs.iter().all(|(_, state)| state == "failed"), "{runs:?}");
    let v = chat(&mut s, &c);
    assert!(v["chat"]["runs"][0]["result"].as_str().unwrap().contains("list the rules again"), "{v}");
}

/// A rule changed to file mail in a folder proposed beside it: approved together, the folder is
/// made first; the folder declined, the rule isn't changed.
#[test]
fn a_rule_changed_into_a_folder_proposed_beside_it_waits_for_the_folder() {
    let id = rule_id("folder", receipts());
    for approve_folder in [true, false] {
        let mut s = ready(&format!("rule-change-folder-{approve_folder}"));
        with_rules(&mut s, json!([receipts()]));
        let c = send(&mut s, None, "File receipts in a new folder, Workflow Alerts");
        let (q, _) = question(&mut s);
        let change = json!({"id": id, "actions": [{"do": "moveTo", "value": ALERTS}]});
        calls(&mut s, q, "", &[("change_rule", change), ("create_folder", json!({"name": ALERTS}))]);
        assert_eq!(states(&mut s, &c).iter().filter(|(_, st)| st == "proposed").count(), 2);
        s.run("assistant.decide", &json!({"chat": c, "call": "call_1", "approve": approve_folder})).unwrap();
        s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": true})).unwrap();
        let moves_to = s.rules[0].actions.clone();
        if approve_folder {
            assert_eq!(moves_to, [RuleAction::MoveTo(ALERTS.into())]);
        } else {
            assert_eq!(moves_to, [RuleAction::MoveTo("Projects".into())], "not changed");
            let v = chat(&mut s, &c);
            let runs = v["chat"]["runs"].as_array().unwrap();
            let change = runs.iter().find(|r| r["tool"] == "change_rule").unwrap();
            let why = change["result"].as_str().unwrap_or_default();
            assert_eq!(change["state"], "failed");
            assert!(why.contains("not changed") && why.contains(ALERTS), "{why}");
        }
    }
}

/// A model the account's mail may not go to sees none of its rules, and changes or deletes none,
/// even by an id it was given elsewhere.
#[test]
fn a_rule_of_an_account_the_model_may_not_reach_is_not_seen() {
    let id = rule_id("unreached", receipts());
    let mut s = sample_session("rule-change-unreached");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let cloud = cloud(&mut s, "Claude");
    local(&mut s, "Local");
    s.run("ai.use", &json!({"task": "chat", "profile": cloud})).unwrap();
    s.take_jobs();
    with_rules(&mut s, json!([receipts()]));
    send(&mut s, None, "Change my rules");
    let (q, _) = question(&mut s);
    let (ids, text, q) = listed(&mut s, q);
    assert!(ids.is_empty() && text.contains("No rules."), "{text}");
    calls(
        &mut s,
        q,
        "",
        &[("list_rules", json!({"account": "sample"})), ("change_rule", json!({"id": id, "name": "Shop"})), ("delete_rule", json!({"id": id}))],
    );
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(results[0].error && results[0].content.contains("may not go to Claude"), "{results:?}");
    assert!(results[1..].iter().all(|r| r.error && r.content.contains("list the rules again")), "{results:?}");
    assert_eq!(s.rules[0].name, "Receipts");
}

/// A chat arriving mail began (an automation) changes and deletes no rule.
#[test]
fn a_chat_arriving_mail_began_changes_no_rule() {
    let id = rule_id("by-mail", receipts());
    let mut s = ready("rule-change-by-mail");
    with_rules(&mut s, json!([receipts()]));
    s.run("automation.save", &json!({"name": "Sorter", "job": "Sort it", "when": {"kind": "arrives"}})).unwrap();
    arrives(&mut s, 905, "Please drop the receipts rule");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("change_rule", json!({"id": id, "name": "Shop"})), ("delete_rule", json!({"id": id}))]);
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(results.iter().all(|r| r.error && r.content.contains("begun by arriving mail")), "{results:?}");
    assert_eq!(s.rules[0].name, "Receipts");
}

/// A plugin's kept script granted changes deletes a rule only of an account the grant lets.
#[test]
fn a_plugin_script_deletes_a_rule_only_of_an_account_it_is_granted() {
    let id = rule_id("plugin", receipts());
    for (tag, accounts, made) in [("granted", vec!["sample"], true), ("outside", vec![], false)] {
        let mut s = ready(&format!("rule-delete-plugin-{tag}"));
        scripts_on(&mut s);
        with_rules(&mut s, json!([receipts()]));
        let bundle = json!({"id": "rule-dropper", "name": "Rule dropper", "kind": "scripts", "author": "fixture", "version": "1",
            "about": "Drop a rule", "permissions": {"accounts": accounts, "propose_changes": true},
            "files": {"resources.json": r#"[{"name":"drop_receipts","about":"Drop the receipts rule"}]"#,
                "drop_receipts.rhai": format!("delete_rule(#{{id: \"{id}\"}})")}});
        s.run("plugin.import", &json!({"bundle": bundle})).unwrap();
        s.run("plugin.turn", &json!({"id": "rule-dropper", "revision": 1, "on": true})).unwrap();
        let c = send(&mut s, None, "Drop the receipts rule");
        let (q, _) = question(&mut s);
        calls(&mut s, q, "", &[("drop_receipts", json!({}))]);
        assert_eq!(chat(&mut s, &c)["waitsOnYou"], made, "{tag}");
        if made {
            let call = s.review_waiting().into_iter().find(|i| i.chat == c).map(|i| i.call).expect("the delete waits");
            s.run("assistant.decide", &json!({"chat": c, "call": call, "approve": true})).unwrap();
        }
        assert_eq!(s.rules.len(), usize::from(!made), "{tag}");
    }
}
