//! Always allow's rules and verdict, without a session.

use std::collections::BTreeSet;

use super::*;

fn set(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

fn rule(action: Allowable, accounts: &[&str], source: AllowSource) -> AllowRule {
    AllowRule { action, accounts: set(accounts), source, since: 1 }
}

fn morning() -> AllowSource {
    AllowSource::Automation { name: "Morning sort".into() }
}

/// A change every check lets through, for `actions` in `accounts` from `source`.
fn asked<'a>(actions: &'a [Allowable], accounts: &'a BTreeSet<String>, source: &'a AllowSource) -> Asked<'a> {
    Asked {
        paused: false,
        started_by_mail: false,
        actions,
        accounts,
        sources: std::slice::from_ref(source),
        plugin_permits: true,
        model_reads: true,
        run: RunSoFar::default(),
        messages: 1,
    }
}

#[test]
fn a_rule_covers_its_action_source_and_accounts_alone() {
    let rules = vec![rule(Allowable::MoveMessages, &["work", "home"], AllowSource::Chats), rule(Allowable::Flag, &["work"], morning())];
    let chats = AllowSource::Chats;
    assert_eq!(covering(&rules, &Allowable::MoveMessages, &set(&["work"]), &chats), Some(0));
    assert_eq!(covering(&rules, &Allowable::MoveMessages, &set(&["work", "home"]), &chats), Some(0), "both accounts in it");
    assert_eq!(covering(&rules, &Allowable::MoveMessages, &set(&["work", "club"]), &chats), None, "one account outside it");
    assert_eq!(covering(&rules, &Allowable::MoveMessages, &set(&["work"]), &morning()), None, "another source");
    assert_eq!(covering(&rules, &Allowable::Flag, &set(&["work"]), &chats), None, "the automation's rule isn't the chats'");
    assert_eq!(covering(&rules, &Allowable::Flag, &set(&["work"]), &morning()), Some(1));
    let renamed = AllowSource::Automation { name: "Morning Sort".into() };
    assert_eq!(covering(&rules, &Allowable::Flag, &set(&["work"]), &renamed), None, "an automation's name matched exactly");
    assert_eq!(covering(&rules, &Allowable::MarkRead, &set(&["work"]), &chats), None, "another action");
    assert_eq!(covering(&rules, &Allowable::MoveMessages, &BTreeSet::new(), &chats), None, "a change naming no account");
}

#[test]
fn a_command_rule_covers_that_command_alone() {
    let id = |s: &str| Allowable::Command { id: s.into() };
    let rules = vec![rule(id("mail.flag"), &["work"], AllowSource::Chats)];
    assert_eq!(covering(&rules, &id("mail.flag"), &set(&["work"]), &AllowSource::Chats), Some(0));
    assert_eq!(covering(&rules, &id("mail.delete"), &set(&["work"]), &AllowSource::Chats), None);
    // A damaged settings file's empty id covers nothing, even matched by one as empty.
    let empty = vec![rule(id(""), &["work"], AllowSource::Chats)];
    assert_eq!(covering(&empty, &id(""), &set(&["work"]), &AllowSource::Chats), None);
}

#[test]
fn rules_past_the_most_are_not_read() {
    let mut rules: Vec<AllowRule> = (0..RULES_MOST).map(|i| rule(Allowable::MoveMessages, &[&format!("a{i}")], AllowSource::Chats)).collect();
    rules.push(rule(Allowable::Flag, &["work"], AllowSource::Chats));
    assert_eq!(covering(&rules, &Allowable::Flag, &set(&["work"]), &AllowSource::Chats), None);
    assert_eq!(covering(&rules, &Allowable::MoveMessages, &set(&["a99"]), &AllowSource::Chats), Some(99));
}

