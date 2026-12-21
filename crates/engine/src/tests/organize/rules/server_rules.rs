//! Issue #139: an Exchange mailbox's Inbox rules on its server, as the session asks for them,
//! shows them and turns what's done to them into changes for the server.

use mailcraft_model::organize::{Condition, KEPT_REPLY, Rule, RuleAction, ServerExtras, ServerRule, ServerRuleOp, ServerRules};

use crate::ServerRulesState;

use super::*;

fn exchange(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    (s, id)
}

fn rule(name: &str, word: &str) -> Rule {
    Rule {
        name: name.into(),
        enabled: true,
        account: None,
        filter: Condition::all(vec![Condition::subject(word)]),
        actions: vec![RuleAction::MarkRead],
        stop: false,
        sent: false,
    }
}

/// Two rules on the server (one MailCraft can say, one it can't), and Outlook's own copy of them.
fn on_server() -> ServerRules {
    let mine = ServerRule {
        id: "R1".into(),
        name: "News".into(),
        priority: 1,
        enabled: true,
        rule: Some(rule("News", "news")),
        raw: "<a/>".into(),
        ..Default::default()
    };
    let forward =
        ServerRule { id: "R2".into(), name: "Forward".into(), priority: 2, enabled: true, rule: None, raw: "<b/>".into(), ..Default::default() };
    ServerRules { outlook_list: true, rules: vec![mine, forward], ..Default::default() }
}

