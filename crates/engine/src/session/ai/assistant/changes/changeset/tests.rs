//! Records read back from a chat: only those its changes leave, putting back nothing that lasts.

use mailcraft_model::{Flag, MessageKey, Op};

use super::*;

fn key() -> MessageKey {
    MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: 1, uid: 7 }
}

#[test]
fn a_record_that_would_delete_or_is_not_a_chats_is_never_obeyed() {
    let flag = Op::SetFlag { keys: vec![key()], flag: Flag::Flagged, on: false };
    assert!(kept_safe(&Undo::Ops { ops: vec![("sample".into(), vec![flag.clone()])] }));
    let expunge = Op::Expunge { keys: vec![key()] };
    assert!(!kept_safe(&Undo::Ops { ops: vec![("sample".into(), vec![flag, expunge])] }), "deletes for good");
    let marked_deleted = Op::SetFlag { keys: vec![key()], flag: Flag::Deleted, on: true };
    assert!(!kept_safe(&Undo::Ops { ops: vec![("sample".into(), vec![marked_deleted])] }), "goes at the next expunge");
    let answered = Op::SetFlag { keys: vec![key()], flag: Flag::Answered, on: false };
    assert!(!kept_safe(&Undo::FollowUp { ops: vec![("sample".into(), vec![answered])], days: Vec::new() }), "no chat change leaves it");
    let empty = Op::EmptyFolder { path: "INBOX".into() };
    assert!(!kept_safe(&Undo::FollowUp { ops: vec![("sample".into(), vec![empty])], days: Vec::new() }));
    assert!(!kept_safe(&Undo::Folder { account: "sample".into(), from: "Trash/Old".into(), to: "Old".into() }), "not a chat's");
    assert!(!kept_safe(&Undo::IgnoredWords { words: ["colour".to_string()].into() }), "a setting");
    assert!(kept_safe(&Undo::DraftSaved { account: "sample".into(), message_id: "<a@studio.example>".into(), at: 0 }));
}
