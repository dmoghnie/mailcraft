//! Microsoft Graph's Inbox rules (gap 26): the input is a listing of `messageRules`, read as
//! MailCraft reads a Microsoft 365 mailbox's rules. Each rule, unchanged, is written as the
//! server gave it; written as it would be sent, it reads as the same rule again, its exceptions
//! and forwards too; with its first text changed, written over the rule as read, it reads as
//! changed, what MailCraft doesn't show of it kept.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_model::organize::{Condition, Rule, ServerExtras};
use mailcraft_net::exchange_rules::graph;

/// What a rule does, in an order of its own, and whether all its conditions must match.
fn doing(r: &Rule) -> (Vec<String>, bool, Vec<String>, bool) {
    let any = matches!(&r.filter, Condition::Any { of } if of.len() > 1);
    let mut c: Vec<String> = r.filter.tests().iter().map(|c| format!("{c:?}")).collect();
    let mut a: Vec<String> = r.actions.iter().map(|a| format!("{a:?}")).collect();
    c.sort();
    c.dedup();
    a.sort();
    a.dedup();
    (c, !any, a, r.stop)
}

/// Where a rule sends mail on, and its exceptions in an order of their own.
fn sent_on(x: &ServerExtras) -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>) {
    let mut except: Vec<String> = x.except.iter().map(|c| format!("{c:?}")).collect();
    except.sort();
    except.dedup();
    (except, x.forward_to.clone(), x.forward_attached_to.clone(), x.redirect_to.clone())
}

/// What a rule has that MailCraft doesn't show, in an order of its own.
fn kept(x: &ServerExtras) -> Vec<String> {
    let mut k = x.kept.clone();
    k.sort();
    k
}

/// A rule's sections (as written) read back as a rule of the server's.
fn read_one(written: &str) -> (Rule, ServerExtras) {
    let mut rule: serde_json::Value = serde_json::from_str(written).expect("written as JSON");
    rule["id"] = serde_json::json!("x");
    rule["isEnabled"] = serde_json::json!(true);
    let back = graph::read_rules_answer(&serde_json::json!({ "value": [rule] }).to_string()).expect("a rule written reads");
    let r = back.rules.into_iter().next().expect("one rule");
    (r.rule.expect("as MailCraft's own"), r.extras)
}

/// The first of a rule's tests that holds text, however its tests combine.
fn first_text(c: &mut Condition) -> Option<&mut Condition> {
    match c {
        Condition::All { of } | Condition::Any { of } => of.iter_mut().find_map(first_text),
        Condition::From { .. } | Condition::To { .. } | Condition::Subject { .. } | Condition::Preview { .. } => Some(c),
        _ => None,
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(json) = std::str::from_utf8(data) else { return };
    let Ok(rules) = graph::read_rules_answer(json) else { return };
    for r in &rules.rules {
        let Some(rule) = &r.rule else { continue };
        if let Ok(same) = graph::rule_written_over(r, rule, &r.extras) {
            let as_read: serde_json::Value = serde_json::from_str(&r.raw).expect("kept as JSON");
            let same: serde_json::Value = serde_json::from_str(&same).expect("written as JSON");
            assert_eq!(same, as_read, "unchanged, as it came");
        }
        if let Ok(written) = graph::rule_written(rule, &r.extras) {
            let (back, extras) = read_one(&written);
            assert_eq!(doing(&back), doing(rule), "{written}");
            assert_eq!(sent_on(&extras), sent_on(&r.extras), "{written}");
        }
        let mut changed = rule.clone();
        let Some(first) = first_text(&mut changed.filter) else { continue };
        match first {
            Condition::From { value, .. } | Condition::To { value, .. } => *value = "new@fuzz.example".into(),
            Condition::Subject { value, .. } | Condition::Preview { value, .. } => *value = "new".into(),
            _ => continue,
        }
        let Ok(written) = graph::rule_written_over(r, &changed, &r.extras) else { continue };
        let (back, extras) = read_one(&written);
        assert_eq!(doing(&back), doing(&changed), "{written}");
        assert_eq!(sent_on(&extras), sent_on(&r.extras), "{written}");
        assert_eq!(kept(&extras), kept(&r.extras), "what isn't shown kept: {written}");
    }
});
