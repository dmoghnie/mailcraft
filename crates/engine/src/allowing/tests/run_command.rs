//! The command registry for MailCraft's own AI (design C, slice 6): `run_command` proposes only
//! commands Undo puts back that name what they act on; the person's own, settings, those that ask
//! and those on the window's selection are refused; what a command answers never reaches the
//! model; and nothing of an account whose mail may not go to the chat's model is reached through
//! one.

use serde_json::{Value, json};

use super::chats::*;
use crate::CommandReach;
use crate::Session;
use crate::allowing::reach::{TARGETS, target_of};
use crate::tests::sample_session;

/// The runs of chat `c`: each one's state and what it gave back.
fn runs(s: &mut Session, c: &str) -> Vec<(String, String)> {
    let v = chat(s, c);
    v["chat"]["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["state"].as_str().unwrap().to_string(), r["result"].as_str().unwrap_or("").to_string()))
        .collect()
}

/// A new chat whose model calls `run_command` with each of `commands` at once: its id.
fn running(s: &mut Session, commands: &[(&str, Value)]) -> String {
    let c = send(s, None, "Tidy up");
    let (q, _) = question(s);
    let tools: Vec<(&str, Value)> = commands.iter().map(|(id, params)| ("run_command", json!({"command": id, "params": params}))).collect();
    calls(s, q, "", &tools);
    c
}

/// Every command MailCraft's AI could reach (Undo puts it back, not on the selection, no
/// setting, an outside agent may ask for it) says what it acts on, and every one that does is
/// such a command: a command that comes within its reach is classed before it can be proposed.
#[test]
fn every_command_the_assistant_may_reach_names_its_target() {
    let s = sample_session("run-command-targets");
    let registry = s.registry();
    let reachable: Vec<&str> = registry
        .all()
        .iter()
        .filter(|c| crate::allowing::reach::unreachable_why(c).is_none() && s.agent_command(c.id).is_ok())
        .map(|c| c.id)
        .collect();
    for id in &reachable {
        assert!(target_of(id).is_some(), "{id} is within MailCraft's AI's reach: give it its target in run_command.rs's TARGETS");
    }
    for (id, _) in TARGETS {
        let spec = registry.get(id).unwrap_or_else(|| panic!("{id} isn't a command"));
        assert_eq!(spec.reach, CommandReach::Undoable, "{id}");
        assert!(reachable.contains(&id), "{id} is out of reach: take it out of TARGETS");
    }
}

/// Approved, a command runs: the model hears that it ran, never what it answered, and Undo puts
/// it back. With a rule naming it, it's made unasked.
#[test]
fn a_command_runs_once_approved_and_its_answer_stays_here() {
    let mut s = ready("run-command-approved");
    let story = id_of(&mut s, STORYBOARD);
    let c = running(&mut s, &[("mail.editSubject", json!({"key": story, "subject": "Storyboard, Thursday 2 pm"}))]);
    assert_eq!(runs(&mut s, &c)[0].0, "proposed", "{}", chat(&mut s, &c));
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let (q, asked) = question(&mut s);
    let said = &asked.turns.last().unwrap().results[0].content;
    assert_eq!(said, "Approved. Done: Edit subject ran.");
    assert_eq!(message(&mut s, "INBOX", "Storyboard, Thursday 2 pm").subject, "Storyboard, Thursday 2 pm");
    calls(&mut s, q, "Done.", &[]);
    s.run("assistant.undoMade", &json!({"chat": c, "call": "call_0"})).unwrap();
    assert_eq!(message(&mut s, "INBOX", STORYBOARD).subject, STORYBOARD, "Undo puts it back");

    // A contact group made: its uid, what the command answers, isn't told.
    let c = running(&mut s, &[("contactGroup.create", json!({"name": "Crew", "addresses": "kit@studio.example", "account": "sample"}))]);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let (_, asked) = question(&mut s);
    let said = &asked.turns.last().unwrap().results[0].content;
    assert_eq!(said, "Approved. Done: New contact group ran.");

    // A rule naming the command: made at once.
    s.run("assistant.allow", &json!({"action": {"kind": "command", "id": "mail.editSubject"}, "accounts": ["sample"]})).unwrap();
    let c = running(&mut s, &[("mail.editSubject", json!({"key": story, "subject": "Storyboard on Thursday"}))]);
    assert_eq!(runs(&mut s, &c)[0].0, "done", "{}", chat(&mut s, &c));
    assert_eq!(message(&mut s, "INBOX", "Storyboard on Thursday").subject, "Storyboard on Thursday");
}

/// Commands that delete, report junk, or change an event or a contact are asked every time: no
/// rule may name them, nor one MailCraft's AI can't run.
#[test]
fn only_a_reversible_command_may_be_always_allowed() {
    let mut s = ready("run-command-allow");
    for id in ["mail.archiveOld", "mail.editSubject", "mail.markAllRead"] {
        s.run("assistant.allow", &json!({"action": {"kind": "command", "id": id}, "accounts": ["sample"]})).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    for id in ["notice.act", "mail.sweepPile", "event.move", "contactGroup.rename", "mail.archive", "compose.send", "assistant.allow", "no.such"] {
        let refused = s.run("assistant.allow", &json!({"action": {"kind": "command", "id": id}, "accounts": ["sample"]}));
        assert!(refused.is_err(), "{id}");
    }
    assert_eq!(s.prefs.ai.always.len(), 3);
}

/// The person's own commands, settings, those that ask with their params, those on the
/// window's selection, and one whose params don't name what it acts on (it would act on what
/// the window has open) are never run: each fails, said why, and nothing changes.
#[test]
fn run_command_refuses_what_isnt_its_to_run() {
    let mut s = ready("run-command-refused");
    let story = id_of(&mut s, STORYBOARD);
    s.run("list.select", &json!({"key": story})).unwrap();
    // The agents are read first, as the window's tick reads them: reading them the first time
    // notes in the settings that it was done, which is no command's doing.
    s.agents();
    let (stack, prefs) = (s.undo_given, serde_json::to_value(&s.prefs).unwrap());
    let refused = [
        ("assistant.allow", json!({"action": "moveMessages", "accounts": ["sample"]})),
        ("assistant.allowPause", json!({"on": true})),
        ("backup.now", json!({})),
        ("options.noAnswer", json!({"on": false})),
        ("mail.delete", json!({"permanent": true})),
        ("compose.send", json!({})),
        ("mail.archive", json!({})),
        ("mail.markRead", json!({})),
        ("mail.editSubject", json!({"subject": "Whatever is open"})),
        ("mail.markAllRead", json!({})),
        ("rules.save", json!({})),
    ];
    let c = running(&mut s, &refused);
    for (n, (state, why)) in runs(&mut s, &c).into_iter().enumerate() {
        assert_eq!(state, "failed", "{}: {why}", refused[n].0);
        assert!(!why.is_empty(), "{}", refused[n].0);
    }
    assert_eq!((s.undo_given, serde_json::to_value(&s.prefs).unwrap()), (stack, prefs), "nothing changed");
    assert_eq!(message(&mut s, "INBOX", STORYBOARD).subject, STORYBOARD);
}

/// An account whose mail may go only to models on this computer is never reached through a
/// command by one in the cloud: each command naming it, or one of its messages, fails, and
/// nothing of it goes with the failure.
#[test]
fn a_local_only_accounts_mail_never_reaches_a_cloud_model_through_a_command() {
    let mut s = sample_session("run-command-local-only");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let v = json!({"name": "Claude", "api": "anthropic", "url": "https://api.anthropic.com/v1", "model": "claude-opus-5-5", "key": "sk-secret-0123456789"});
    let cloud = s.run("ai.saveProfile", &v).unwrap()["id"].as_str().unwrap().to_string();
    s.run("ai.use", &json!({"task": "chat", "profile": cloud})).unwrap();
    s.take_jobs();
    let story = id_of(&mut s, STORYBOARD);
    let (stack, before) = (s.undo_given, message(&mut s, "INBOX", STORYBOARD));
    let c = running(
        &mut s,
        &[
            ("mail.editSubject", json!({"key": story, "subject": "Leaked?"})),
            ("mail.archiveOld", json!({"account": "sample"})),
            ("mail.markAllRead", json!({"account": "sample", "folder": "INBOX"})),
            ("notice.act", json!({"action": "read", "keys": [story]})),
            ("contactGroup.create", json!({"name": "Crew", "account": "sample"})),
        ],
    );
    let (q, asked) = question(&mut s);
    for r in &asked.turns.last().unwrap().results {
        assert!(r.error, "{}", r.content);
        assert!(!r.content.contains(STORYBOARD) && !r.content.contains("revised frames"), "{}", r.content);
    }
    assert!(runs(&mut s, &c).iter().all(|(state, _)| state == "failed"));
    assert_eq!((s.undo_given, message(&mut s, "INBOX", STORYBOARD)), (stack, before), "nothing changed");
    // Its list of commands holds nothing of the mail.
    calls(&mut s, q, "", &[("list_commands", json!({}))]);
    let (_, asked) = question(&mut s);
    let listed = &asked.turns.last().unwrap().results[0].content;
    assert!(listed.contains("mail.editSubject") && !listed.contains(STORYBOARD), "{listed}");
}

/// A meeting with others is never moved through a command: moved, its guests would be mailed an
/// update, and MailCraft's AI tells no one (its own event changes refuse the same). One of the
/// person's alone still may be.
#[test]
fn a_meeting_with_others_is_never_moved_through_a_command() {
    let mut s = ready("run-command-meeting");
    let made = |s: &mut Session, p: Value| s.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    let meeting = made(&mut s, json!({"summary": "Trailer review", "start": "2026-10-21T15:00", "attendees": "Zoe Park <zoe@studio.example>"}));
    let alone = made(&mut s, json!({"summary": "Colour grade", "start": "2026-10-21T10:00"}));
    s.take_jobs();
    let sent = |s: &Session| s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap().messages.len();
    let (before, start) = (sent(&s), s.find_event(&meeting).unwrap().1.event.start);
    let c = running(&mut s, &[("event.move", json!({"uid": meeting, "by": 3600})), ("event.move", json!({"uid": alone, "by": 3600}))]);
    let r = runs(&mut s, &c);
    assert_eq!(r[0].0, "failed", "{}", r[0].1);
    assert!(r[0].1.contains("meeting with others"), "{}", r[0].1);
    assert_eq!(r[1].0, "proposed", "{}", r[1].1);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert_eq!(s.find_event(&meeting).unwrap().1.event.start, start, "the meeting stays");
    assert_eq!(sent(&s), before, "no guest was mailed");
}

/// A command on a whole folder counts every message in it against Always allow's cap on a run
/// (500 messages): one past it is asked, though the rule covers it; one within it is made.
#[test]
fn a_command_on_a_whole_folder_counts_its_messages_against_the_cap() {
    let mut s = ready("run-command-folder-cap");
    for id in ["mail.markAllRead", "mail.archiveOld"] {
        s.run("assistant.allow", &json!({"action": {"kind": "command", "id": id}, "accounts": ["sample"]})).unwrap();
    }
    let c = running(&mut s, &[("mail.markAllRead", json!({"account": "sample", "folder": "Archive"}))]);
    assert_eq!(runs(&mut s, &c)[0].0, "done", "a small folder: {}", chat(&mut s, &c));
    questions(&mut s);
    if let Some(f) = s.accounts.iter_mut().find(|a| a.config.id == "sample").and_then(|a| a.folders.iter_mut().find(|f| f.path == "INBOX")) {
        f.total = 3_000;
    }
    let c =
        running(&mut s, &[("mail.markAllRead", json!({"account": "sample", "folder": "INBOX"})), ("mail.archiveOld", json!({"account": "sample"}))]);
    let r = runs(&mut s, &c);
    assert_eq!((r[0].0.as_str(), r[1].0.as_str()), ("proposed", "proposed"), "{}", chat(&mut s, &c));
    assert!(s.folder_state("sample", "INBOX").messages.iter().any(|m| !m.flags.seen), "the Inbox's unread mail stays unread");
}
