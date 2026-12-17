//! Always allow applied in a chat (design C, slice 4): what a rule covers is made at once and
//! kept in the run's changeset, off the window's Undo list; everything else stays a card. Runs
//! started by arriving mail never use it. Undo all puts back what it can, newest first, and says
//! what it couldn't.

use serde_json::{Value, json};

use super::chats::*;
use crate::Session;

/// A rule for `action` in the sample account, in chats.
fn allow(s: &mut Session, action: &str) {
    s.run("assistant.allow", &json!({"action": action, "accounts": ["sample"]})).unwrap();
}

/// The runs of chat `c`, by state, in the order called.
fn states(s: &mut Session, c: &str) -> Vec<String> {
    chat(s, c)["chat"]["runs"].as_array().unwrap().iter().map(|r| r["state"].as_str().unwrap().to_string()).collect()
}

/// A new chat whose model calls `tools` at once: its id.
fn proposing(s: &mut Session, tools: &[(&str, Value)]) -> String {
    let c = send(s, None, "Tidy up");
    let (q, _) = question(s);
    calls(s, q, "", tools);
    c
}

/// The name the tools give the task `title` (find_tasks' result, in brackets), and the
/// question asked with it.
fn task_named(s: &mut Session, title: &str) -> (String, u64) {
    let (q, _) = question(s);
    calls(s, q, "", &[("find_tasks", json!({"query": title}))]);
    let (q, asked) = question(s);
    let found = asked.turns.last().unwrap().results[0].content.clone();
    let line = found.lines().find(|l| l.contains(title)).unwrap_or_else(|| panic!("{found}"));
    (line.split('[').nth(1).and_then(|r| r.split(']').next()).unwrap().to_string(), q)
}

/// A move a rule covers is made at once: its card says so, the model hears it was made under
/// Always allow, and Ctrl+Z still undoes the person's own last action, not it. A change no rule
/// covers waits beside it.
#[test]
fn a_covered_move_is_made_unasked_and_off_the_windows_undo() {
    let mut s = ready("allow-move");
    let story = id_of(&mut s, STORYBOARD);
    // The person's own action first, on another message: Ctrl+Z is for it.
    let other = s.list.iter().find(|m| m.subject != STORYBOARD).map(|m| (m.key.to_id(), m.subject.clone())).unwrap();
    s.run("list.select", &json!({"key": other.0})).unwrap();
    let seen = message(&mut s, "INBOX", &other.1).flags.seen;
    s.run("mail.toggleRead", &json!({})).unwrap();
    let (stack, given) = (s.undo.len(), s.undo_given);
    allow(&mut s, "moveMessages");
    let c = proposing(
        &mut s,
        &[("move_messages", json!({"ids": [story], "folder": "archive"})), ("mark_messages", json!({"ids": [story], "read": true}))],
    );
    let v = chat(&mut s, &c);
    let runs = v["chat"]["runs"].as_array().unwrap();
    assert_eq!((runs[0]["state"].as_str(), runs[0]["byAlways"].as_bool()), (Some("done"), Some(true)), "{v}");
    assert_eq!(runs[1]["state"], "proposed", "no rule for marking: asked");
    assert!(message(&mut s, "Archive", STORYBOARD).key.folder == "Archive");
    assert_eq!((s.undo.len(), s.undo_given), (stack, given), "off the window's Undo list");
    let made = &v["chat"]["changesets"][0]["made"][0];
    assert_eq!((made["by"].as_str(), made["undo"].as_array().map(Vec::len)), (Some("always"), Some(1)), "{v}");

    s.run("assistant.decide", &json!({"chat": c, "approve": false})).unwrap();
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(results[0].content.starts_with("Made under the person's Always allow"), "{:?}", results[0].content);
    // Ctrl+Z: the person's mark, not the move.
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(message(&mut s, "INBOX", &other.1).flags.seen, seen, "their mark put back");
    assert_eq!(message(&mut s, "Archive", STORYBOARD).key.folder, "Archive", "the move stays");
}

