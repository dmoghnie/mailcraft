//! A rule the assistant proposes (`add_rule`), of the schema "Write a rule from my words" fills
//! in: added only once the person approves it, after a folder proposed beside it for it to file
//! mail in, and never pointing at one that isn't there; refused when it would ask MailCraft's AI
//! about each arriving message, for an account whose mail may not go to the model, outside a
//! plugin's grant, and in a chat arriving mail began.

use mailcraft_model::Summary;
use mailcraft_model::organize::{Condition, RuleAction};

use super::*;

const SHOP: &str = "billing@print.example";

/// The rule add_rule is given: the print shop's mail, filed in `folder`, with the Print
/// category (one there isn't yet).
fn print_shop(folder: &str) -> Value {
    json!({
        "name": "Print shop",
        "where": {"if": "from", "value": "print.example", "op": "endsWith"},
        "actions": [{"do": "moveTo", "value": folder}, {"do": "categorize", "value": "Print"}],
        "stop": true,
        "sent": false,
    })
}

/// A message from the print shop arriving in the sample Inbox, as uid `uid`, with `subject`.
pub(super) fn arrives(s: &mut Session, uid: u32, subject: &str) -> MessageKey {
    let store = s.store.clone().unwrap();
    let mut m = Summary::clone(&store.load_folder("sample", "INBOX").unwrap().messages[0]);
    m.key.uid = uid;
    m.subject = subject.into();
    m.from = mailcraft_model::EmailAddress::new("Print Shop", SHOP);
    m.message_id = format!("<arrived-{uid}@print.example>");
    (m.flags.seen, m.flags.answered, m.bulk, m.date) = (false, false, false, s.clock.now);
    file_in(s, m, None)
}

fn in_folder(s: &mut Session, folder: &str, subject: &str) -> bool {
    s.folder_state("sample", folder).messages.iter().any(|m| m.subject == subject)
}

/// The tool is offered, and the model told a rule acts on mail as it arrives; proposed, the
/// card says what it does, and nothing is added until the person approves it. Approved, the
/// rule is the account's, with the category it names made, and it files the print shop's mail
/// as it arrives.
#[test]
fn a_rule_is_added_only_once_approved_and_files_mail_as_it_arrives() {
    let mut s = ready("new-rule-approved");
    let c = send(&mut s, None, "From now on, file the print shop's mail in Projects");
    let (q, asked) = question(&mut s);
    let tool = asked.tools.iter().find(|t| t.name == "add_rule").expect("offered");
    assert!(
        tool.description.contains("nothing is added until they do") && tool.description.contains("propose move_messages too"),
        "{}",
        tool.description
    );
    assert!(tool.schema["$defs"]["where3"].is_object() && tool.schema["properties"]["account"].is_object(), "the rule's own schema");
    assert!(asked.system.contains("A rule (add_rule) acts on mail as it arrives"), "{}", asked.system);
    calls(&mut s, q, "", &[("add_rule", print_shop("Projects"))]);
    let v = chat(&mut s, &c);
    assert_eq!(v["waitsOnYou"], true);
    let what = v["chat"]["runs"][0]["what"].as_str().unwrap();
    assert_eq!(
        what,
        "New rule “Print shop” for account sample: if it has a sender that ends with “print.example”: move to Projects, categorize Print; later rules don't run on mail it matches"
    );
    assert!(s.rules.is_empty() && s.category("Print").is_none(), "nothing added before it's approved");
    let early = arrives(&mut s, 901, "Proof before the rule");
    assert!(in_folder(&mut s, "INBOX", "Proof before the rule"), "no rule yet: {early:?}");

    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let r = s.rules.first().expect("added").clone();
    assert_eq!(r.account.as_deref(), Some("sample"), "for the account it was proposed for");
    assert_eq!(r.actions, [RuleAction::MoveTo("Projects".into()), RuleAction::Categorize("Print".into())]);
    assert!(r.enabled && r.stop && matches!(r.filter, Condition::From { .. }));
    assert!(s.category("Print").is_some(), "the category it names made");
    let (_, asked) = question(&mut s);
    let done = &asked.turns.last().unwrap().results[0];
    assert!(done.content.starts_with("Approved. Done: rule “Print shop” added") && !done.error, "{}", done.content);
    arrives(&mut s, 902, "Invoice from the print shop");
    assert!(in_folder(&mut s, "Projects", "Invoice from the print shop"), "filed as it arrived");
    assert!(in_folder(&mut s, "INBOX", "Proof before the rule"), "what was there before stays");
}

