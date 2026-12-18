//! Messages indexed without their files' text ([`FILES_READ`]: by an index from before files
//! were read, or a data file's import) are read again: those with files and a source kept, once,
//! never taken for a move.

use mailcraft_model::Summary;

use super::maint::{carry_out, mail, plan_of, summary};
use super::*;

/// A doc as one written before files were read, or by an import: no [`FILES_READ`].
fn unread(t: &str, files: u32) -> IndexDoc {
    IndexDoc { files_read: false, ..text(t, &[], files) }
}

#[test]
fn the_flag_is_kept_with_the_doc() {
    assert_eq!(doc_bits(&text("x", &[], 1), false) & FILES_READ, FILES_READ);
    assert_eq!(doc_bits(&unread("x", 1), false) & FILES_READ, 0);
    let s = Store::memory();
    let mut w = Writer::open(&s, "a1").unwrap();
    w.add(&mk("INBOX", 1), 1, 1, &text("read", &[], 1)).unwrap();
    w.add(&mk("INBOX", 2), 2, 1, &unread("not read", 1)).unwrap();
    w.flush(&s).unwrap();
    drop(w);
    let w = Writer::open(&s, "a1").unwrap();
    let docs = w.docs_by_folder();
    let read = |uid: u32| docs["INBOX"][&uid].files_read;
    assert_eq!((read(1), read(2)), (true, false), "read back from the doc table");
}

/// Of the messages indexed without their files read, those with files and a source kept are
/// read again, after the new mail, newest first; then not again.
#[test]
fn messages_with_files_are_read_again_once() {
    let s = Store::memory();
    let with = |uid: u32, files: bool| Summary { has_attachments: files, ..summary("INBOX", uid, &format!("{uid}@x"), 10, i64::from(uid)) };
    let inbox = vec![with(6, false), with(5, true), with(4, true), with(3, false), with(2, true), with(1, true)];
    mail(&s, &[("INBOX", inbox)], &[("INBOX", 1), ("INBOX", 3), ("INBOX", 4), ("INBOX", 5), ("INBOX", 6)]);
    let mut w = Writer::open(&s, "a1").unwrap();
    // 5 and 4 carry files and weren't read for them; 3 has none; 2 has no source kept; 1 was.
    w.add(&mk("INBOX", 5), msgid_hash("5@x"), 10, &unread("five", 1)).unwrap();
    w.add(&mk("INBOX", 4), msgid_hash("4@x"), 10, &unread("four", 1)).unwrap();
    w.add(&mk("INBOX", 3), msgid_hash("3@x"), 10, &unread("three", 0)).unwrap();
    w.add_no_source(&mk("INBOX", 2), msgid_hash("2@x"), 10).unwrap();
    w.add(&mk("INBOX", 1), msgid_hash("1@x"), 10, &text("one", &[], 1)).unwrap();
    w.flush(&s).unwrap();
    let reads = s.reads();
    let plan = plan_of(&s, &w);
    assert_eq!(s.reads(), reads, "no message read to plan");
    assert_eq!(plan.add.iter().map(|m| m.key.uid).collect::<Vec<_>>(), [6, 5, 4], "the new one first");
    assert!(plan.remove.is_empty() && plan.retarget.is_empty(), "{plan:?}");
    carry_out(&s, &mut w, &plan);
    let mut r = Reader::open(&s, "a1").unwrap().unwrap();
    assert!(found(&mut r, &s, Field::Body, "five").is_empty() && found(&mut r, &s, Field::Body, "four").is_empty(), "their docs replaced");
    assert_eq!((found(&mut r, &s, Field::Body, "three").len(), found(&mut r, &s, Field::Body, "text").len()), (1, 3));
    drop(r);
    // Read with its files now: passed over, though its folder is looked at again.
    s.write_body(&mk("INBOX", 2), b"Subject: two\r\n\r\nbody\r\n").unwrap();
    let again = plan_of(&s, &w);
    assert_eq!(again.add.iter().map(|m| m.key.uid).collect::<Vec<_>>(), [2], "its source kept since");
}
