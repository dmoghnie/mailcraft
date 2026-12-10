//! Gap 26 against the fake Graph server: a Microsoft 365 mailbox's Inbox rules, read through the
//! account's worker as MailCraft's own with their exceptions and forwarding beside, and changed
//! as EWS's are: a section not changed isn't sent, one changed goes whole with what MailCraft
//! doesn't show of it as it came; a change that can't leave that so is refused.

use std::sync::Arc;

use mailcraft_model::job::Secret;
use mailcraft_model::organize::{Condition, Importance, Rule, RuleAction, ServerExtras, ServerRule, ServerRuleOp, ServerRules, TextOp};
use mailcraft_model::{Event, Job, SyncStatus};
use mailcraft_store::Store;

use super::*;
use crate::waiting::until;

/// A rule as Outlook on the web makes it: words of the body, high importance, a size and a
/// condition MailCraft doesn't show; an exception on the subject and one on the categories;
/// forwarding to a person in the organisation and to an outside address, redirecting, a copy to
/// a folder (unshown) and a move, stopping there.
fn outlooks(projects: &str, drafts: &str) -> Value {
    json!({
        "displayName": "Big ones", "sequence": 2, "isEnabled": true, "hasError": false, "isReadOnly": false,
        "conditions": {
            "bodyContains": ["contract"], "importance": "high", "sentOnlyToMe": true,
            "withinSizeRange": {"minimumSize": 100, "maximumSize": 0}, "subjectContains": null,
        },
        "exceptions": {"categories": ["Personal"], "subjectContains": ["draft"]},
        "actions": {
            "copyToFolder": drafts, "moveToFolder": projects, "stopProcessingRules": true,
            "forwardTo": [
                {"emailAddress": {"name": "Legal Team", "address": "legal@contoso.example"}},
                {"emailAddress": {"name": "Me at home", "address": "me@home.example"}},
            ],
            "redirectTo": [{"emailAddress": {"address": "assistant@contoso.example"}}],
        },
    })
}

/// A rule whose importance MailCraft doesn't show (normal), and a word of the subject.
fn plain() -> Value {
    json!({
        "displayName": "Plain", "sequence": 1, "isEnabled": true,
        "conditions": {"subjectContains": ["report"], "importance": "normal"},
        "actions": {"markAsRead": true},
    })
}

struct Mailbox {
    pool: crate::worker::Pool,
    server: Server,
}