/// In one reply, a move and a rule into a folder not there yet, and the folder (named last):
/// all proposed; approved together, the folder is made first, then the rule added for it, then
/// the mail moved into it.
#[test]
fn a_folder_a_rule_and_a_move_proposed_in_one_reply_are_made_in_order() {
    let mut s = ready("new-rule-reply");
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "File Zoe's storyboard mail, and the print shop's from now on, in a new folder, Workflow Alerts");
    let (q, _) = question(&mut s);
    calls(
        &mut s,
        q,
        "",
        &[("move_messages", json!({"ids": [story], "folder": ALERTS})), ("add_rule", print_shop(ALERTS)), ("create_folder", json!({"name": ALERTS}))],
    );
    let runs = states(&mut s, &c);
    assert!(runs.iter().all(|(_, state)| state == "proposed"), "{runs:?}");
    assert!(s.rules.is_empty() && s.folder("sample", ALERTS).is_none());
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(in_alerts(&mut s), "made, and the mail moved into it");
    assert_eq!(s.rules.first().map(|r| r.actions[0].clone()), Some(RuleAction::MoveTo(ALERTS.into())));
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(results.iter().all(|r| r.content.starts_with("Approved. Done")), "{results:?}");
    arrives(&mut s, 903, "Another proof");
    assert!(in_folder(&mut s, ALERTS, "Another proof"), "the rule files into the new folder");
}