#[test]
fn the_verdict_checks_in_its_fixed_order() {
    let rules = vec![rule(Allowable::MoveMessages, &["work"], AllowSource::Chats)];
    let (actions, accounts, chats) = ([Allowable::MoveMessages], set(&["work"]), AllowSource::Chats);
    let ok = asked(&actions, &accounts, &chats);
    assert_eq!(verdict(&rules, &ok), Verdict::Run { rules: vec![0] });

    // Each check alone, then with every later one failing too: the earliest one says why.
    let everything_wrong = Asked {
        paused: true,
        started_by_mail: true,
        actions: &[],
        plugin_permits: false,
        model_reads: false,
        run: RunSoFar { changes: AUTO_CHANGES_MOST, messages: 0 },
        ..ok
    };
    assert_eq!(verdict(&rules, &everything_wrong), Verdict::Ask(Why::Paused));
    let by_mail = Asked { paused: false, ..everything_wrong };
    assert_eq!(verdict(&rules, &by_mail), Verdict::Ask(Why::StartedByMail));
    let not_reversible = Asked { started_by_mail: false, ..by_mail };
    assert_eq!(verdict(&rules, &not_reversible), Verdict::Ask(Why::NotReversible));
    let plugin = Asked { actions: &actions, ..not_reversible };
    assert_eq!(verdict(&rules, &plugin), Verdict::Ask(Why::PluginRefuses));
    let outside = Asked { plugin_permits: true, ..plugin };
    assert_eq!(verdict(&rules, &outside), Verdict::Ask(Why::AccountOutside));
    let capped = Asked { model_reads: true, ..outside };
    assert_eq!(verdict(&rules, &capped), Verdict::Ask(Why::OverRunCap));
    let no_rule = Asked { run: RunSoFar::default(), ..capped };
    assert_eq!(verdict(&[], &no_rule), Verdict::Ask(Why::NoRule));
    assert_eq!(verdict(&rules, &no_rule), Verdict::Run { rules: vec![0] });

    // Each alone.
    assert_eq!(verdict(&rules, &Asked { paused: true, ..ok }), Verdict::Ask(Why::Paused));
    assert_eq!(verdict(&rules, &Asked { started_by_mail: true, ..ok }), Verdict::Ask(Why::StartedByMail));
    assert_eq!(verdict(&rules, &Asked { actions: &[], ..ok }), Verdict::Ask(Why::NotReversible));
    assert_eq!(verdict(&rules, &Asked { plugin_permits: false, ..ok }), Verdict::Ask(Why::PluginRefuses));
    assert_eq!(verdict(&rules, &Asked { model_reads: false, ..ok }), Verdict::Ask(Why::AccountOutside));
}

#[test]
fn a_mail_started_run_is_asked_even_with_a_rule_for_it() {
    let rules = vec![rule(Allowable::MoveMessages, &["work"], morning())];
    let (actions, accounts, source) = ([Allowable::MoveMessages], set(&["work"]), morning());
    let a = Asked { started_by_mail: true, ..asked(&actions, &accounts, &source) };
    assert_eq!(verdict(&rules, &a), Verdict::Ask(Why::StartedByMail));
}

#[test]
fn the_run_caps_count_changes_and_messages() {
    let rules = vec![rule(Allowable::MoveMessages, &["work"], AllowSource::Chats)];
    let (actions, accounts, chats) = ([Allowable::MoveMessages], set(&["work"]), AllowSource::Chats);
    let ok = asked(&actions, &accounts, &chats);
    let last = Asked { run: RunSoFar { changes: AUTO_CHANGES_MOST - 1, messages: 0 }, ..ok };
    assert_eq!(verdict(&rules, &last), Verdict::Run { rules: vec![0] }, "the 30th change is made");
    let past = Asked { run: RunSoFar { changes: AUTO_CHANGES_MOST, messages: 0 }, ..ok };
    assert_eq!(verdict(&rules, &past), Verdict::Ask(Why::OverRunCap), "the 31st is asked");
    let fills = Asked { run: RunSoFar { changes: 1, messages: AUTO_MESSAGES_MOST - 10 }, messages: 10, ..ok };
    assert_eq!(verdict(&rules, &fills), Verdict::Run { rules: vec![0] }, "up to 500 messages");
    let over = Asked { messages: 11, ..fills };
    assert_eq!(verdict(&rules, &over), Verdict::Ask(Why::OverRunCap));
    // Counts that would overflow are past the cap, never wrapped round to within it.
    let huge = Asked { run: RunSoFar { changes: usize::MAX, messages: usize::MAX }, messages: usize::MAX, ..ok };
    assert_eq!(verdict(&rules, &huge), Verdict::Ask(Why::OverRunCap));
}

#[test]
fn a_change_of_two_actions_needs_a_rule_for_each() {
    let (accounts, chats) = (set(&["work"]), AllowSource::Chats);
    let both = [Allowable::MarkRead, Allowable::Flag];
    let read_only = vec![rule(Allowable::MarkRead, &["work"], AllowSource::Chats)];
    assert_eq!(verdict(&read_only, &asked(&both, &accounts, &chats)), Verdict::Ask(Why::NoRule));
    let rules = vec![rule(Allowable::Flag, &["work"], AllowSource::Chats), rule(Allowable::MarkRead, &["work"], AllowSource::Chats)];
    assert_eq!(verdict(&rules, &asked(&both, &accounts, &chats)), Verdict::Run { rules: vec![1, 0] });
}

