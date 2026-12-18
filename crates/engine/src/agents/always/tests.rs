//! Always allow for outside agents, on the sample mailbox: what a rule may cover, and the guard
//! that nothing else ever is.

use serde_json::{Value, json};

use super::*;
use crate::allowing::reach::{ALWAYS_ASKED, ASKED_PREFIXES, PERSON_PREFIXES};
use crate::allowing::{AUTO_CHANGES_MOST, AUTO_MESSAGES_MOST};
use crate::tests::sample_session;

fn first_key(s: &Session) -> String {
    s.list.first().map(|m| m.key.to_id()).unwrap()
}

fn allow(s: &mut Session, action: Value) {
    s.run("assistant.allow", &json!({"action": action, "accounts": ["sample"], "source": {"kind": "outsideAgents"}})).unwrap();
}

#[test]
fn the_changes_a_rule_may_name_and_the_accounts_they_touch() {
    let s = sample_session("outside-mapped");
    let key = first_key(&s);
    let keys = json!([key]);
    let one = |actions: Vec<Allowable>, messages| Ok(OutsideChange { actions, accounts: BTreeSet::from(["sample".to_string()]), messages });
    assert_eq!(s.outside_change("mail.flag", &json!({"keys": keys})), one(vec![Allowable::Flag], 1));
    assert_eq!(s.outside_change("mail.flag", &json!({"keys": keys, "due": "today"})), one(vec![Allowable::FollowUp], 1));
    assert_eq!(s.outside_change("mail.markUnread", &json!({"keys": keys})), one(vec![Allowable::MarkRead], 1));
    assert_eq!(s.outside_change("mail.categorize", &json!({"keys": keys, "category": "Red"})), one(vec![Allowable::Categorize], 1));
    assert_eq!(s.outside_change("mail.move", &json!({"keys": keys, "folder": "Archive"})), one(vec![Allowable::MoveMessages], 1));
    assert_eq!(s.outside_change("task.create", &json!({"title": "Call", "account": "sample"})), one(vec![Allowable::AddTask], 0));
    assert_eq!(
        s.outside_change("mail.markAllRead", &json!({"account": "sample", "folder": "INBOX"})).map(|c| c.actions),
        Ok(vec![Allowable::Command { id: "mail.markAllRead".into() }])
    );
    // What it acts on must be named: never the window's selection, nor a task's default account.
    for (command, params) in [
        ("mail.flag", json!({})),
        ("mail.move", json!({"folder": "Archive"})),
        ("task.create", json!({"title": "Call"})),
        ("mail.markAllRead", json!({})),
        ("compose.saveDraft", json!({})),
    ] {
        assert_eq!(s.outside_change(command, &params), Err(Why::NotReversible), "{command} {params}");
    }
}

#[test]
fn a_move_into_the_bins_or_another_account_is_never_covered() {
    let s = sample_session("outside-move");
    let keys = json!([first_key(&s)]);
    for folder in ["Trash", "Junk", "role:trash", "role:junk", "role:nonsense"] {
        assert_eq!(s.outside_change("mail.move", &json!({"keys": keys, "folder": folder})), Err(Why::NotReversible), "{folder}");
    }
    assert_eq!(s.outside_change("mail.move", &json!({"keys": keys, "folder": "Archive", "account": "other"})), Err(Why::NotReversible));
    assert!(s.outside_change("mail.move", &json!({"keys": keys, "folder": "role:archive"})).is_ok());
}

#[test]
fn a_rule_for_outside_agents_covers_them_alone_and_within_its_bounds() {
    let mut s = sample_session("outside-verdict");
    let flag = json!({"keys": [first_key(&s)]});
    assert_eq!(s.outside_verdict("mail.flag", &flag, false, RunSoFar::default()), Verdict::Ask(Why::NoRule));
    // A rule for chats isn't one for outside agents.
    s.run("assistant.allow", &json!({"action": "flag", "accounts": ["sample"]})).unwrap();
    assert_eq!(s.outside_verdict("mail.flag", &flag, false, RunSoFar::default()), Verdict::Ask(Why::NoRule));
    allow(&mut s, json!("flag"));
    assert!(matches!(s.outside_verdict("mail.flag", &flag, false, RunSoFar::default()), Verdict::Run { .. }));
    assert_eq!(s.outside_verdict("mail.markRead", &flag, false, RunSoFar::default()), Verdict::Ask(Why::NoRule), "another kind");
    // Woken by arriving mail: always asked.
    assert_eq!(s.outside_verdict("mail.flag", &flag, true, RunSoFar::default()), Verdict::Ask(Why::StartedByMail));
    // Past the hour's caps.
    let full = RunSoFar { changes: AUTO_CHANGES_MOST, messages: 0 };
    assert_eq!(s.outside_verdict("mail.flag", &flag, false, full), Verdict::Ask(Why::OverRunCap));
    let full = RunSoFar { changes: 0, messages: AUTO_MESSAGES_MOST };
    assert_eq!(s.outside_verdict("mail.flag", &flag, false, full), Verdict::Ask(Why::OverRunCap));
    // Paused.
    s.run("assistant.allowPause", &json!({"on": true})).unwrap();
    assert_eq!(s.outside_verdict("mail.flag", &flag, false, RunSoFar::default()), Verdict::Ask(Why::Paused));
    s.run("assistant.allowPause", &json!({"on": false})).unwrap();
    // An account kept from agents is never covered, nor offered.
    s.run("options.agentsAccount", &json!({"account": "sample", "on": false})).unwrap();
    assert_eq!(s.outside_verdict("mail.flag", &flag, false, RunSoFar::default()), Verdict::Ask(Why::AccountOutside));
    assert_eq!(s.outside_offer("mail.flag", &flag, false), None);
}

