//! Exchange Web Services answers: the input is an answer to `GetInboxRules` (issue #139), read as
//! MailCraft reads an Exchange mailbox's rules on its server. Each rule, unchanged, is written as
//! the server wrote it; written as it would be sent, it reads as the same rule again, its
//! exceptions and forwards too (gap 26); with its first text changed, written over the rule as
//! read as an edit here is (issue #214), it reads as changed, what MailCraft doesn't show of it
//! kept. The same input is read as an answer to `GetUserAvailability` too (issue #140): an
//! answer for each person asked about, in order, each time taken ending no sooner than it starts;
//! and as an answer to `GetEvents` (issue #145): the folders it names, each once, never empty, no
//! more than are kept; and as an answer to `ExpandDL` (issues #320, #321): a group's people, each
//! once. And as the work time Outlook keeps for a mailbox, as an Exchange mailbox's document and
//! as Microsoft Graph's `workingHours`: hours that can be worked, which written back, in that
//! document in place or in a new one, read the same.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_model::organize::{Condition, Rule, ServerExtras};
use mailcraft_model::pim::work_hours::WorkPeriod;
use mailcraft_net::{ews, work_time};

/// What a rule does, in an order of its own (the server's order may be any), and whether all its
/// conditions must match.
fn doing(r: &mailcraft_model::organize::Rule) -> (Vec<String>, bool, Vec<String>, bool) {
    let tests = r.filter.tests();
    let any = matches!(&r.filter, Condition::Any { of } if of.len() > 1);
    let mut c: Vec<String> = tests.iter().map(|c| format!("{c:?}")).collect();
    let mut a: Vec<String> = r.actions.iter().map(|a| format!("{a:?}")).collect();
    c.sort();
    c.dedup();
    a.sort();
    a.dedup();
    (c, !any, a, r.stop)
}

/// Where a rule sends mail on, and its exceptions, in an order of their own.
fn sent_on(x: &ServerExtras) -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>) {
    let mut except: Vec<String> = x.except.iter().map(|c| format!("{c:?}")).collect();
    except.sort();
    except.dedup();
    (except, x.forward_to.clone(), x.forward_attached_to.clone(), x.redirect_to.clone())
}

/// A rule's conditions, exceptions and actions (as written) read back as a rule of the server's.
fn read_one(written: &str) -> (Rule, ServerExtras) {
    let again = format!(
        "<GetInboxRulesResponse ResponseClass=\"Success\"><InboxRules><Rule><RuleId>x</RuleId><IsEnabled>true</IsEnabled>{written}</Rule></InboxRules></GetInboxRulesResponse>"
    );
    let back = ews::read_rules_answer(&again).expect("a rule written reads");
    let r = back.rules.into_iter().next().expect("one rule");
    (r.rule.expect("as MailCraft's own"), r.extras)
}

