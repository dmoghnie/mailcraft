//! Undo's records kept as JSON and read back, and the changes MailCraft's AI makes that Undo
//! puts back: a task added, a task changed, a draft filed.

use mailcraft_model::organize::{Condition, Rule};
use serde_json::json;

use super::*;
use crate::tests::sample_session;

fn key(uid: u32) -> MessageKey {
    MessageKey { account: "work".into(), folder: "INBOX".into(), validity: 7, uid }
}

/// One of every kind of record.
fn every_record() -> Vec<Undo> {
    let rule = Rule {
        name: "News".into(),
        enabled: true,
        account: None,
        filter: Condition::all(vec![Condition::Bulk]),
        actions: Vec::new(),
        stop: false,
        sent: false,
    };
    let ops = vec![("work".to_string(), vec![Op::SetFlag { keys: vec![key(1)], flag: mailcraft_model::Flag::Seen, on: false }])];
    let task = mailcraft_model::pim::Task { uid: "t1".into(), title: "Call the print shop".into(), ..Default::default() };
    vec![
        Undo::Move { moves: vec![("work".into(), "Archive".into(), vec![("<a@studio.example>".into(), "INBOX".into())])] },
        Undo::Ops { ops: ops.clone() },
        Undo::FollowUp { ops, days: vec![FollowUpWas { id: "f1".into(), due: Some(3), done: None, reminder: Some(5) }] },
        Undo::Folder { account: "work".into(), from: "Deleted Items/Old".into(), to: "Old".into() },
        Undo::Subject { key: key(2), subject: "Proofs".into() },
        Undo::EventMove { uid: "e1".into(), by: 3600, occurrence: Some(9), edge: Some(crate::session::pim::Edge::End) },
        Undo::EventCalendar { account: "work".into(), uid: "e1".into(), calendar: "Home".into() },
        Undo::Rule { at: 2, was: Box::new(rule.clone()), now: Some(Box::new(Rule { enabled: false, ..rule })) },
        Undo::Deal {
            writes: vec![crate::hub::HubWrite::Follow { deal: "d1".into(), from: "a".into(), to: "b".into(), message_id: "<m@x>".into() }],
            restores: 1,
        },
        Undo::IgnoredWords { words: ["colour".to_string()].into_iter().collect() },
        Undo::ContactGroup { account: "work".into(), uid: "g1".into(), was: Some(Box::default()) },
        Undo::TaskMade { account: "work".into(), uid: "t1".into(), left: Box::new(task.clone()) },
        Undo::TaskWas {
            account: "work".into(),
            uid: "t1".into(),
            was: Box::new(task.clone()),
            left: Box::new(mailcraft_model::pim::Task { title: "Call the printers".into(), ..task }),
            copy: Some("t2".into()),
        },
        Undo::DraftSaved { account: "work".into(), message_id: "<d@studio.example>".into(), at: 100 },
    ]
}

#[test]
fn every_record_is_kept_as_json_and_read_back() {
    let records = every_record();
    for u in &records {
        let v = serde_json::to_value(u).unwrap();
        let back: Undo = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"));
        assert_eq!(&back, u);
    }
    let kinds: std::collections::BTreeSet<String> =
        records.iter().map(|u| serde_json::to_value(u).unwrap()["undo"].as_str().unwrap().to_string()).collect();
    assert_eq!(kinds.len(), records.len(), "each kind its own name: {kinds:?}");
    let draft = serde_json::to_value(Undo::DraftSaved { account: "work".into(), message_id: "<d@x>".into(), at: 1 }).unwrap();
    assert_eq!(draft, json!({"undo": "draftSaved", "account": "work", "messageId": "<d@x>", "at": 1}));
    let left = Box::new(mailcraft_model::pim::Task { uid: "t1".into(), title: "Call".into(), ..Default::default() });
    let made = serde_json::to_value(Undo::TaskMade { account: "work".into(), uid: "t1".into(), left }).unwrap();
    assert_eq!(made["undo"], json!("taskMade"));
    assert_eq!((made["uid"].as_str(), made["left"]["title"].as_str()), (Some("t1"), Some("Call")));
    // A record another version wrote, of a kind this one hasn't, isn't read as anything.
    assert!(serde_json::from_value::<Undo>(json!({"undo": "eventMade", "uid": "e1"})).is_err());
}