#[test]
fn the_offer_is_one_kind_in_the_accounts_touched() {
    let s = sample_session("outside-offer");
    let flag = json!({"keys": [first_key(&s)]});
    let offer = s.outside_offer("mail.flag", &flag, false).unwrap();
    assert_eq!((&offer.action, &offer.source), (&Allowable::Flag, &AllowSource::OutsideAgents));
    assert_eq!(offer.accounts, BTreeSet::from(["sample".to_string()]));
    assert_eq!(offer.source.label(), "for outside AI agents");
    assert_eq!(s.outside_offer("mail.flag", &flag, true), None, "woken by arriving mail");
    assert_eq!(s.outside_offer("mail.send", &json!({}), false), None);
    assert_eq!(s.outside_offer("view.mail", &json!({}), false), None);
}

/// Guard (design G, owner decision 16): no outside agents' rule ever covers a command that isn't
/// reversible: any send, delete, Junk Email, rule, setting, event or contact, nor one only the
/// person runs, whatever its params.
#[test]
fn nothing_but_a_reversible_change_is_ever_covered() {
    let mut s = sample_session("outside-guard");
    let key = first_key(&s);
    for action in Allowable::LISTED {
        allow(&mut s, serde_json::to_value(action).unwrap());
    }
    let mapped = [
        "mail.move",
        "mail.markRead",
        "mail.markUnread",
        "mail.toggleRead",
        "mail.flag",
        "mail.categorize",
        "compose.saveDraft",
        "task.create",
        "task.update",
    ];
    let params = [
        json!({}),
        json!({"keys": [key]}),
        json!({"keys": [key], "folder": "Archive", "category": "Red"}),
        json!({"account": "sample", "folder": "INBOX", "key": key, "keys": [key], "uid": "x", "subject": "s", "to": "a@studio.example"}),
    ];
    let registry = s.registry();
    for spec in registry.all() {
        for p in &params {
            let Ok(change) = s.outside_change(spec.id, p) else { continue };
            let id = spec.id;
            assert!(mapped.contains(&id) || coverable(spec), "{id} isn't reversible");
            assert!(!super::super::PERSON_ONLY.contains(&id), "{id}");
            assert!(!ALWAYS_ASKED.contains(&id), "{id}");
            assert!(!ASKED_PREFIXES.iter().chain(PERSON_PREFIXES.iter()).any(|x| id.starts_with(x)), "{id}");
            assert!(!id.contains("send") && !id.contains("Send") && !id.contains("delete") && !id.contains("junk"), "{id}");
            assert!(!change.actions.is_empty() && !change.accounts.is_empty(), "{id}");
        }
        // Woken by arriving mail, nothing is covered at all.
        assert!(matches!(s.outside_verdict(spec.id, &params[2], true, RunSoFar::default()), Verdict::Ask(_)), "{}", spec.id);
    }
}

#[test]
fn the_hours_tally_starts_again_each_hour() {
    let t = HourTally::default().with(1000, 3).with(1100, 2);
    assert_eq!(t.at(1200), RunSoFar { changes: 2, messages: 5 });
    assert_eq!(t.at(1000 + TALLY_SECONDS), RunSoFar::default(), "an hour on");
    assert_eq!(t.at(10), RunSoFar::default(), "the clock went back");
    assert_eq!(t.with(1000 + TALLY_SECONDS, 1).at(1000 + TALLY_SECONDS), RunSoFar { changes: 1, messages: 1 });
}