#[test]
fn allowing_adds_to_the_rule_for_that_change_and_place() {
    let chats = AllowSource::Chats;
    let one = with_allowed(&[], &Allowable::MoveMessages, &set(&["work"]), &chats, 10).unwrap();
    assert_eq!(one, vec![AllowRule { action: Allowable::MoveMessages, accounts: set(&["work"]), source: chats.clone(), since: 10 }]);
    let two = with_allowed(&one, &Allowable::MoveMessages, &set(&["home"]), &chats, 20).unwrap();
    assert_eq!(two.len(), 1, "joined to the rule there is");
    assert_eq!(two[0].accounts, set(&["home", "work"]));
    assert_eq!(two[0].since, 10, "made when it was first made");
    let three = with_allowed(&two, &Allowable::MoveMessages, &set(&["work"]), &morning(), 30).unwrap();
    assert_eq!(three.len(), 2, "another place is another rule");
    assert_eq!(one.len(), 1, "what was given is left as it was");
}

#[test]
fn allowing_refuses_what_makes_no_rule() {
    let chats = AllowSource::Chats;
    assert_eq!(with_allowed(&[], &Allowable::Flag, &BTreeSet::new(), &chats, 0).unwrap_err(), "choose at least one account");
    let bad = "that isn't a change, account or automation a rule can name";
    assert_eq!(with_allowed(&[], &Allowable::Flag, &set(&["work\n"]), &chats, 0).unwrap_err(), bad);
    assert_eq!(with_allowed(&[], &Allowable::Command { id: " ".into() }, &set(&["work"]), &chats, 0).unwrap_err(), bad);
    let long = AllowSource::Automation { name: "x".repeat(NAME_MOST + 1) };
    assert_eq!(with_allowed(&[], &Allowable::Flag, &set(&["work"]), &long, 0).unwrap_err(), bad);
    let full: Vec<AllowRule> = (0..RULES_MOST).map(|i| rule(Allowable::MoveMessages, &[&format!("a{i}")], morning())).collect();
    let refused = with_allowed(&full, &Allowable::Flag, &set(&["work"]), &chats, 0).unwrap_err();
    assert_eq!(refused, "at most 100 Always allow rules are kept: forget one first");
    // Joining one there is takes no more room.
    assert!(with_allowed(&full, &Allowable::MoveMessages, &set(&["a1", "work"]), &morning(), 0).is_ok());
}

#[test]
fn forgetting_takes_accounts_away_and_drops_an_empty_rule() {
    let rules = vec![rule(Allowable::MoveMessages, &["work", "home"], AllowSource::Chats), rule(Allowable::Flag, &["work"], AllowSource::Chats)];
    let less = without_allowed(&rules, &Allowable::MoveMessages, &set(&["home"]), &AllowSource::Chats);
    assert_eq!(less[0].accounts, set(&["work"]));
    let gone = without_allowed(&less, &Allowable::MoveMessages, &set(&["work"]), &AllowSource::Chats);
    assert_eq!(gone, vec![rule(Allowable::Flag, &["work"], AllowSource::Chats)]);
    let other_place = without_allowed(&rules, &Allowable::Flag, &set(&["work"]), &morning());
    assert_eq!(other_place, rules, "the chats' rule stays when an automation's is forgotten");
}

#[test]
fn a_removed_account_leaves_every_rule() {
    let rules = vec![rule(Allowable::MoveMessages, &["work", "home"], AllowSource::Chats), rule(Allowable::Flag, &["work"], morning())];
    let left = without_account(&rules, "work");
    assert_eq!(left, vec![rule(Allowable::MoveMessages, &["home"], AllowSource::Chats)]);
    assert_eq!(without_account(&rules, "club"), rules);
}

#[test]
fn an_automation_renamed_keeps_its_rules_and_deleted_loses_them() {
    let rules = vec![
        rule(Allowable::MoveMessages, &["work"], morning()),
        rule(Allowable::Flag, &["work"], AllowSource::Chats),
        rule(Allowable::MoveMessages, &["home"], AllowSource::Automation { name: "Evening".into() }),
    ];
    let renamed = with_automation_renamed(&rules, "Morning sort", "Evening");
    let evening = AllowSource::Automation { name: "Evening".into() };
    assert_eq!(
        renamed,
        vec![rule(Allowable::MoveMessages, &["home", "work"], evening.clone()), rule(Allowable::Flag, &["work"], AllowSource::Chats)]
    );
    assert_eq!(without_automation(&rules, "Morning sort"), rules[1..].to_vec());
    assert_eq!(without_automation(&rules, "Elsewhere"), rules);
}