/// The sample's task `title` names, as kept.
fn task(s: &Session, title: &str) -> Option<mailcraft_model::pim::Task> {
    s.tasks(title).first().map(|t| t.task.clone())
}

#[test]
fn a_task_added_is_taken_away_again() {
    let mut s = sample_session("undo-task-made");
    let t = mailcraft_model::pim::Task { title: "Call the print shop".into(), ..Default::default() };
    let uid = s.create_task(Some("sample"), t).unwrap()["uid"].as_str().unwrap().to_string();
    let left = Box::new(task(&s, "print shop").unwrap());
    s.remember(Undo::TaskMade { account: "sample".into(), uid: uid.clone(), left: left.clone() });
    assert_eq!(s.run("edit.undo", &json!({})).unwrap(), json!({"undone": "task", "uid": uid}));
    assert!(task(&s, "print shop").is_none());
    // Gone already: said, and nothing else is deleted.
    s.remember(Undo::TaskMade { account: "sample".into(), uid, left });
    let why = s.run("edit.undo", &json!({})).unwrap_err();
    assert_eq!(why, CmdError::Failed("the task isn't in the tasks any more, so it can't be taken away".into()));
}

#[test]
fn a_repeating_task_marked_done_is_put_back_without_its_done_copy() {
    let mut s = sample_session("undo-task-was");
    let was = task(&s, "edit drives").unwrap();
    let uid = was.uid.clone();
    s.update_task(Some("sample"), &uid, |t| t.title = "Back up the drives".into()).unwrap();
    let marked = s.complete_task(Some("sample"), &uid, true).unwrap();
    let copy = marked["done"].as_str().expect("a done copy of this time").to_string();
    assert!(s.find_task_in(Some("sample"), &copy).is_some());
    let left = Box::new(s.find_task_in(Some("sample"), &uid).unwrap().task);
    s.remember(Undo::TaskWas { account: "sample".into(), uid: uid.clone(), was: Box::new(was.clone()), left, copy: Some(copy.clone()) });
    s.run("edit.undo", &json!({})).unwrap();
    let now = s.find_task_in(Some("sample"), &uid).unwrap().task;
    assert_eq!((now.title.as_str(), now.due, now.is_done(), &now.rrule), (was.title.as_str(), was.due, false, &was.rrule));
    assert!(s.find_task_in(Some("sample"), &copy).is_none(), "the done copy went");
}

/// The person's own edits to a task aren't on Undo's list: a task edited since the change was
/// made is left as it is, but what a sync writes again of it beside (when it was changed, what
/// the server's copy said) doesn't count as an edit.
#[test]
fn a_task_edited_since_is_left_as_it_is() {
    let mut s = sample_session("undo-task-edited");
    let was = task(&s, "edit drives").unwrap();
    let uid = was.uid.clone();
    s.update_task(Some("sample"), &uid, |t| t.title = "Back up the drives".into()).unwrap();
    let left = Box::new(s.find_task_in(Some("sample"), &uid).unwrap().task);
    let changed = Undo::TaskWas { account: "sample".into(), uid: uid.clone(), was: Box::new(was.clone()), left: left.clone(), copy: None };
    let made = Undo::TaskMade { account: "sample".into(), uid: uid.clone(), left };
    s.update_task(Some("sample"), &uid, |t| t.notes = "The blue drive first".into()).unwrap();
    for u in [changed.clone(), made] {
        let (done, again) = s.undo_apply(u);
        assert_eq!(done.unwrap_err(), CmdError::Failed("the task was changed since, so it's left as it is".into()));
        assert!(again.is_none());
        assert_eq!(task(&s, "drives").unwrap().notes, "The blue drive first", "the person's edit kept");
    }
    // As the change left it again, but written anew by a sync: put back.
    s.update_task(Some("sample"), &uid, |t| t.notes = was.notes.clone()).unwrap();
    s.clock.now += 60;
    let synced = mailcraft_model::pim::Task { source: Some(Box::default()), ..task(&s, "drives").unwrap() };
    s.update_task(Some("sample"), &uid, |t| *t = synced).unwrap();
    s.undo_apply(changed).0.unwrap();
    assert_eq!(task(&s, "edit drives").unwrap().title, was.title);
}