fn ops(s: &mut Session) -> (Vec<ServerRuleOp>, bool) {
    match s.take_jobs().as_slice() {
        [Job::SetServerRules { ops, drop_outlook_list, .. }] => (ops.clone(), *drop_outlook_list),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_rules_on_the_server_are_asked_for_shown_and_changed() {
    let (mut s, id) = exchange("server-rules");
    assert_eq!(s.server_rule_accounts(), std::slice::from_ref(&id));
    s.run("rules.server", &json!({"account": id})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::GetServerRules { .. }]));
    assert_eq!(*s.server_rules(&id), ServerRulesState::Loading);
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(on_server()), error: None });
    let ServerRulesState::Loaded { rules, error: None } = s.server_rules(&id).clone() else { panic!("{:?}", s.server_rules(&id)) };
    assert_eq!(rules.rules[0].rule.as_ref().and_then(|r| r.account.clone()), Some(id.clone()), "a server rule is its account's alone");

    // Beside Outlook's own copy: not changed unless it goes.
    let e = s.run("rules.serverSwitch", &json!({"account": id, "id": "R2", "on": false})).unwrap_err();
    assert!(e.to_string().contains("Outlook"), "{e}");
    assert!(s.take_jobs().is_empty());
    s.run("rules.serverSwitch", &json!({"account": id, "id": "R2", "on": false, "dropOutlookList": true})).unwrap();
    let (ops1, dropped) = ops(&mut s);
    assert!(dropped);
    assert!(matches!(&ops1[..], [ServerRuleOp::Set { was, now }] if was.id == "R2" && !now.enabled && now.raw == "<b/>"));
    assert_eq!(*s.server_rules(&id), ServerRulesState::Loading);

    // Read again, the copy gone: a new rule goes last; one moved up changes places.
    let mut rules = on_server();
    rules.outlook_list = false;
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(rules), error: None });
    s.run("rules.serverSave", &json!({"account": id, "rule": rule("Bills", "bill")})).unwrap();
    let (made, _) = ops(&mut s);
    assert!(
        matches!(&made[..], [ServerRuleOp::Create { now }] if now.priority == 3 && now.name == "Bills" && now.enabled && now.rule.as_ref().is_some_and(|r| r.name == "Bills"))
    );
    // Turned off, the rule itself says so too.
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(ServerRules { outlook_list: false, ..on_server() }), error: None });
    s.run("rules.serverSwitch", &json!({"account": id, "id": "R1", "on": false})).unwrap();
    let (off, _) = ops(&mut s);
    assert!(matches!(&off[..], [ServerRuleOp::Set { now, .. }] if !now.enabled && now.rule.as_ref().is_some_and(|r| !r.enabled && r.name == "News")));
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(ServerRules { outlook_list: false, ..on_server() }), error: None });
    s.run("rules.serverMove", &json!({"account": id, "id": "R2", "up": true})).unwrap();
    let (moved, _) = ops(&mut s);
    let places: Vec<(String, u32)> = moved
        .iter()
        .filter_map(|o| match o {
            ServerRuleOp::Set { now, .. } => Some((now.id.clone(), now.priority)),
            _ => None,
        })
        .collect();
    assert_eq!(places, [("R2".to_string(), 1), ("R1".to_string(), 2)]);

    // A rule made elsewhere is turned on or off, moved or deleted here, not changed.
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(ServerRules { outlook_list: false, ..on_server() }), error: None });
    assert!(s.run("rules.serverSave", &json!({"account": id, "id": "R2", "rule": rule("Forward", "x")})).is_err());
    let renamed = Rule { enabled: false, ..rule("Letters", "newsletter") };
    s.run("rules.serverSave", &json!({"account": id, "id": "R1", "rule": renamed})).unwrap();
    let (changed, _) = ops(&mut s);
    assert!(matches!(&changed[..], [ServerRuleOp::Set { now, .. }] if now.name == "Letters" && !now.enabled));
    assert!(
        matches!(&changed[..], [ServerRuleOp::Set { now, .. }] if now.rule.as_ref().is_some_and(|r| r.filter == Condition::all(vec![Condition::subject("newsletter")])))
    );

    // A change that failed: the rules as the server has them, with why.
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(on_server()), error: Some("changed elsewhere".into()) });
    assert!(matches!(s.server_rules(&id), ServerRulesState::Loaded { error: Some(_), .. }));
    // An account with no rules on its server.
    s.apply(Event::ServerRules { account: id.clone(), rules: None, error: Some("offline".into()) });
    assert_eq!(*s.server_rules(&id), ServerRulesState::Failed("offline".into()));
    // An account on no mail server at all (the sample, kept here): none.
    let mut s2 = Session::open(Some(temp("server-rules-local")), mailcraft_model::dates::Clock::new(NOW, 0));
    let local = s2.run("account.add", &json!({"email": "a@b.example", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    assert!(s2.run("rules.server", &json!({"account": local})).is_err(), "no server to keep them");
}

/// Issue #243: an IMAP account's rules on its server (Sieve): asked for as Exchange's are, a new
/// one sent with the categories' keywords; an account whose server keeps none (no ManageSieve)
/// isn't offered any, nor one that isn't on an IMAP server.
#[test]
fn an_imap_servers_rules_are_offered_unless_it_keeps_none() {
    let mut s = Session::open(Some(temp("sieve-rules")), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let pop = s.run("account.add", &json!({"email": "kim@studio.example", "password": "pw", "pop": true})).unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    assert_eq!(s.server_rule_accounts(), std::slice::from_ref(&id), "not a POP account");
    assert!(s.run("rules.server", &json!({"account": pop})).is_err());
    s.run("rules.server", &json!({"account": id})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::GetServerRules { .. }]));
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(ServerRules::default()), error: None });
    let r = Rule { actions: vec![RuleAction::Categorize("Work".into())], ..rule("Shop", "order") };
    s.save_server_rule(&id, None, r, None, false).unwrap();
    match s.take_jobs().as_slice() {
        [Job::SetServerRules { ops, keywords, .. }] => {
            assert!(matches!(ops.as_slice(), [ServerRuleOp::Create { .. }]));
            assert!(keywords.iter().any(|(n, k)| n == "Work" && k == "$label2"), "{keywords:?}");
        }
        other => panic!("{other:?}"),
    }
    // Issue #243: the answer read back without asking again (an agent's way to it); and another
    // program's filters running instead of MailCraft's, which run again when asked, with no
    // change to the rules.
    let not_running =
        ServerRules { rules: vec![on_server().rules.remove(0)], not_running: true, other_script: Some("sogo".into()), ..Default::default() };
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(not_running), error: None });
    let read = s.run("rules.server", &json!({"account": id, "refresh": false})).unwrap();
    assert_eq!((read["rules"]["notRunning"].as_bool(), read["rules"]["otherScript"].as_str()), (Some(true), Some("sogo")), "{read}");
    assert!(s.take_jobs().is_empty(), "the server isn't asked");
    s.run("rules.serverResume", &json!({"account": id})).unwrap();
    assert!(matches!(ops(&mut s), (o, false) if o.is_empty()));
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(ServerRules::default()), error: None });
    assert!(s.run("rules.serverResume", &json!({"account": id})).is_err(), "running already");
    // A server without ManageSieve: nothing to show for it.
    s.apply(Event::ServerRules { account: id.clone(), rules: None, error: Some(mailcraft_model::organize::NO_SERVER_RULES.into()) });
    assert_eq!(*s.server_rules(&id), ServerRulesState::NotOffered);
    assert!(s.server_rule_accounts().is_empty());
}