#[test]
fn rules_are_kept_as_json_and_read_back() {
    let rules =
        vec![rule(Allowable::MoveMessages, &["work"], AllowSource::Chats), rule(Allowable::Command { id: "mail.flag".into() }, &["home"], morning())];
    let v = serde_json::to_value(&rules).unwrap();
    assert_eq!(
        v[1],
        serde_json::json!({"action": {"kind": "command", "id": "mail.flag"}, "accounts": ["home"], "source": {"kind": "automation", "name": "Morning sort"}, "since": 1})
    );
    assert_eq!(v[0]["action"], serde_json::json!({"kind": "moveMessages"}));
    let back: Vec<AllowRule> = serde_json::from_value(v).unwrap();
    assert_eq!(back, rules);
    assert!(serde_json::from_value::<Allowable>(serde_json::json!({"kind": "deleteForGood"})).is_err(), "no such change");
}

#[test]
fn a_rule_this_version_cannot_read_is_left_out_alone() {
    #[derive(serde::Deserialize)]
    struct Kept {
        #[serde(default, deserialize_with = "rules_read")]
        always: Vec<AllowRule>,
    }
    let v = serde_json::json!({"always": [
        {"action": {"kind": "sendReplies"}, "accounts": ["work"], "source": {"kind": "chats"}, "since": 1},
        {"action": {"kind": "flag"}, "accounts": ["work"], "source": {"kind": "chats"}, "since": 1},
        "junk",
    ]});
    let kept: Kept = serde_json::from_value(v).unwrap();
    assert_eq!(kept.always, vec![rule(Allowable::Flag, &["work"], AllowSource::Chats)]);
    let null: Kept = serde_json::from_value(serde_json::json!({"always": null})).unwrap();
    assert!(null.always.is_empty());
    let many: Vec<serde_json::Value> =
        (0..RULES_MOST + 5).map(|_| serde_json::to_value(rule(Allowable::Flag, &["w"], AllowSource::Chats)).unwrap()).collect();
    let capped: Kept = serde_json::from_value(serde_json::json!({ "always": many })).unwrap();
    assert_eq!(capped.always.len(), RULES_MOST);
    let not_a_list: Kept = serde_json::from_value(serde_json::json!({"always": 3})).unwrap();
    assert!(not_a_list.always.is_empty(), "the other settings are still read");
}

#[test]
fn what_is_said() {
    let r = rule(Allowable::MoveMessages, &["home", "work"], morning());
    assert_eq!(r.label(|a| format!("{a}@studio.example")), "Moving messages in home@studio.example, work@studio.example, in automation Morning sort");
    assert_eq!(rule(Allowable::Draft, &["work"], AllowSource::Chats).label(str::to_string), "Saving drafts in work, in chats");
    let labels: Vec<String> = Allowable::LISTED.iter().map(Allowable::label).collect();
    assert_eq!(labels.len(), 9);
    for l in &labels {
        let first = l.chars().next().unwrap();
        assert!(first.is_uppercase() && !l[1..].chars().any(char::is_uppercase), "sentence case: {l}");
    }
    let whys = [Why::Paused, Why::StartedByMail, Why::NotReversible, Why::NoRule, Why::OverRunCap, Why::AccountOutside, Why::PluginRefuses];
    let said: BTreeSet<&str> = whys.iter().map(|w| w.said()).collect();
    assert_eq!(said.len(), whys.len(), "each reason is said its own way");
    assert!(Why::OverRunCap.said().contains(&AUTO_CHANGES_MOST.to_string()) && Why::OverRunCap.said().contains(&AUTO_MESSAGES_MOST.to_string()));
    for s in said {
        assert!(s.ends_with('.') && s.chars().next().unwrap().is_uppercase(), "{s}");
    }
    assert!(ALWAYS_ASKED.contains("Sending") && ALWAYS_ASKED.contains("deleting") && ALWAYS_ASKED.contains("arriving mail"));
    // Moving into Junk Email is no delete, but stays asked all the same (owner's decision).
    assert!(ALWAYS_ASKED.contains("moving to Junk Email"), "{ALWAYS_ASKED}");
}

mod applying;
mod chats;
mod mail_started;
mod reversible;
mod review;
mod run_command;