/// A message filed in the sample's Drafts as MailCraft's AI files one, nothing left open: it,
/// and its Message-ID.
fn filed(s: &mut Session) -> (crate::Compose, String) {
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "zoe@studio.example", "subject": "Proofs by Friday"})).unwrap();
    let c = s.compose.take().unwrap();
    let mid = s.file_draft(&c).unwrap();
    (c, mid)
}

/// The sample's Drafts folder, and the drafts in it with Message-ID `mid`.
fn drafts_with(s: &mut Session, mid: &str) -> usize {
    let drafts = s.account("sample").and_then(|a| a.folder(FolderRole::Drafts)).unwrap().path.clone();
    s.folder_state("sample", &drafts).messages.iter().filter(|m| m.message_id == mid).count()
}

#[test]
fn a_draft_filed_is_deleted_again_while_it_is_as_it_was_filed() {
    let mut s = sample_session("undo-draft");
    let (_, mid) = filed(&mut s);
    assert!(!mid.is_empty());
    assert_eq!(drafts_with(&mut s, &mid), 1);
    let at = s.clock.now;
    s.remember(Undo::DraftSaved { account: "sample".into(), message_id: mid.clone(), at });
    assert_eq!(s.run("edit.undo", &json!({})).unwrap(), json!({"undone": "draft", "messageId": mid}));
    assert_eq!(drafts_with(&mut s, &mid), 0);
    // Gone since (saved again under another Message-ID, or deleted): left as it is, not tried again.
    s.remember(Undo::DraftSaved { account: "sample".into(), message_id: mid.clone(), at });
    let why = s.run("edit.undo", &json!({})).unwrap_err();
    assert_eq!(why, CmdError::Failed("the draft isn't in Drafts as it was saved any more, so it's left as it is".into()));
    assert!(s.undo.is_empty(), "not kept to be tried again");
}

#[test]
fn a_draft_open_again_is_left_as_it_is() {
    let mut s = sample_session("undo-draft-open");
    let (c, mid) = filed(&mut s);
    s.compose = Some(crate::Compose { draft_id: mid.clone(), ..c });
    let (done, again) = s.undo_apply(Undo::DraftSaved { account: "sample".into(), message_id: mid.clone(), at: s.clock.now });
    assert_eq!(done.unwrap_err(), CmdError::Failed("the draft is open, so it's left as it is".into()));
    assert!(again.is_none());
    assert_eq!(drafts_with(&mut s, &mid), 1, "still there");
}

#[test]
fn a_server_draft_not_listed_yet_is_tried_again() {
    let mut s = Session::open(None, mailcraft_model::dates::Clock::new(1_791_979_200, 0));
    let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let drafts =
        mailcraft_model::Folder { account: id.clone(), path: "Drafts".into(), role: FolderRole::Drafts, selectable: true, ..Default::default() };
    s.apply(mailcraft_model::Event::Folders { account: id.clone(), folders: vec![drafts] });
    let u = Undo::DraftSaved { account: id.clone(), message_id: "<d@studio.example>".into(), at: s.clock.now };
    let (done, again) = s.undo_apply(u.clone());
    assert_eq!(done.unwrap_err(), CmdError::Failed("the draft is still being saved; try Undo again in a moment".into()));
    assert_eq!(again, Some(u.clone()), "kept to be tried again");
    // Through Undo: kept on the list, as a move still on its way is.
    s.remember(u.clone());
    assert!(s.run("edit.undo", &json!({})).is_err());
    assert_eq!(s.undo, vec![u.clone()]);
    // Long after: gone for good.
    let old = Undo::DraftSaved { account: id, message_id: "<d@studio.example>".into(), at: s.clock.now - 600 };
    let (_, again) = s.undo_apply(old);
    assert!(again.is_none());
}
