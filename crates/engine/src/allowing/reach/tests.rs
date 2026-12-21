//! The guard over the whole registry (design C, section 5): a command marked undoable leaves an
//! Undo entry each time it changes something, none that changes settings or is the person's
//! alone is, and one that leaves an Undo entry and isn't marked is listed here with why.

use serde_json::{Value, json};

use super::*;
use crate::Session;
use crate::tests::sample_session;

/// Commands that leave an Undo entry for some params but not all, so they aren't marked
/// undoable: what they change otherwise stays changed.
const PARTLY_UNDONE: [(&str, &str); 11] = [
    ("mail.move", "moved to another account's folder, it's copied there and deleted here, with no Undo"),
    ("mail.ignore", "the conversation is kept on the ignored list, a setting"),
    ("mail.sweep", "allAndLater makes a rule, olderThan a standing sweep"),
    ("mail.notJunk", "always: the sender joins the safe senders, a setting"),
    ("list.rowAction", "pin has no Undo"),
    ("event.update", "only a move to another calendar alone has Undo"),
    ("hub.save", "a new deal has no Undo"),
    ("spelling.ignoreAll", "only clearing the words has Undo"),
    ("quickStep.1", "a Quick Step can do anything a step can"),
    ("view.allInboxes", "taken off Favorites has Undo; put back, a setting, has none"),
    ("view.allSent", "taken off Favorites has Undo; put back, a setting, has none"),
];

/// The inbox's first message selected, the folder open.
fn select_first(s: &mut Session) {
    let _ = s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"}));
    if let Some(k) = s.list.first().map(|m| m.key.clone()) {
        s.selection = vec![k];
    }
}

/// The inbox's message `n` (0 is the newest), by key.
fn inbox_key(s: &mut Session, n: usize) -> String {
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.list.get(n).map(|m| m.key.to_id()).unwrap()
}