/// A mailbox with an Inbox, Drafts and a Projects folder and the two rules, its account online.
fn mailbox(name: &str) -> Mailbox {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    let drafts = d.folder("Drafts", None, Some("drafts"));
    let projects = d.folder("Projects", None, None);
    d.add_rule(plain());
    d.add_rule(outlooks(&projects, &drafts));
    let server = serve(d);
    let store = Store::open(crate::data_files::scratch::scratch(&format!("graph-rules-{name}"))).unwrap();
    let mut pool = crate::worker::Pool::new(store, Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account("a1", &server.base), password: Some(Secret(TOKEN.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    Mailbox { pool, server }
}

fn said(m: &mut Mailbox, job: Job) -> (Option<ServerRules>, Option<String>) {
    m.pool.submit(job);
    let seen = until(&m.pool, "the rules", |e| matches!(e, Event::ServerRules { .. }));
    match seen.into_iter().last() {
        Some(Event::ServerRules { rules, error, .. }) => (rules, error),
        other => panic!("{other:?}"),
    }
}

fn read(m: &mut Mailbox) -> ServerRules {
    let (rules, error) = said(m, Job::GetServerRules { account: "a1".into() });
    assert_eq!(error, None);
    rules.expect("the rules")
}

fn set(m: &mut Mailbox, ops: Vec<ServerRuleOp>) -> (Option<ServerRules>, Option<String>) {
    said(m, Job::SetServerRules { account: "a1".into(), ops, drop_outlook_list: false, keywords: Vec::new() })
}

fn find(rules: &ServerRules, name: &str) -> ServerRule {
    rules.rules.iter().find(|r| r.name == name).cloned().expect(name)
}

/// The rule called `name` as the fake has it.
fn on_server(m: &Mailbox, name: &str) -> Value {
    m.server.data.lock().unwrap().rule(name).cloned().expect(name)
}

/// The last request's body the client sent to change a rule.
fn last_change(m: &Mailbox) -> String {
    m.server.data.lock().unwrap().calls.iter().rev().find(|c| c.starts_with("PATCH") || c.starts_with("POST")).cloned().unwrap_or_default()
}

/// Read in the server's order, MailCraft's own with what's beside: the body, importance and size
/// among its conditions, its exception, forwards and redirect beside, its folder by its path,
/// and the parts MailCraft doesn't show named.
#[test]
fn rules_on_microsoft_365_are_read_with_all_they_do_said() {
    let mut m = mailbox("read");
    let rules = read(&mut m);
    assert!(!rules.outlook_list);
    let names: Vec<&str> = rules.rules.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Plain", "Big ones"]);
    let big = find(&rules, "Big ones");
    let rule = big.rule.clone().expect("MailCraft's own");
    assert_eq!(
        rule.filter,
        Condition::all(vec![
            Condition::Preview { value: "contract".into(), op: TextOp::Contains },
            Condition::Importance { value: Importance::High },
            Condition::Larger { kb: 100 },
        ])
    );
    assert_eq!((rule.actions, rule.stop), (vec![RuleAction::MoveTo("Projects".into())], true));
    assert_eq!(big.extras.except, [Condition::subject("draft")]);
    assert_eq!(big.extras.forward_to, ["legal@contoso.example", "me@home.example"]);
    assert_eq!(big.extras.redirect_to, ["assistant@contoso.example"]);
    assert_eq!(big.extras.kept, ["sentOnlyToMe", "categories", "copyToFolder"]);
    assert_eq!(find(&rules, "Plain").extras.kept, ["importance"]);
}

/// Changed here: only the sections changed are sent, each whole, what MailCraft doesn't show
/// in them as it came; the person still forwarded to as Graph had them (their name too).
/// Renamed and turned off, nothing of what it does is sent.
#[test]
fn a_rule_changed_here_keeps_what_mailcraft_does_not_show() {
    let mut m = mailbox("change");
    let rules = read(&mut m);
    let was = find(&rules, "Big ones");
    let before = on_server(&m, "Big ones");
    let mut rule = was.rule.clone().unwrap();
    rule.filter = Condition::all(vec![
        Condition::Preview { value: "agreement".into(), op: TextOp::Contains },
        Condition::Importance { value: Importance::High },
        Condition::Larger { kb: 100 },
    ]);
    let extras = ServerExtras {
        except: vec![Condition::subject("draft"), Condition::from("newsletter")],
        forward_to: vec!["legal@contoso.example".into(), "me@phone.example".into()],
        ..was.extras.clone()
    };
    let now = ServerRule { rule: Some(rule.clone()), extras: extras.clone(), ..was.clone() };
    let (after, error) = set(&mut m, vec![ServerRuleOp::Set { was, now }]);
    assert_eq!(error, None);
    let changed = on_server(&m, "Big ones");
    assert_eq!(changed["conditions"]["sentOnlyToMe"], true);
    assert_eq!(changed["conditions"]["withinSizeRange"], before["conditions"]["withinSizeRange"], "as it came, its 0 too");
    assert_eq!(changed["conditions"]["bodyContains"], json!(["agreement"]));
    assert_eq!(changed["exceptions"]["categories"], json!(["Personal"]));
    assert_eq!(changed["exceptions"]["senderContains"], json!(["newsletter"]));
    for kept in ["copyToFolder", "redirectTo", "moveToFolder", "stopProcessingRules"] {
        assert_eq!(changed["actions"][kept], before["actions"][kept], "{kept}");
    }
    assert_eq!(changed["actions"]["forwardTo"][0], before["actions"]["forwardTo"][0], "a person kept with their name");
    assert_eq!(changed["actions"]["forwardTo"][1], json!({"emailAddress": {"address": "me@phone.example"}}));
    assert_eq!(changed["actions"]["forwardTo"].as_array().map(Vec::len), Some(2), "the one dropped is gone");
    let back = find(&after.unwrap(), "Big ones");
    assert_eq!(back.rule.as_ref().map(|r| &r.filter), Some(&rule.filter));
    assert_eq!(back.extras.forward_to, extras.forward_to);

    // Renamed and off: what it does isn't sent, and stays as it is.
    let was = back;
    let what = |v: &Value| (v["conditions"].clone(), v["exceptions"].clone(), v["actions"].clone());
    let before = what(&on_server(&m, "Big ones"));
    let now =
        ServerRule { name: "Big ones, off".into(), enabled: false, rule: was.rule.clone().map(|r| Rule { enabled: false, ..r }), ..was.clone() };
    let (_, error) = set(&mut m, vec![ServerRuleOp::Set { was, now }]);
    assert_eq!(error, None);
    let renamed = on_server(&m, "Big ones, off");
    assert_eq!((renamed["isEnabled"].clone(), what(&renamed)), (json!(false), before));
    assert!(last_change(&m).starts_with("PATCH"), "{}", last_change(&m));
}

/// A new rule typed here goes to the server with its forward as typed and its folder's id;
/// moved, the two rules change places; deleted, it goes.
#[test]
fn rules_made_moved_and_deleted_here_are_so_on_the_server() {
    let mut m = mailbox("made");
    let rules = read(&mut m);
    let projects = m.server.data.lock().unwrap().by_name("Projects").map(|f| f.id.clone()).unwrap();
    let rule = Rule {
        name: "Receipts".into(),
        enabled: true,
        account: None,
        filter: Condition::all(vec![Condition::from("shop"), Condition::Smaller { kb: 500 }]),
        actions: vec![RuleAction::MarkRead, RuleAction::MoveTo("Projects".into())],
        stop: false,
        sent: false,
    };
    let extras = ServerExtras { forward_to: vec!["books@accountant.example".into()], ..Default::default() };
    let now =
        ServerRule { name: "Receipts".into(), priority: 3, enabled: true, rule: Some(rule.clone()), extras: extras.clone(), ..Default::default() };
    let (after, error) = set(&mut m, vec![ServerRuleOp::Create { now }]);
    assert_eq!(error, None);
    let made = on_server(&m, "Receipts");
    assert_eq!(made["actions"]["moveToFolder"], json!(projects));
    assert_eq!(made["actions"]["forwardTo"], json!([{"emailAddress": {"address": "books@accountant.example"}}]));
    assert_eq!(made["conditions"]["withinSizeRange"], json!({"maximumSize": 500}));
    assert!(made.get("exceptions").is_none(), "none said");
    let after = after.unwrap();
    let receipts = find(&after, "Receipts");
    assert_eq!(receipts.rule.as_ref().map(|r| (&r.filter, &r.actions)), Some((&rule.filter, &rule.actions)));
    assert_eq!(receipts.extras, extras);

    let (plain, big) = (find(&rules, "Plain"), find(&rules, "Big ones"));
    let ops = vec![
        ServerRuleOp::Set { now: ServerRule { priority: 1, ..big.clone() }, was: big },
        ServerRuleOp::Set { now: ServerRule { priority: 2, ..plain.clone() }, was: plain },
    ];
    let (after, error) = set(&mut m, ops);
    assert_eq!(error, None);
    let names: Vec<String> = after.unwrap().rules.into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["Big ones", "Plain", "Receipts"]);

    let (_, error) = set(&mut m, vec![ServerRuleOp::Delete { was: receipts }]);
    assert_eq!(error, None);
    assert!(m.server.data.lock().unwrap().rule("Receipts").is_none());
}

/// Refused, and nothing sent: a condition of a kind MailCraft keeps as it is (an importance
/// beside the one it doesn't show), a forward to what isn't an address, and a change to a rule
/// another program changed since it was read.
#[test]
fn a_change_that_would_change_what_is_kept_is_refused() {
    let mut m = mailbox("refused");
    let rules = read(&mut m);
    let updates = m.server.data.lock().unwrap().rule_updates;
    let plain = find(&rules, "Plain");
    let mut high = plain.rule.clone().unwrap();
    high.filter = Condition::all(vec![Condition::subject("report"), Condition::Importance { value: Importance::High }]);
    let (_, error) = set(&mut m, vec![ServerRuleOp::Set { now: ServerRule { rule: Some(high), ..plain.clone() }, was: plain.clone() }]);
    assert!(error.is_some_and(|e| e.contains("doesn't show")));

    let big = find(&rules, "Big ones");
    let typo = ServerExtras { forward_to: vec!["me at home".into()], ..big.extras.clone() };
    let (_, error) = set(&mut m, vec![ServerRuleOp::Set { now: ServerRule { extras: typo, ..big.clone() }, was: big.clone() }]);
    assert!(error.is_some_and(|e| e.contains("“me at home”")));
    assert_eq!(m.server.data.lock().unwrap().rule_updates, updates, "nothing sent");

    // Changed in Outlook meanwhile: left as Outlook made it.
    if let Some(r) = m.server.data.lock().unwrap().rules.iter_mut().find(|r| r["displayName"] == "Plain") {
        r["actions"] = json!({"delete": true});
    }
    let now = ServerRule { name: "Plain again".into(), ..plain.clone() };
    let (back, error) = set(&mut m, vec![ServerRuleOp::Set { was: plain, now }]);
    assert!(error.is_some_and(|e| e.contains("another program")));
    assert!(back.is_some_and(|r| r.rules.iter().any(|r| r.name == "Plain")));
    assert_eq!(on_server(&m, "Plain")["actions"], json!({"delete": true}));
}

/// The fuzz target's seed: its rules read, each, unchanged, written as the server gave it, and
/// with its first word changed, read back as changed with what MailCraft doesn't show kept.
#[test]
fn the_seed_of_rules_reads_and_is_written_back() {
    use crate::exchange_rules::graph;
    let seed = include_str!("../../../../../../fuzz/seeds/graph_rules/rules.json");
    let rules = graph::read_rules_answer(seed).unwrap();
    let [plain, big] = rules.rules.as_slice() else { panic!("{rules:?}") };
    assert!(!plain.enabled && plain.extras.kept == ["importance"]);
    assert_eq!(big.extras.forward_attached_to, ["archive@contoso.example"]);
    for r in &rules.rules {
        let rule = r.rule.clone().unwrap();
        let same: Value = serde_json::from_str(&graph::rule_written_over(r, &rule, &r.extras).unwrap()).unwrap();
        assert_eq!(same, serde_json::from_str::<Value>(&r.raw).unwrap());
    }
    let mut changed = big.rule.clone().unwrap();
    if let Condition::All { of } = &mut changed.filter {
        of[0] = Condition::Preview { value: "agreement".into(), op: TextOp::Contains };
    }
    let written: Value = serde_json::from_str(&graph::rule_written_over(big, &changed, &big.extras).unwrap()).unwrap();
    assert_eq!(written["conditions"]["bodyContains"], json!(["agreement"]));
    assert_eq!(written["conditions"]["sentOnlyToMe"], true);
    assert_eq!(written["actions"], serde_json::from_str::<Value>(&big.raw).unwrap()["actions"], "actions as they came");
}

/// A rule with no conditions runs on every message (Outlook's "apply to every message"): read
/// so, apart from one whose conditions are all ones MailCraft doesn't show, and apart from one
/// whose only part MailCraft doesn't show is an exception or an action.
#[test]
fn a_rule_with_no_conditions_is_told_from_one_whose_conditions_are_not_shown() {
    use crate::exchange_rules::graph;
    let forward = json!({"forwardTo": [{"emailAddress": {"address": "me@gmail.example"}}]});
    let rule = |conditions: Value, exceptions: Value| {
        json!({"id": "R1", "displayName": "Out", "sequence": 1, "isEnabled": true,
               "conditions": conditions, "exceptions": exceptions, "actions": forward})
    };
    for (r, kept, filter_empty) in [
        (rule(json!({}), json!({"categories": ["Personal"]})), false, true),
        (rule(json!({"sentOnlyToMe": true}), json!({})), true, true),
        (rule(json!({"subjectContains": ["x"], "sentOnlyToMe": true}), json!({})), true, false),
    ] {
        let rules = graph::read_rules_answer(&json!({"value": [r]}).to_string()).unwrap();
        let [one] = rules.rules.as_slice() else { panic!("{rules:?}") };
        assert_eq!(one.extras.kept_conditions, kept, "{r}");
        assert_eq!(one.rule.as_ref().is_some_and(|r| r.filter.tests().is_empty()), filter_empty, "{r}");
    }
}