/// Each kind of change a rule can name is made unasked under it, and asked without it.
#[test]
fn each_rule_covers_its_own_kind_of_change() {
    let mut s = ready("allow-each");
    s.run("category.create", &json!({"name": "Clients"})).unwrap();
    let story = id_of(&mut s, STORYBOARD);
    let tomorrow = mailcraft_model::dates::day_string(mailcraft_model::dates::today(&s.clock) + 1);
    // The move last: it gives the message a new key.
    let cases: Vec<(&str, &str, Value)> = vec![
        ("markRead", "mark_messages", json!({"ids": [story], "read": false})),
        ("flag", "mark_messages", json!({"ids": [story], "flagged": true})),
        ("categorize", "categorize_messages", json!({"ids": [story], "category": "Clients"})),
        ("followUp", "follow_up_messages", json!({"ids": [story], "due": "tomorrow"})),
        ("draft", "write_message", json!({"to": "zoe@studio.example", "body": "Thursday works.", "save": "drafts"})),
        ("addTask", "add_task", json!({"title": "Call the print shop", "due": tomorrow})),
        ("moveMessages", "move_messages", json!({"ids": [story], "folder": "archive"})),
    ];
    for (action, tool, input) in &cases {
        let asked = proposing(&mut s, &[(tool, input.clone())]);
        assert_eq!(states(&mut s, &asked), ["proposed"], "{action}: no rule yet");
        s.run("assistant.decide", &json!({"chat": asked, "approve": false})).unwrap();
        s.take_jobs();
        allow(&mut s, action);
        let made = proposing(&mut s, &[(tool, input.clone())]);
        assert_eq!(states(&mut s, &made), ["done"], "{action}: {}", chat(&mut s, &made));
        s.take_jobs();
    }
    // A task changed: found first, then changed under its rule.
    allow(&mut s, "changeTask");
    let c = send(&mut s, None, "Push the drives task");
    let (task, q) = task_named(&mut s, "Back up the edit drives");
    calls(&mut s, q, "", &[("change_task", json!({"id": task, "notes": "After the grade"}))]);
    assert_eq!(states(&mut s, &c).last().map(String::as_str), Some("done"), "{}", chat(&mut s, &c));
}

/// A rule covers only its accounts and where it applies: one for an automation doesn't cover
/// chats. Paused, none covers anything.
#[test]
fn a_rule_covers_its_place_and_accounts_alone_and_pauses() {
    let mut s = ready("allow-scope");
    let story = id_of(&mut s, STORYBOARD);
    let mv = ("move_messages", json!({"ids": [story], "folder": "archive"}));
    s.prefs.ai.always = crate::allowing::with_allowed(
        &[],
        &crate::allowing::Allowable::MoveMessages,
        &["sample".to_string()].into(),
        &crate::allowing::AllowSource::Automation { name: "Morning sort".into() },
        1,
    )
    .unwrap();
    let c = proposing(&mut s, std::slice::from_ref(&mv));
    assert_eq!(states(&mut s, &c), ["proposed"], "an automation's rule, in a chat");
    s.run("assistant.decide", &json!({"chat": c, "approve": false})).unwrap();
    s.take_jobs();
    s.prefs.ai.always = crate::allowing::with_allowed(
        &[],
        &crate::allowing::Allowable::MoveMessages,
        &["elsewhere".to_string()].into(),
        &crate::allowing::AllowSource::Chats,
        1,
    )
    .unwrap();
    let c = proposing(&mut s, std::slice::from_ref(&mv));
    assert_eq!(states(&mut s, &c), ["proposed"], "another account's rule");
    s.run("assistant.decide", &json!({"chat": c, "approve": false})).unwrap();
    s.take_jobs();
    allow(&mut s, "moveMessages");
    s.run("assistant.allowPause", &json!({"on": true})).unwrap();
    let c = proposing(&mut s, std::slice::from_ref(&mv));
    assert_eq!(states(&mut s, &c), ["proposed"], "paused");
}

/// What Undo can't put back, or that empties for good, is always asked, whatever the rules:
/// moving to Deleted Items or Junk Email, deleting, opening a message to send, a rule.
#[test]
fn deletes_junk_sends_and_rules_are_always_asked() {
    let mut s = ready("allow-never");
    for action in ["moveMessages", "markRead", "flag", "draft", "addTask"] {
        allow(&mut s, action);
    }
    let story = id_of(&mut s, STORYBOARD);
    let c = proposing(
        &mut s,
        &[
            ("move_messages", json!({"ids": [story], "folder": "trash"})),
            ("move_messages", json!({"ids": [story], "folder": "junk"})),
            ("move_messages", json!({"ids": [story], "folder": "Trash"})),
            ("delete_messages", json!({"ids": [story]})),
            ("write_message", json!({"to": "zoe@studio.example", "body": "Hi"})),
            (
                "add_rule",
                json!({"name": "Zoe", "account": "sample", "where": {"if": "from", "op": "contains", "value": "zoe"}, "actions": [{"do": "flag"}]}),
            ),
        ],
    );
    let st = states(&mut s, &c);
    assert!(st.iter().all(|x| x == "proposed" || x == "failed"), "{st:?}");
    assert!(st.iter().filter(|x| *x == "proposed").count() >= 5, "{st:?}");
    assert!(message(&mut s, "INBOX", STORYBOARD).key.folder == "INBOX", "nothing moved");
}