/// Selects `n`th inbox message and gives the params that change it, for each undoable command:
/// run so, each must leave an Undo entry. Every undoable command must be here.
fn undoable_case(s: &mut Session, id: &str) -> Option<Value> {
    let key = inbox_key(s, 0);
    s.run("list.select", &json!({"key": key})).unwrap();
    let group = |s: &mut Session| s.run("contactGroup.create", &json!({"name": "Crew", "addresses": "kit@studio.example"})).unwrap()["uid"].clone();
    Some(match id {
        "mail.delete" | "mail.archive" | "mail.junk" | "mail.toggleRead" => json!({}),
        "mail.markRead" => {
            s.run("mail.markUnread", &json!({})).unwrap();
            json!({})
        }
        "mail.markUnread" => {
            s.run("mail.markRead", &json!({})).unwrap();
            json!({})
        }
        "mail.flag" => json!({"due": "tomorrow"}),
        "mail.categorize" => json!({"keyword": "$label6", "on": true}),
        "mail.markAllRead" => {
            s.run("mail.markUnread", &json!({})).unwrap();
            json!({"account": "sample", "folder": "INBOX"})
        }
        "mail.editSubject" => json!({"key": key, "subject": "Another subject"}),
        "notice.act" => json!({"action": "archive", "keys": [key]}),
        "mail.sweepPile" => {
            // Its sender has two messages in the Inbox now: the older goes.
            s.run("mail.copy", &json!({"folder": "INBOX"})).unwrap();
            json!({"key": key})
        }
        "mail.archiveOld" => {
            // A read message forty days old in the Inbox.
            let store = s.store.clone().unwrap();
            let mut st = store.load_folder("sample", "INBOX").unwrap();
            let mut m = mailcraft_model::Summary::clone(&st.messages[0]);
            m.key.uid = 9_000;
            (m.message_id, m.flags.seen, m.flags.flagged, m.date) = ("<old@studio.example>".into(), true, false, s.clock.now - 40 * 86_400);
            m.flags.keywords.clear();
            st.messages.insert(0, m.into());
            store.save_folder("sample", "INBOX", &st).unwrap();
            s.apply(mailcraft_model::Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
            json!({"account": "sample"})
        }
        "event.move" => {
            let uid =
                s.run("event.create", &json!({"summary": "Colour grade", "start": "2026-10-21T10:15", "end": "2026-10-21T11:45"})).unwrap()["uid"]
                    .clone();
            json!({"uid": uid, "by": 1800})
        }
        "contactGroup.create" => json!({"name": "Crew", "addresses": "kit@studio.example"}),
        "contactGroup.rename" => json!({"uid": group(s), "name": "Grip"}),
        "contactGroup.add" => json!({"uid": group(s), "addresses": "lou@studio.example"}),
        "contactGroup.remove" => json!({"uid": group(s), "addresses": ["kit@studio.example"]}),
        "contactGroup.delete" => json!({"uid": group(s)}),
        _ => return None,
    })
}

#[test]
fn every_undoable_command_leaves_an_undo_entry() {
    let ids: Vec<&'static str> = crate::cmd::registry().all().iter().filter(|c| c.reach == CommandReach::Undoable).map(|c| c.id).collect();
    assert!(ids.len() >= 15, "{ids:?}");
    for id in ids {
        let mut s = sample_session(&format!("reach-{id}"));
        let params = undoable_case(&mut s, id).unwrap_or_else(|| panic!("{id} is marked undoable: give it a case in undoable_case"));
        let asks = s.registry().get(id).and_then(|c| c.asks).is_some_and(|asks| asks(&s, &params));
        assert!(!asks, "{id}: its case asks, so it says nothing of Undo");
        let before = s.undo_given;
        s.run(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"));
        assert!(s.undo_given > before, "{id} {params} changed something and left no Undo entry");
    }
}

#[test]
fn no_setting_nor_the_persons_own_command_is_undoable() {
    let s = sample_session("reach-person");
    for c in s.registry().all().iter().filter(|c| c.reach == CommandReach::Undoable) {
        assert!(c.setting.is_empty(), "{} changes a setting", c.id);
        assert!(!PERSON_PREFIXES.iter().any(|p| c.id.starts_with(p)), "{} is the person's own", c.id);
        assert!(!crate::agents::PERSON_ONLY.contains(&c.id), "{} is the person's alone", c.id);
        assert!(s.agent_command(c.id).is_ok(), "{} is refused to agents", c.id);
    }
}

#[test]
fn a_command_that_leaves_undo_is_classified() {
    let mut s = sample_session("reach-all");
    let all: Vec<(&'static str, CommandReach)> = s.registry().all().iter().map(|c| (c.id, c.reach)).collect();
    for (id, _) in PARTLY_UNDONE {
        assert!(all.iter().any(|(c, reach)| c == &id && *reach != CommandReach::Undoable), "{id}");
    }
    let mut unmarked = Vec::new();
    for (id, reach) in all {
        // Those that leave MailCraft, or take its window away, would end the run.
        if id.starts_with("app.") || id.starts_with("account.remove") || id.starts_with("backup.") || id.starts_with("dataFile.") {
            continue;
        }
        for params in [json!({}), json!({"on": true}), json!({"on": false})] {
            select_first(&mut s);
            let before = s.undo_given;
            let _ = s.run(id, &params);
            if s.undo_given != before && reach != CommandReach::Undoable && !PARTLY_UNDONE.iter().any(|(p, _)| *p == id) {
                unmarked.push(format!("{id} {params}"));
            }
        }
    }
    assert!(unmarked.is_empty(), "these leave an Undo entry: mark them .undoable(), or list them in PARTLY_UNDONE with why: {unmarked:?}");
}

#[test]
fn a_command_that_reads_changes_nothing() {
    let mut s = sample_session("reach-reads");
    let reads: Vec<&'static str> = s.registry().all().iter().filter(|c| c.reach == CommandReach::Reads).map(|c| c.id).collect();
    assert!(!reads.is_empty());
    for id in reads {
        select_first(&mut s);
        let (undo, prefs) = (s.undo_given, serde_json::to_value(&s.prefs).unwrap());
        let _ = s.run(id, &json!({}));
        assert_eq!((s.undo_given, serde_json::to_value(&s.prefs).unwrap()), (undo, prefs), "{id} is marked reads, and changed something");
        assert!(s.take_jobs().is_empty(), "{id} is marked reads, and asked for work");
    }
}

#[test]
fn the_assistant_reaches_only_undoable_commands_off_the_selection() {
    let s = sample_session("reach-exposed");
    let registry = s.registry();
    let reached: Vec<&str> = registry.all().iter().filter(|c| s.assistant_exposed(c.id, &json!({})).is_ok()).map(|c| c.id).collect();
    for id in &reached {
        let c = registry.get(id).unwrap();
        assert!(c.reach == CommandReach::Undoable && !c.on_selection, "{id}");
    }
    for id in ["mail.editSubject", "contactGroup.create", "notice.act"] {
        assert!(reached.contains(&id), "{id}: {reached:?}");
    }
    // The selection's, settings, the person's own and those that ask are refused, each said why.
    for (id, params) in [
        ("mail.archive", json!({})),
        ("options.noAnswer", json!({})),
        ("assistant.allow", json!({})),
        ("compose.send", json!({})),
        ("rules.save", json!({})),
        ("no.such", json!({})),
    ] {
        let why = s.assistant_exposed(id, &params).unwrap_err();
        assert!(!why.is_empty(), "{id}");
    }
    // An Always allow rule never names a delete or a move to Junk Email.
    let coverable: Vec<&str> = registry.all().iter().filter(|c| coverable(c)).map(|c| c.id).collect();
    for id in ALWAYS_ASKED {
        assert!(registry.get(id).is_some(), "{id} isn't a command");
        assert!(!coverable.contains(&id), "{id}");
    }
    assert!(coverable.contains(&"mail.editSubject"), "{coverable:?}");
    // Nor an event's or a contact's change (the owner's default: they stay asked), though Undo
    // puts them back.
    for id in ["event.move", "contactGroup.create", "contactGroup.add", "contactGroup.rename"] {
        assert!(!coverable.contains(&id), "{id}: {coverable:?}");
    }
}

#[test]
fn the_command_list_says_each_ones_reach() {
    let listed = crate::cmd::registry().describe();
    let reach = |id: &str| listed.as_array().unwrap().iter().find(|c| c["id"] == id).map(|c| c["reach"].clone());
    assert_eq!(reach("mail.editSubject"), Some(json!("undoable")));
    assert_eq!(reach("category.list"), Some(json!("reads")));
    assert_eq!(reach("compose.send"), Some(json!("lasting")));
}