/// The first of a rule's tests that holds text, however its tests combine.
fn first_text(c: &mut Condition) -> Option<&mut Condition> {
    match c {
        Condition::All { of } | Condition::Any { of } => of.iter_mut().find_map(first_text),
        Condition::Not { of } => first_text(of),
        Condition::From { .. } | Condition::To { .. } | Condition::Subject { .. } | Condition::AnyText { .. } | Condition::Preview { .. } => Some(c),
        _ => None,
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(xml) = std::str::from_utf8(data) else { return };
    // The work time Outlook keeps (an Exchange mailbox's document, Graph's `workingHours`): any
    // read can be worked, and reads back the same when written, in place or anew.
    let sound = |p: &WorkPeriod| p.days & 0x7f != 0 && p.days < 0x80 && p.start < p.end && p.end <= 24 * 60;
    let other = WorkPeriod { days: 0b100_0001, start: 7 * 60, end: 23 * 60 + 59 };
    if let Some(h) = work_time::from_xml(xml) {
        assert!(h.periods.len() == 1 && h.periods.iter().all(sound), "{h:?}");
        let p = h.periods[0];
        let back = work_time::from_xml(&work_time::new_xml(p, &h.zone)).expect("a new document reads");
        assert_eq!((back.periods, back.zone), (vec![p], h.zone.clone()));
        if let Some(doc) = work_time::with_work(xml, other) {
            let back = work_time::from_xml(&doc).expect("a document changed in place reads");
            assert_eq!((back.periods, back.zone), (vec![other], h.zone));
        }
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(xml)
        && let Some(h) = work_time::from_graph(&v)
    {
        assert!(h.periods.len() == 1 && h.periods.iter().all(sound), "{h:?}");
        let zone = v.get("timeZone").cloned().unwrap_or_default();
        let back = work_time::from_graph(&work_time::graph_hours(h.periods[0], zone)).expect("Graph's work time written reads");
        assert_eq!(back, h);
    }
    let people = ["a@x.example".to_string(), "b@x.example".to_string(), "c@x.example".to_string()];
    let answers = ews::availability_answers(&ews::parse(xml), &people);
    assert_eq!(answers.len(), people.len());
    for (a, p) in answers.iter().zip(&people) {
        assert_eq!(&a.email, p);
        assert!(a.busy.is_empty() || a.error.is_none());
        assert!(a.busy.len() <= 5000);
        for b in &a.busy {
            assert!(b.end >= b.start);
            assert!(b.subject.chars().count() <= 256 && b.location.chars().count() <= 256);
        }
    }
    // An answer to `ExpandDL` (issues #320, #321): each person once, an address each, no more
    // than are kept.
    if let Ok(Some(members)) = ews::group_members_answer(&ews::parse(xml)) {
        assert!(members.len() <= ews::GROUP_MAX);
        for (i, m) in members.iter().enumerate() {
            assert!(m.email.contains('@') && !members[..i].iter().any(|x| x.email.eq_ignore_ascii_case(&m.email)), "{m:?}");
        }
    }
    if let Ok(got) = ews::watch_events(&ews::parse(xml)) {
        assert!(got.folders.len() <= ews::WATCH_CHANGED_MAX);
        for (i, f) in got.folders.iter().enumerate() {
            assert!(!f.is_empty() && f.len() <= 1024 && !got.folders[..i].contains(f), "{f:?}");
        }
    }
    let Ok(rules) = ews::read_rules_answer(xml) else { return };
    for r in &rules.rules {
        let Some(rule) = &r.rule else { continue };
        // Written over the rule as read, unchanged: as the server wrote it (gap 26).
        if let Ok(same) = ews::rule_written_over(r, rule, &r.extras) {
            assert_eq!(same, r.raw, "unchanged, as it came");
        }
        if let Ok(written) = ews::rule_written(rule, &r.extras) {
            let back = read_one(&written);
            assert_eq!(doing(&back.0), doing(rule), "{written}");
            assert_eq!(sent_on(&back.1), sent_on(&r.extras), "{written}");
        }
        // Its first text changed here, written over the rule as it was read: what it doesn't
        // show kept as it came, or the change refused.
        let mut changed = rule.clone();
        let Some(first) = first_text(&mut changed.filter) else { continue };
        match first {
            Condition::From { value, .. } | Condition::To { value, .. } => *value = "new@fuzz.example".into(),
            Condition::Subject { value, .. } | Condition::AnyText { value, .. } | Condition::Preview { value, .. } => *value = "new".into(),
            _ => continue,
        }
        let Ok(written) = ews::rule_written_over(r, &changed, &r.extras) else { continue };
        let back = read_one(&written);
        assert_eq!(doing(&back.0), doing(&changed), "{written}");
        assert_eq!(sent_on(&back.1), sent_on(&r.extras), "{written}");
        let kinds = |x: &ServerExtras| {
            let mut k = x.kept.clone();
            k.sort();
            k
        };
        assert_eq!(kinds(&back.1), kinds(&r.extras), "what isn't shown kept: {written}");
    }
});