/// A rule on the server that forwards and has an exception (gap 26).
fn forwarding() -> ServerRule {
    ServerRule {
        id: "R3".into(),
        name: "To my phone".into(),
        priority: 3,
        enabled: true,
        rule: Some(Rule { actions: Vec::new(), ..rule("To my phone", "urgent") }),
        raw: "<c/>".into(),
        extras: ServerExtras {
            except: vec![Condition::subject("lunch")],
            forward_to: vec!["me@phone.example".into()],
            kept: vec![KEPT_REPLY.into()],
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Gap 26: a Microsoft 365 account's rules are on its server too. A rule's exceptions and
/// forwards go to the server as the Rules dialog says them, left out as the rule has them; what
/// MailCraft doesn't show stays the server's whatever the params say; a new rule may only send
/// mail on; an IMAP server's rules have none of it.
#[test]
fn exceptions_and_forwards_go_to_the_server_as_said() {
    let mut s = Session::open(Some(temp("server-rules-graph")), mailcraft_model::dates::Clock::new(NOW, 0));
    s.oauth_available = vec!["microsoft".into()];
    let id = s.run("account.add", &json!({"email": "zoe@contoso.example", "graph": true})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    assert_eq!(s.server_rule_accounts(), std::slice::from_ref(&id));
    s.run("rules.server", &json!({"account": id})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::GetServerRules { .. }]));
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(ServerRules { rules: vec![forwarding()], ..Default::default() }), error: None });

    // Its word changed, nothing said of what's beside: that stays as it is.
    s.run("rules.serverSave", &json!({"account": id, "id": "R3", "rule": rule("To my phone", "now")})).unwrap();
    let (set, _) = ops(&mut s);
    assert!(matches!(&set[..], [ServerRuleOp::Set { was, now }] if now.extras == was.extras), "{set:?}");
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(ServerRules { rules: vec![forwarding()], ..Default::default() }), error: None });

    // An exception added and the forward changed: so; what isn't shown stays the server's.
    let extras = json!({"except": [{"if": "subject", "value": "lunch"}, {"if": "from", "value": "news"}], "forwardTo": ["me@tablet.example"], "kept": [], "keptConditions": true});
    s.run("rules.serverSave", &json!({"account": id, "id": "R3", "rule": rule("To my phone", "urgent"), "extras": extras})).unwrap();
    let (set, _) = ops(&mut s);
    let [ServerRuleOp::Set { now, .. }] = &set[..] else { panic!("{set:?}") };
    assert_eq!(now.extras.forward_to, ["me@tablet.example"]);
    assert_eq!(now.extras.except.len(), 2);
    assert_eq!(
        (now.extras.kept.as_slice(), now.extras.kept_conditions),
        ([KEPT_REPLY.to_string()].as_slice(), false),
        "the server's, not the params'"
    );
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(ServerRules::default()), error: None });

    // A new rule that only forwards.
    let new = Rule { actions: Vec::new(), ..rule("Copy", "invoice") };
    s.run("rules.serverSave", &json!({"account": id, "rule": new, "extras": {"forwardTo": ["books@accountant.example"]}})).unwrap();
    assert!(matches!(&ops(&mut s).0[..], [ServerRuleOp::Create { now }] if now.extras.forward_to == ["books@accountant.example"]));
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(ServerRules::default()), error: None });
    assert!(s.run("rules.serverSave", &json!({"account": id, "rule": new})).is_err(), "nothing done");
    let many: Vec<String> = (0..=mailcraft_model::organize::FORWARD_MAX).map(|i| format!("p{i}@x.example")).collect();
    assert!(s.run("rules.serverSave", &json!({"account": id, "rule": new, "extras": {"forwardTo": many}})).is_err(), "too many");

    // An IMAP server's rules (Sieve) neither except nor send mail on.
    let imap = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    s.apply(Event::ServerRules { account: imap.clone(), rules: Some(ServerRules::default()), error: None });
    let e =
        s.run("rules.serverSave", &json!({"account": imap, "rule": rule("Shop", "order"), "extras": {"forwardTo": ["a@x.example"]}})).unwrap_err();
    assert!(e.to_string().contains("Exchange"), "{e}");
}

