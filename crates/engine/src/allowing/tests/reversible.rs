//! The reversible tools Always allow may cover (design C, slice 5): follow-up flags and
//! reminders, and a message saved in Drafts rather than opened. Each, approved, leaves what
//! Undo puts back.

use serde_json::json;

use super::chats::*;
use crate::model::FolderRole;

/// Flagged for follow-up by a day with a reminder, approved: flagged, due then, reminding then;
/// Undo takes it all back. Marked complete, its flag goes.
#[test]
fn a_follow_up_is_proposed_made_and_undone() {
    let mut s = ready("allow-follow-up");
    let story = id_of(&mut s, STORYBOARD);
    let c = send(&mut s, None, "Remind me about Zoe's storyboard tomorrow morning");
    let (q, asked) = question(&mut s);
    assert!(asked.tools.iter().any(|t| t.name == "follow_up_messages"), "offered");
    let tomorrow = mailcraft_model::dates::today(&s.clock) + 1;
    let at = mailcraft_model::dates::day_string(tomorrow);
    calls(&mut s, q, "", &[("follow_up_messages", json!({"ids": [story], "due": "tomorrow", "reminder": format!("{at}T09:00")}))]);
    let v = chat(&mut s, &c);
    let run = &v["chat"]["runs"][0];
    assert_eq!(run["state"], "proposed", "{v}");
    let what = run["what"].as_str().unwrap();
    assert!(what.starts_with(&format!("Flag “{STORYBOARD}” for follow-up, due ")) && what.contains(", reminding "), "{what}");
    let was = message(&mut s, "INBOX", STORYBOARD);
    let id = was.follow_up_id();
    assert!(!s.prefs.follow_up.contains_key(&id) && !s.prefs.mail_reminders.contains_key(&id), "nothing yet");

    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(message(&mut s, "INBOX", STORYBOARD).flags.flagged);
    assert_eq!(s.prefs.follow_up.get(&id), Some(&tomorrow));
    assert!(s.prefs.mail_reminders.contains_key(&id));
    s.run("edit.undo", &json!({})).unwrap();
    let m = message(&mut s, "INBOX", STORYBOARD);
    assert!(
        m.flags.flagged == was.flags.flagged && !s.prefs.follow_up.contains_key(&id) && !s.prefs.mail_reminders.contains_key(&id),
        "all of it put back"
    );

    // Marked complete: its flag goes, done today.
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("follow_up_messages", json!({"ids": [story], "done": true}))]);
    assert_eq!(chat(&mut s, &c)["chat"]["runs"][1]["what"], format!("Mark “{STORYBOARD}” complete"));
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(message(&mut s, "INBOX", STORYBOARD).flags.follow_up_complete());
}

/// A follow-up that says it's done and when it's due, or a day that isn't one, is refused as
/// it's proposed: the model hears why.
#[test]
fn a_follow_up_that_makes_no_sense_is_refused() {
    let mut s = ready("allow-follow-up-bad");
    let story = id_of(&mut s, STORYBOARD);
    let c = send(&mut s, None, "Flag it");
    let (q, _) = question(&mut s);
    calls(
        &mut s,
        q,
        "",
        &[
            ("follow_up_messages", json!({"ids": [story], "done": true, "due": "today"})),
            ("follow_up_messages", json!({"ids": [story], "due": "someday"})),
        ],
    );
    let v = chat(&mut s, &c);
    let runs = v["chat"]["runs"].as_array().unwrap();
    assert!(runs.iter().all(|r| r["state"] == "failed"), "{v}");
    assert!(runs[0]["result"].as_str().unwrap().contains("`done`"), "{v}");
}

/// A message saved to Drafts, approved: filed there, nothing opened in the window and nothing
/// sent; Undo deletes it again. Without `save`, it's opened for the person, as before.
#[test]
fn a_message_saved_to_drafts_opens_nothing_and_undo_takes_it_away() {
    let mut s = ready("allow-draft");
    let story = id_of(&mut s, STORYBOARD);
    let drafts = s.account("sample").and_then(|a| a.folder(FolderRole::Drafts)).map(|f| f.path.clone()).unwrap();
    let before = s.folder_state("sample", &drafts).messages.len();
    let c = send(&mut s, None, "Draft a yes to Zoe");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("write_message", json!({"reply_to": story, "body": "Thursday works.", "save": "drafts"}))]);
    let v = chat(&mut s, &c);
    assert_eq!(v["chat"]["runs"][0]["what"], format!("Save an answer to “{STORYBOARD}” in Drafts"), "{v}");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(s.compose.is_none() && s.composes.is_empty(), "nothing opened");
    let filed = s.folder_state("sample", &drafts).messages.clone();
    assert_eq!(filed.len(), before + 1);
    assert!(filed.iter().any(|m| m.subject == format!("Re: {STORYBOARD}")), "an answer, by its subject");
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, crate::model::Job::Send { .. })), "never sent");
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(s.folder_state("sample", &drafts).messages.len(), before, "taken away again");

    // A `save` it doesn't know is refused; none opens it, as before.
    let q = jobs
        .into_iter()
        .find_map(|j| match j {
            crate::model::Job::Ai { work: crate::model::AiWork::Ask { id, .. } } => Some(id),
            _ => None,
        })
        .unwrap();
    calls(
        &mut s,
        q,
        "",
        &[("write_message", json!({"body": "Hi", "save": "outbox"})), ("write_message", json!({"to": "zoe@studio.example", "body": "Hi"}))],
    );
    let v = chat(&mut s, &c);
    assert_eq!(v["chat"]["runs"][1]["state"], "failed", "{v}");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(s.compose.is_some(), "opened for the person");
}