/// An automation started by arriving mail never uses Always allow, even with a rule for that
/// automation, nor can its card offer it; run now, the same rule makes the change.
#[test]
fn a_mail_started_run_never_uses_always_allow() {
    let mut s = ready("allow-mail-started");
    let story = id_of(&mut s, STORYBOARD);
    s.run("automation.save", &json!({"name": "Morning sort", "job": "Sort it", "when": {"kind": "arrives"}})).unwrap();
    s.run("assistant.allow", &json!({"action": "moveMessages", "accounts": ["sample"], "source": {"kind": "automation", "name": "Morning sort"}}))
        .unwrap();
    let mv = [("move_messages", json!({"ids": [story], "folder": "archive"}))];
    arrives(&mut s, 9_001, "Invoice 42");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &mv);
    let by_mail = s.run("assistant.chats", &json!({})).unwrap()["chats"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(states(&mut s, &by_mail), ["proposed"], "{}", chat(&mut s, &by_mail));
    assert_eq!(chat(&mut s, &by_mail)["chat"]["automation"], "Morning sort");
    let refused = s.run("assistant.decide", &json!({"chat": by_mail, "call": "call_0", "approve": true, "always": true})).unwrap_err();
    assert!(refused.to_string().contains("arriving message"), "{refused}");
    assert_eq!(s.prefs.ai.always.len(), 1, "no rule added");

    let now = s.run("automation.run", &json!({"name": "Morning sort"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &mv);
    assert_eq!(states(&mut s, &now), ["done"], "{}", chat(&mut s, &now));
}

/// A run makes at most 30 changes unasked since the person last spoke: the rest are asked.
#[test]
fn a_run_stops_making_changes_unasked_at_its_cap() {
    let mut s = ready("allow-cap");
    allow(&mut s, "markRead");
    let story = id_of(&mut s, STORYBOARD);
    let marks: Vec<(&str, Value)> = (0..16).map(|n| ("mark_messages", json!({"ids": [story], "read": n % 2 == 0}))).collect();
    let c = proposing(&mut s, &marks);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &marks);
    let st = states(&mut s, &c);
    assert_eq!(st.iter().filter(|x| *x == "done").count(), crate::allowing::AUTO_CHANGES_MOST, "{st:?}");
    assert_eq!(st.iter().filter(|x| *x == "proposed").count(), 2, "{st:?}");
}

/// Approving with "Always allow this" makes the rule, then the change; one Undo can't put back
/// is refused and nothing is decided; an outside agent can't do it.
#[test]
fn approving_with_always_makes_the_rule() {
    let mut s = ready("allow-from-card");
    let story = id_of(&mut s, STORYBOARD);
    let c = proposing(&mut s, &[("delete_messages", json!({"ids": [story]})), ("mark_messages", json!({"ids": [story], "flagged": true}))]);
    let refused = s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": true, "always": true})).unwrap_err();
    assert!(refused.to_string().contains("can't be always allowed"), "{refused}");
    assert_eq!(states(&mut s, &c), ["proposed", "proposed"], "nothing decided");
    s.prefs.agents_run = true;
    assert!(s.agent_may_run("assistant.decide", &json!({"chat": c, "call": "call_1", "approve": true, "always": true})).is_err());
    s.run("assistant.decide", &json!({"chat": c, "call": "call_1", "approve": true, "always": true})).unwrap();
    assert_eq!(s.prefs.ai.always.len(), 1);
    assert_eq!(s.prefs.ai.always[0].action, crate::allowing::Allowable::Flag);
    assert!(message(&mut s, "INBOX", STORYBOARD).flags.flagged);
}

/// Undo all after a restart puts back what it can, newest first: a draft goes from Drafts, but a
/// message moved on since (by a sync, or the person) isn't forced back, nor are its marks, and
/// that's said. The next thing the person says tells the model what they undid.
#[test]
fn undo_all_puts_back_what_it_can_after_a_restart_and_says_what_it_cant() {
    let mut s = ready("allow-undo-all");
    for action in ["moveMessages", "flag", "draft"] {
        allow(&mut s, action);
    }
    let story = id_of(&mut s, STORYBOARD);
    s.run("list.select", &json!({"key": story})).unwrap();
    s.run("mail.flag", &json!({"on": false})).unwrap();
    let c = proposing(
        &mut s,
        &[
            ("mark_messages", json!({"ids": [story], "flagged": true})),
            ("write_message", json!({"to": "zoe@studio.example", "subject": "Frames", "body": "On their way.", "save": "drafts"})),
            ("move_messages", json!({"ids": [story], "folder": "archive"})),
        ],
    );
    assert_eq!(states(&mut s, &c), ["done", "done", "done"]);
    assert!(message(&mut s, "Archive", STORYBOARD).flags.flagged);
    // A sync moves it on from Archive.
    let archived = message(&mut s, "Archive", STORYBOARD).key.clone();
    s.apply_op("sample", mailcraft_model::Op::Move { keys: vec![archived], to: "Sent".into() });
    assert!(message(&mut s, "Sent", STORYBOARD).flags.flagged);

    // After a restart: the chat read again from disk.
    let (store, now) = (s.store.clone().unwrap(), s.clock.now);
    s.take_jobs();
    drop(s);
    let mut s = Session::open(Some(store), mailcraft_model::dates::Clock::new(now, 0));
    let undone = s.run("assistant.undoRun", &json!({"chat": c})).unwrap();
    let failed = undone["failed"].as_array().unwrap();
    let why = |n: usize| failed[n]["why"].as_str().unwrap().to_string();
    assert_eq!(failed.len(), 2, "{undone}");
    assert!(why(0).contains("isn't where it was moved to any more"), "{undone}");
    assert!(why(1).contains("has moved since"), "said, not claimed: {undone}");
    assert_eq!(undone["undone"].as_array().map(Vec::len), Some(1), "the draft: {undone}");
    assert!(!s.folder_state("sample", "Drafts").messages.iter().any(|m| m.subject == "Frames"), "the draft went");
    let runs = chat(&mut s, &c)["chat"]["runs"].clone();
    assert_eq!(runs.as_array().unwrap().iter().filter(|r| r["undone"] == true).count(), 1, "{runs}");
    // Undone already: not again.
    let again = s.run("assistant.undoRun", &json!({"chat": c})).unwrap();
    assert_eq!(again["undone"].as_array().map(Vec::len), Some(0), "{again}");
    // What they undid goes to the model with what they say next.
    model_on(&mut s);
    send(&mut s, Some(&c), "Thanks");
    let (_, asked) = question(&mut s);
    let said = &asked.turns.last().unwrap().text;
    assert!(said.contains("(The person undid: ") && said.contains("Frames"), "{said}");
}

/// Undo all of a run whose mail is where it put it: back where it was, and the window's own
/// Undo list as it was.
#[test]
fn undo_all_puts_a_move_back() {
    let mut s = ready("allow-undo-move");
    allow(&mut s, "moveMessages");
    let story = id_of(&mut s, STORYBOARD);
    let c = proposing(&mut s, &[("move_messages", json!({"ids": [story], "folder": "archive"}))]);
    assert_eq!(states(&mut s, &c), ["done"]);
    let given = s.undo_given;
    let undone = s.run("assistant.undoMade", &json!({"chat": c, "call": "call_0"})).unwrap();
    assert_eq!(undone["undone"].as_array().map(Vec::len), Some(1), "{undone}");
    assert_eq!(message(&mut s, "INBOX", STORYBOARD).key.folder, "INBOX");
    assert_eq!(s.undo_given, given);
}

/// A folder inside Deleted Items or Junk Email (a folder deleted goes into Deleted Items whole)
/// is emptied, or expires, with it: a move there is asked, as one to Deleted Items itself is.
#[test]
fn a_move_into_a_folder_inside_deleted_items_is_asked() {
    let mut s = ready("allow-bin-folder");
    allow(&mut s, "moveMessages");
    let trash = s.account("sample").and_then(|a| a.folder(mailcraft_model::FolderRole::Trash)).map(|f| f.path.clone()).unwrap();
    s.run("folder.create", &json!({"account": "sample", "parent": trash, "name": "Old projects"})).unwrap();
    let inside = s.account("sample").and_then(|a| a.folders.iter().find(|f| f.path.ends_with("Old projects"))).map(|f| f.path.clone()).unwrap();
    assert_ne!(inside, trash);
    s.take_jobs();
    let story = id_of(&mut s, STORYBOARD);
    let c = proposing(&mut s, &[("move_messages", json!({"ids": [story], "folder": inside}))]);
    assert_eq!(states(&mut s, &c), ["proposed"], "{}", chat(&mut s, &c));
    assert_eq!(message(&mut s, "INBOX", STORYBOARD).key.folder, "INBOX", "nothing moved");
}

/// A change the person approved is on the window's Undo list too: undone there with Ctrl+Z, it's
/// undone in its chat as well, so Undo all doesn't put it back again over what the person did
/// since.
#[test]
fn an_approved_change_undone_with_ctrl_z_is_not_undone_again() {
    let mut s = ready("allow-undone-in-window");
    let story = id_of(&mut s, STORYBOARD);
    s.run("list.select", &json!({"key": story})).unwrap();
    s.run("mail.flag", &json!({"on": false})).unwrap();
    let c = proposing(&mut s, &[("mark_messages", json!({"ids": [story], "flagged": true}))]);
    s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": true})).unwrap();
    assert!(message(&mut s, "INBOX", STORYBOARD).flags.flagged);
    // Ctrl+Z puts it back; the person then flags it themselves.
    s.run("edit.undo", &json!({})).unwrap();
    assert!(!message(&mut s, "INBOX", STORYBOARD).flags.flagged);
    s.run("list.select", &json!({"key": story})).unwrap();
    s.run("mail.flag", &json!({"on": true})).unwrap();
    let runs = chat(&mut s, &c)["chat"]["runs"].clone();
    assert_eq!(runs[0]["undone"], true, "{runs}");
    assert!(s.run("assistant.undoRun", &json!({"chat": c})).is_err(), "nothing left to undo");
    assert!(message(&mut s, "INBOX", STORYBOARD).flags.flagged, "the person's own flag stays");
}

/// What the person said, changed and sent again, begins a run of its own: Undo all undoes what
/// that run made, not what the version it replaced made, and the cap counts it afresh.
#[test]
fn an_edited_request_keeps_its_own_changes() {
    let mut s = ready("allow-edited");
    allow(&mut s, "moveMessages");
    allow(&mut s, "markRead");
    let story = id_of(&mut s, STORYBOARD);
    let c = proposing(&mut s, &[("move_messages", json!({"ids": [story], "folder": "archive"}))]);
    assert_eq!(states(&mut s, &c), ["done"]);
    s.run("assistant.stop", &json!({"chat": c})).unwrap();
    s.take_jobs();
    s.clock.now += 60;
    s.run("assistant.edit", &json!({"chat": c, "turn": 0, "text": "Just mark it read"})).unwrap();
    let archived = message(&mut s, "Archive", STORYBOARD).key.to_id();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("mark_messages", json!({"ids": [archived], "read": false}))]);
    assert_eq!(states(&mut s, &c), ["done"], "{}", chat(&mut s, &c));
    let sets = chat(&mut s, &c)["chat"]["changesets"].clone();
    assert_eq!(sets.as_array().map(Vec::len), Some(2), "a run of its own: {sets}");
    let undone = s.run("assistant.undoRun", &json!({"chat": c})).unwrap();
    assert_eq!(undone["undone"].as_array().map(Vec::len), Some(1), "{undone}");
    assert_eq!(message(&mut s, "Archive", STORYBOARD).key.folder, "Archive", "the replaced version's move stays");
    // Its card's Undo is for its own call, which the replaced version's had the id of too.
    assert!(s.run("assistant.undoMade", &json!({"chat": c, "call": "call_0"})).is_err(), "undone already");
    assert_eq!(message(&mut s, "Archive", STORYBOARD).key.folder, "Archive", "the replaced version's move stays");
}

/// Undo all puts marks back on mail where it was, whatever folder the window shows: a message
/// not on view hasn't moved.
#[test]
fn undo_all_puts_marks_back_with_another_folder_on_view() {
    let mut s = ready("allow-undo-marks");
    allow(&mut s, "flag");
    let story = id_of(&mut s, STORYBOARD);
    s.run("list.select", &json!({"key": story})).unwrap();
    s.run("mail.flag", &json!({"on": false})).unwrap();
    let c = proposing(&mut s, &[("mark_messages", json!({"ids": [story], "flagged": true}))]);
    assert_eq!(states(&mut s, &c), ["done"]);
    assert!(message(&mut s, "INBOX", STORYBOARD).flags.flagged);
    s.run("folder.open", &json!({"account": "sample", "folder": "Archive"})).unwrap();
    let undone = s.run("assistant.undoRun", &json!({"chat": c})).unwrap();
    assert_eq!(undone["undone"].as_array().map(Vec::len), Some(1), "{undone}");
    assert!(!message(&mut s, "INBOX", STORYBOARD).flags.flagged, "its flag taken off again");
}