/// Gap 26: an agent never makes a rule on the server send mail on to an address it didn't:
/// keeping or dropping a forward it may ask for, adding one it may not.
#[test]
fn an_agent_never_adds_a_forward() {
    let (mut s, id) = exchange("server-rules-agents");
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(ServerRules { rules: vec![forwarding()], ..Default::default() }), error: None });
    let save = |extras: serde_json::Value| json!({"account": id, "id": "R3", "rule": rule("To my phone", "urgent"), "extras": extras});
    let renamed = json!({"account": id, "id": "R3", "rule": rule("Renamed", "urgent")});
    assert!(s.agent_may_run("rules.serverSave", &renamed).is_ok(), "as the rule has them");
    assert!(
        s.agent_may_run("rules.serverSave", &save(json!({"except": [{"if": "subject", "value": "lunch"}], "forwardTo": ["ME@phone.example"]})))
            .is_ok(),
        "the same address"
    );
    assert!(s.agent_may_run("rules.serverSave", &save(json!({}))).is_ok(), "dropped");
    let refused = s.agent_may_run("rules.serverSave", &save(json!({"redirectTo": ["someone@elsewhere.example"]}))).unwrap_err();
    assert_eq!(refused, crate::FORWARD_PERSON_ONLY);
    let new = json!({"account": id, "rule": rule("New", "y"), "extras": {"forwardTo": ["me@phone.example"]}});
    assert!(s.agent_may_run("rules.serverSave", &new).is_err(), "a new rule's forward is added");
    let unread = json!({"account": id, "id": "R9", "rule": rule("x", "y"), "extras": {"forwardTo": ["me@phone.example"]}});
    assert!(s.agent_may_run("rules.serverSave", &unread).is_err(), "a rule not read here");
    assert!(s.agent_may_run("rules.serverSave", &save(json!({"forwardTo": 7}))).is_err(), "unreadable");
}

/// Gap 26: nor does an agent make a rule that sends mail on send more of it: turn it on (saved
/// or switched), or change its conditions or exceptions. A rule that sends nothing on it may
/// change, and one that does it may turn off or rename.
#[test]
fn an_agent_never_makes_a_forwarding_rule_send_more() {
    let (mut s, id) = exchange("server-rules-agents-more");
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    let off = ServerRule { enabled: false, rule: forwarding().rule.map(|r| Rule { enabled: false, ..r }), ..forwarding() };
    let plain = ServerRule { id: "R4".into(), enabled: false, rule: Some(Rule { enabled: false, ..rule("Plain", "report") }), ..Default::default() };
    let rules = ServerRules { rules: vec![off, plain], ..Default::default() };
    s.apply(Event::ServerRules { account: id.clone(), rules: Some(rules), error: None });
    let save = |r: Rule| json!({"account": id, "id": "R3", "rule": r});
    let refused = s.agent_may_run("rules.serverSave", &save(rule("To my phone", "urgent"))).unwrap_err();
    assert_eq!(refused, crate::FORWARD_PERSON_ONLY, "turned on");
    let switch = |r: &str, on: bool| json!({"account": id, "id": r, "on": on});
    assert!(s.agent_may_run("rules.serverSwitch", &switch("R3", true)).is_err(), "switched on");
    assert!(s.agent_may_run("rules.serverSwitch", &switch("R3", false)).is_ok());
    assert!(s.agent_may_run("rules.serverSwitch", &switch("R4", true)).is_ok(), "it sends nothing on");
    let off = |r: Rule| Rule { enabled: false, ..r };
    assert!(s.agent_may_run("rules.serverSave", &save(off(rule("Renamed", "urgent")))).is_ok(), "renamed");
    assert!(s.agent_may_run("rules.serverSave", &save(off(rule("To my phone", "")))).is_err(), "its condition widened");
    let fewer = json!({"account": id, "id": "R3", "rule": off(rule("To my phone", "urgent")), "extras": {"forwardTo": ["me@phone.example"]}});
    assert!(s.agent_may_run("rules.serverSave", &fewer).is_err(), "its exception dropped");
    let plain = json!({"account": id, "id": "R4", "rule": rule("Plain", "anything")});
    assert!(s.agent_may_run("rules.serverSave", &plain).is_ok(), "a rule that sends nothing on");
}