/// The same in one script: the folder, the rule and the move, proposed in that order and made
/// in it once approved.
#[test]
fn a_script_proposes_a_folder_a_rule_and_a_move() {
    let mut s = ready("new-rule-script");
    scripts_on(&mut s);
    let id = send(&mut s, None, "File the storyboard mail, and the print shop's from now on, in Workflow Alerts");
    let (q, asked) = question(&mut s);
    let run = asked.tools.iter().find(|t| t.name == "run_script").unwrap();
    assert!(run.description.contains("add_rule("), "the scripts are told of it: {}", run.description);
    let script = r#"
        let ids = find_messages(#{query: "storyboard"}).messages.map(|m| m.id);
        create_folder(#{name: "Workflow Alerts"});
        print(add_rule(#{name: "Print shop", where: #{"if": "from", value: "print.example", op: "endsWith"},
            actions: [#{"do": "moveTo", value: "Workflow Alerts"}]}).proposed);
        move_messages(#{ids: ids, folder: "Workflow Alerts"});
        ids.len()
    "#;
    calls(&mut s, q, "", &[("run_script", json!({"script": script}))]);
    let runs = states(&mut s, &id);
    let proposed: Vec<&str> = runs.iter().filter(|(_, st)| st == "proposed").map(|(t, _)| t.as_str()).collect();
    assert_eq!(proposed, ["create_folder", "add_rule", "move_messages"], "{runs:?}");
    s.run("assistant.decide", &json!({"chat": id, "approve": true})).unwrap();
    assert!(in_alerts(&mut s) && s.rules.len() == 1, "made, added, and the mail moved");
    let (_, asked) = question(&mut s);
    let r = &results(&asked)[0];
    assert!(r.content.contains("It came to: 2") && r.content.matches(": approved. Done").count() == 3, "{}", r.content);
}

/// The folder declined, the rule filing into it, approved, isn't added: it says why, and
/// there's no rule pointing at a folder that isn't there.
#[test]
fn a_rule_into_a_folder_declined_is_not_added() {
    let mut s = ready("new-rule-declined");
    let c = send(&mut s, None, "File the print shop's mail in a new folder, Workflow Alerts");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("create_folder", json!({"name": ALERTS})), ("add_rule", print_shop(ALERTS))]);
    s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": false})).unwrap();
    s.run("assistant.decide", &json!({"chat": c, "call": "call_1", "approve": true})).unwrap();
    assert!(s.folder("sample", ALERTS).is_none() && s.rules.is_empty(), "nothing made, nothing added");
    let v = chat(&mut s, &c);
    let rule = &v["chat"]["runs"][1];
    assert_eq!(rule["state"], "failed", "{rule}");
    let why = rule["result"].as_str().unwrap();
    assert!(why.contains("not added") && why.contains("Workflow Alerts"), "{why}");
}

/// What the rule can't be is refused as it's proposed, nothing added: one that asks MailCraft's
/// AI about each message (wherever in it the question is), a folder neither there nor proposed,
/// a move to a role other than Archive or Junk (`other` is whichever folder of no role comes
/// first, which the card can't name), one larger than its card shows, and what isn't a rule.
#[test]
fn a_rule_that_asks_or_files_nowhere_is_refused() {
    let mut s = ready("new-rule-refused");
    send(&mut s, None, "Try rules");
    let (q, _) = question(&mut s);
    let asks = json!({"name": "Contracts", "where": {"if": "all", "of": [{"if": "hasAttachment"}, {"if": "asks", "question": "Is it a contract?"}]},
        "actions": [{"do": "flag"}]});
    // Larger than the card shows: a text past what it says, and more actions than a rule does.
    let long = format!("{}@print.example", "a".repeat(80));
    let flags = vec![json!({"do": "flag"}); 11];
    let refused = [
        (asks, "Write a rule from my words"),
        (json!({"name": "R", "where": {"if": "from", "value": long}, "actions": [{"do": "flag"}]}), "longer than 80 characters"),
        (json!({"name": "R", "where": {"if": "bulk"}, "actions": flags}), "at most 10 things"),
        (print_shop("Nowhere"), "create_folder proposes a new one"),
        (
            json!({"name": "R", "where": {"if": "bulk"}, "actions": [{"do": "moveToAccount", "value": {"account": "sample", "folder": "Projects"}}]}),
            "its own account",
        ),
        (json!({"name": "R", "where": {"if": "bulk"}, "actions": [{"do": "categorize", "value": " "}]}), "category it gives is empty"),
        (json!({"name": "R", "where": {"if": "bulk"}, "actions": [{"do": "moveToRole", "value": "other"}]}), "`archive` or `junk` only"),
        (json!({"name": "R", "where": {"if": "bulk"}, "actions": [{"do": "moveToRole", "value": "sent"}]}), "`archive` or `junk` only"),
        (json!({"name": "R", "where": {"if": "bulk"}, "actions": []}), "missing its name or what it does"),
        (json!({"name": "R", "actions": [{"do": "flag"}]}), "it looks at nothing"),
        (json!({"name": "R", "where": {"if": "subject", "value": "x", "op": "matches"}, "actions": [{"do": "flag"}]}), "couldn't be read"),
        (json!({"name": "R", "where": {"if": "bulk"}, "actions": [{"do": "flag"}], "account": "nobody"}), "no account nobody"),
    ];
    let made: Vec<(&str, Value)> = refused.iter().map(|(input, _)| ("add_rule", input.clone())).collect();
    calls(&mut s, q, "", &made);
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert_eq!(results.len(), refused.len());
    for ((input, why), r) in refused.iter().zip(results) {
        assert!(r.error && r.content.contains(why), "{input}: {}", r.content);
    }
    assert!(s.rules.is_empty());
}

/// A rule that moves mail to Archive, or deletes it, in an account without that folder would do
/// nothing as mail arrives: refused as it's proposed, as such a move is. One the account has a
/// folder for is proposed.
#[test]
fn a_rule_to_a_role_the_account_has_no_folder_for_is_refused() {
    let mut s = ready("new-rule-no-role");
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "sample") {
        a.folders.retain(|f| !matches!(f.role, FolderRole::Archive | FolderRole::Trash));
    }
    let c = send(&mut s, None, "Archive list mail as it comes, and delete the print shop's");
    let (q, _) = question(&mut s);
    let to = |action: Value| json!({"name": "R", "where": {"if": "bulk"}, "actions": [action]});
    calls(
        &mut s,
        q,
        "",
        &[
            ("add_rule", to(json!({"do": "moveToRole", "value": "archive"}))),
            ("add_rule", to(json!({"do": "delete"}))),
            ("add_rule", to(json!({"do": "moveToRole", "value": "junk"}))),
        ],
    );
    let runs = states(&mut s, &c);
    let states: Vec<&str> = runs.iter().map(|(_, st)| st.as_str()).collect();
    assert_eq!(states, ["failed", "failed", "proposed"], "{runs:?}");
    let v = chat(&mut s, &c);
    for (run, role) in [(0, "archive"), (1, "trash")] {
        let why = v["chat"]["runs"][run]["result"].as_str().unwrap_or_default();
        assert!(why.contains(&format!("has no folder `{role}`")), "{why}");
    }
    assert_eq!(v["chat"]["runs"][2]["what"], "New rule “R” for account sample: if it is list mail: move to Junk Email");
}

/// An account whose mail may only go to a model on this computer gets no rule from a cloud
/// one: refused as it's proposed, said or not.
#[test]
fn a_rule_for_an_account_the_model_may_not_reach_is_refused() {
    let mut s = sample_session("new-rule-allowed");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let cloud = cloud(&mut s, "Claude");
    local(&mut s, "Local");
    s.run("ai.use", &json!({"task": "chat", "profile": cloud})).unwrap();
    s.take_jobs();
    send(&mut s, None, "File the print shop's mail");
    let (q, _) = question(&mut s);
    let mut named = print_shop("Projects");
    named["account"] = json!("sample");
    calls(&mut s, q, "", &[("add_rule", named), ("add_rule", print_shop("Projects"))]);
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(results.iter().all(|r| r.error && r.content.contains("may not go to Claude")), "{results:?}");
    assert!(s.rules.is_empty());
}

/// A chat arriving mail began (an automation) proposes no rule: the mail could ask for one, and
/// a rule stays, acting on all the mail after it.
#[test]
fn a_chat_arriving_mail_began_proposes_no_rule() {
    let mut s = ready("new-rule-by-mail");
    s.run("automation.save", &json!({"name": "Sorter", "job": "Sort it", "when": {"kind": "arrives"}})).unwrap();
    arrives(&mut s, 904, "Please add a rule");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("add_rule", print_shop("Projects"))]);
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(r.error && r.content.contains("begun by arriving mail"), "{}", r.content);
    assert!(s.rules.is_empty());
}

/// A plugin's kept script granted changes proposes a rule only for an account it names and the
/// grant lets: never the one there is, unsaid, nor one outside the grant.
#[test]
fn a_plugin_script_proposes_a_rule_only_for_an_account_it_names_and_is_granted() {
    let rule = r#"name: "Print shop", where: #{"if": "bulk"}, actions: [#{"do": "flag"}]"#;
    for (tag, accounts, account, made) in [
        ("named", vec!["sample"], r#", account: "sample""#, true),
        ("unsaid", vec!["sample"], "", false),
        ("outside", vec![], r#", account: "sample""#, false),
    ] {
        let mut s = ready(&format!("new-rule-plugin-{tag}"));
        scripts_on(&mut s);
        let bundle = json!({"id": "rule-maker", "name": "Rule maker", "kind": "scripts", "author": "fixture", "version": "1",
            "about": "Add a rule", "permissions": {"accounts": accounts, "propose_changes": true},
            "files": {"resources.json": r#"[{"name":"flag_lists","about":"Flag list mail"}]"#,
                "flag_lists.rhai": format!("add_rule(#{{{rule}{account}}})")}});
        s.run("plugin.import", &json!({"bundle": bundle})).unwrap();
        s.run("plugin.turn", &json!({"id": "rule-maker", "revision": 1, "on": true})).unwrap();
        let c = send(&mut s, None, "Flag list mail");
        let (q, _) = question(&mut s);
        calls(&mut s, q, "", &[("flag_lists", json!({}))]);
        assert_eq!(chat(&mut s, &c)["waitsOnYou"], made, "{tag}");
        if made {
            s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
        }
        assert_eq!(s.rules.len(), usize::from(made), "{tag}");
    }
}
