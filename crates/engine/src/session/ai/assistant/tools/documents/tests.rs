//! Documents as a source (fork issue 213), on temporary folders with made-up files: a folder's
//! files indexed only once the person turns it on, read again when they change, forgotten when
//! they're deleted; nothing read outside the folder, through a link or of MailCraft's own data;
//! the caps, and what they left out said; the index kept and read back as hostile; its records
//! on their way to the agents' store; and who alone turns indexing on. What the assistant's
//! tools give of them is `tests/tools.rs`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mailcraft_mime::pdf_fixtures;
use serde_json::json;

use super::book::{Book, Full, id_of};
use super::disk::{self, Looked, Read1};
use super::*;
use crate::Session;
use crate::tests::sample_session;

mod tools;

/// A sample session whose mail may go to a model on this computer, the one asked.
fn ready(name: &str) -> Session {
    let mut s = sample_session(name);
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let v = json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"});
    s.run("ai.saveProfile", &v).unwrap();
    s.take_jobs();
    s
}

/// An empty folder of the test's own, its path with links resolved (as the picker's is kept).
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mailcraft-documents-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(&dir).unwrap()
}

/// `dir` granted: its id.
fn grant(s: &mut Session, dir: &Path) -> String {
    let shown = s.run("ai.saveFolderAdd", &json!({"path": dir.to_string_lossy()})).unwrap();
    shown["folders"].as_array().unwrap().last().unwrap()["id"].as_str().unwrap().to_string()
}

/// `dir` granted with the files already in it indexed, and looked through: its id.
fn indexed(s: &mut Session, dir: &Path) -> String {
    let id = grant(s, dir);
    s.run("ai.saveFolderIndex", &json!({"folder": id, "on": true})).unwrap();
    s.documents_look_now();
    id
}

/// A page of a PDF that says `text`.
fn page(text: &str) -> String {
    format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET")
}

/// The documents indexed, by path, with their kind and what the index holds of their text.
fn held(s: &Session) -> Vec<(String, DocKind, String)> {
    let book = &s.ai.assistant.documents.book;
    let mut all: Vec<(String, DocKind, String)> = book.all().map(|d| (d.path.clone(), d.kind, book.text(&d.id).to_string())).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// The record's lines for indexing.
fn index_lines(s: &Session) -> Vec<crate::AiLogEntry> {
    s.ai.log.iter().filter(|(_, e)| e.purpose == INDEX_PURPOSE).map(|(_, e)| e.clone()).collect()
}

/// The files already in a folder granted are read only once the person turns that on for it:
/// then a PDF's, a Word file's and a text file's text is indexed, a scan and a picture listed
/// with none, each with the folder as its source; and the record keeps the folder's own name
/// and the bytes read, never a file's name, its path or what it says.
#[test]
fn a_folders_files_are_indexed_once_the_person_turns_it_on() {
    let mut s = ready("documents-existing");
    let dir = folder("existing");
    std::fs::create_dir_all(dir.join("2026/Statements")).unwrap();
    std::fs::write(dir.join("2026/Statements/quartz-ledger.pdf"), pdf_fixtures::text(&[&page("Quartz ledger 197299"), &page("Balance carried")]))
        .unwrap();
    std::fs::write(dir.join("notes.txt"), b"Bring the storyboard on Thursday").unwrap();
    std::fs::write(dir.join("scan.pdf"), pdf_fixtures::scan(2)).unwrap();
    std::fs::write(dir.join("photo.png"), [0x89, b'P', b'N', b'G']).unwrap();
    let id = grant(&mut s, &dir);
    s.documents_look_now();
    assert_eq!(s.documents_count(), 0, "granted for saving alone: nothing in it is read");
    assert!(index_lines(&s).is_empty());

    let shown = s.run("ai.saveFolderIndex", &json!({"folder": id, "on": true})).unwrap();
    assert_eq!(shown["folders"][0]["indexExisting"], true);
    s.documents_look_now();
    assert_eq!(
        held(&s),
        [
            ("2026/Statements/quartz-ledger.pdf".to_string(), DocKind::Pdf, "Quartz ledger 197299\n\nBalance carried".to_string()),
            ("notes.txt".to_string(), DocKind::Text, "Bring the storyboard on Thursday".to_string()),
            ("photo.png".to_string(), DocKind::Picture, String::new()),
            ("scan.pdf".to_string(), DocKind::Scan, String::new()),
        ]
    );
    let book = &s.ai.assistant.documents.book;
    let pdf = book.get(&id_of(&id, "2026/Statements/quartz-ledger.pdf")).unwrap();
    assert_eq!((pdf.source.as_str(), pdf.source_id.as_str(), pdf.pages, pdf.folder.as_str()), ("folder", "", Some(2), id.as_str()));
    assert!(pdf.size > 0 && pdf.date == pdf.modified && pdf.hash.len() == 32, "{pdf:?}");
    let status = s.documents_status(&id);
    assert_eq!((status.indexed, status.skipped(), status.indexing, status.failed.clone()), (4, 0, false, None), "{status:?}");

    let lines = index_lines(&s);
    assert_eq!(lines.len(), 1, "one line a look");
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!((lines[0].server.as_str(), lines[0].outcome.as_str()), (name.as_str(), "indexed"));
    assert!(lines[0].sent > 0);
    let record = serde_json::to_string(&lines).unwrap();
    for kept_out in ["quartz", "Statements", "storyboard", "notes.txt", &*dir.parent().unwrap().to_string_lossy()] {
        assert!(!record.contains(kept_out), "{kept_out} in the record: {record}");
    }

    // Turned off again: what MailCraft's AI didn't save there is forgotten.
    s.run("ai.saveFolderIndex", &json!({"folder": id, "on": false})).unwrap();
    assert_eq!(s.documents_count(), 0);
}

/// A file that changed is read again, one that's deleted is forgotten, and a new one is taken;
/// a folder that can't be reached forgets nothing.
#[test]
fn a_changed_file_is_read_again_and_a_deleted_one_forgotten() {
    let mut s = ready("documents-changed");
    let dir = folder("changed");
    std::fs::write(dir.join("plan.txt"), b"alpha budget").unwrap();
    std::fs::write(dir.join("keep.txt"), b"kept as it is").unwrap();
    let id = indexed(&mut s, &dir);
    assert_eq!(held(&s).iter().map(|d| d.2.as_str()).collect::<Vec<_>>(), ["kept as it is", "alpha budget"]);
    let first = s.ai.assistant.documents.book.get(&id_of(&id, "plan.txt")).unwrap().clone();

    std::fs::write(dir.join("plan.txt"), b"omega forecast, revised").unwrap();
    std::fs::write(dir.join("new.txt"), b"a late arrival").unwrap();
    s.documents_look_now();
    let again = s.ai.assistant.documents.book.get(&first.id).unwrap().clone();
    assert_eq!(s.ai.assistant.documents.book.text(&first.id), "omega forecast, revised");
    assert!(again.hash != first.hash && again.size != first.size, "read again: {again:?}");
    assert_eq!(s.documents_count(), 3);

    std::fs::remove_file(dir.join("plan.txt")).unwrap();
    s.documents_look_now();
    assert_eq!(held(&s).iter().map(|d| d.0.as_str()).collect::<Vec<_>>(), ["keep.txt", "new.txt"]);
    assert_eq!(s.documents_status(&id).indexed, 2);

    // The folder gone (a drive unplugged): what's known of it stays, and the look says why.
    let away = dir.with_extension("away");
    let _ = std::fs::remove_dir_all(&away);
    std::fs::rename(&dir, &away).unwrap();
    s.documents_look_now();
    assert_eq!(s.documents_count(), 2, "nothing forgotten while the folder can't be reached");
    assert!(s.documents_status(&id).failed.is_some());
    std::fs::rename(&away, &dir).unwrap();
    s.documents_look_now();
    assert_eq!((s.documents_count(), s.documents_status(&id).failed), (2, None));

    // The folder no longer granted: nothing of it is kept.
    s.run("ai.saveFolderRemove", &json!({"folder": id})).unwrap();
    assert_eq!(s.documents_count(), 0);
}

/// Nothing is read outside the folder granted: a link to a file or a folder elsewhere is counted
/// and never followed, hidden files are passed over, and MailCraft's own data inside a folder
/// granted is never read.
#[cfg(unix)]
#[test]
fn nothing_is_read_through_a_link_or_of_mailcrafts_own_data() {
    let mut s = ready("documents-links");
    let dir = folder("links");
    let outside = folder("links-outside");
    std::fs::write(outside.join("secret.txt"), b"outside the folder").unwrap();
    std::fs::write(dir.join("inside.txt"), b"inside the folder").unwrap();
    std::fs::write(dir.join(".hidden.txt"), b"hidden").unwrap();
    std::os::unix::fs::symlink(outside.join("secret.txt"), dir.join("linked.txt")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("linked-folder")).unwrap();
    let id = indexed(&mut s, &dir);
    assert_eq!(held(&s), [("inside.txt".to_string(), DocKind::Text, "inside the folder".to_string())]);
    assert_eq!(s.documents_status(&id).links, 2);

    // The same checks, one by one.
    let own = vec![dir.join("own")];
    std::fs::create_dir_all(dir.join("own")).unwrap();
    std::fs::write(dir.join("own/cache.txt"), b"MailCraft's own").unwrap();
    for refused in ["../links-outside/secret.txt", "/etc/hosts", "a/../inside.txt", "own/cache.txt", ""] {
        assert!(disk::read(&dir, refused, &own, 1 << 20).is_err(), "{refused}");
    }
    assert_eq!(disk::read(&dir, "linked.txt", &own, 1 << 20), Ok(Read1::Gone), "a link is no file");
    assert_eq!(disk::read(&dir, "linked-folder/secret.txt", &own, 1 << 20), Ok(Read1::Gone), "nothing through a linked folder");
    assert_eq!(disk::look(&dir, "linked.txt", &own), Ok(Looked::Gone));
    assert!(matches!(disk::read(&dir, "inside.txt", &own, 1 << 20), Ok(Read1::Is { data, .. }) if data == b"inside the folder"));
    assert!(matches!(disk::read(&dir, "inside.txt", &own, 4), Ok(Read1::TooBig(_))));
    // A file indexed, then replaced by a link: read again, it's gone, not read through.
    std::fs::remove_dir_all(dir.join("own")).unwrap();
    std::fs::remove_file(dir.join("inside.txt")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.txt"), dir.join("inside.txt")).unwrap();
    s.documents_look_now();
    assert_eq!(s.documents_count(), 0, "{:?}", held(&s));
    // The folder itself replaced by a link: nothing is listed.
    std::fs::remove_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(&outside, &dir).unwrap();
    assert!(disk::list(&dir, "", &[], 100).is_err());
    std::fs::remove_file(&dir).unwrap();
}

/// A file over the most read is listed by its name, unread, and counted; the index takes no
/// more than its most documents and its most text, saying which were left out.
#[test]
fn what_is_past_the_caps_is_left_out_and_said() {
    let mut s = ready("documents-caps");
    let dir = folder("caps");
    let big = std::fs::File::create(dir.join("huge.txt")).unwrap();
    big.set_len(u64::try_from(mailcraft_mime::FileCaps::INDEX.file_bytes).unwrap() + 1).unwrap();
    drop(big);
    std::fs::write(dir.join("small.txt"), b"small enough").unwrap();
    let id = indexed(&mut s, &dir);
    assert_eq!(
        held(&s),
        [("huge.txt".to_string(), DocKind::Unread, String::new()), ("small.txt".to_string(), DocKind::Text, "small enough".to_string())]
    );
    let status = s.documents_status(&id);
    assert_eq!((status.too_big, status.skipped()), (1, 1), "{status:?}");

    let doc = |n: usize| Document {
        id: id_of("f", &format!("{n}.txt")),
        folder: "f".into(),
        path: format!("{n}.txt"),
        kind: DocKind::Text,
        ..Document::default()
    };
    let mut book = Book::default();
    for n in 0..DOCUMENTS_MOST {
        assert_eq!(book.put(doc(n), String::new()), Ok(false));
    }
    assert_eq!(book.put(doc(DOCUMENTS_MOST), "one too many".into()), Err(Full::Documents));
    assert_eq!(book.put(doc(0), "one known already is taken again".into()), Ok(false));
    assert_eq!(book.len(), DOCUMENTS_MOST);

    let mut book = Book::default();
    let megabyte = "a".repeat(1 << 20);
    for n in 0..TEXT_BYTES_MOST >> 20 {
        assert_eq!(book.put(doc(n), megabyte.clone()), Ok(false), "{n}");
    }
    assert_eq!(book.put(doc(99), megabyte.clone()), Ok(true), "its text left out");
    let left = book.get(&doc(99).id).unwrap();
    assert_eq!((left.kind, left.cut, book.text(&left.id)), (DocKind::Unread, true, ""));
    // Room again once one is forgotten.
    assert!(book.forget(&doc(0).id).is_some());
    assert_eq!(book.put(doc(99), megabyte), Ok(false));
}

/// The index is kept with MailCraft's data and read back by the next run, its text with it; a
/// record that doesn't hold together (another's id, a path that leaves the folder) is left out,
/// and so is text of no record.
#[test]
fn the_index_is_kept_and_read_back_as_hostile() {
    let mut s = ready("documents-kept");
    let dir = folder("kept");
    std::fs::write(dir.join("ledger.pdf"), pdf_fixtures::text(&[&page("Quartz ledger")])).unwrap();
    let id = indexed(&mut s, &dir);
    s.take_jobs();
    let store = s.store.clone().unwrap();
    let prefs = s.prefs.clone();
    drop(s);
    let mut again = Session::open(Some(store), mailcraft_model::dates::Clock::new(crate::tests::NOW, 0));
    again.prefs = prefs;
    assert_eq!(again.documents_count(), 1);
    again.documents_texts();
    assert_eq!(held(&again), [("ledger.pdf".to_string(), DocKind::Pdf, "Quartz ledger".to_string())]);

    let good = Document { id: id_of(&id, "a.txt"), folder: id.clone(), path: "a.txt".into(), kind: DocKind::Text, ..Document::default() };
    let junk = vec![
        good.clone(),
        good.clone(),
        Document { id: "s0000000000".into(), ..good.clone() },
        Document { id: id_of(&id, "../a.txt"), path: "../a.txt".into(), ..good.clone() },
        Document { id: id_of(&id, "/etc/hosts"), path: "/etc/hosts".into(), ..good.clone() },
        Document { id: id_of("", "b.txt"), folder: String::new(), path: "b.txt".into(), ..good.clone() },
    ];
    let texts = BTreeMap::from([(good.id.clone(), "kept".to_string()), ("s1111111111".to_string(), "of no record".to_string())]);
    let book = Book::kept_from(junk, Some(texts));
    assert_eq!(book.all().map(|d| d.path.as_str()).collect::<Vec<_>>(), ["a.txt"]);
    assert_eq!((book.text(&good.id), book.text("s1111111111")), ("kept", ""));
    // Text that didn't come back: read again at the next look, not taken as read whole.
    let book = Book::kept_from(vec![good.clone()], Some(BTreeMap::new()));
    assert_eq!(book.get(&good.id).map(|d| (d.cut, d.indexed)), Some((true, 0)));
    assert!(book.stale(&good.id, good.size, good.modified));
}

/// The documents' records go to the agents' store a batch at a time: everything it kept let go
/// first, then each record, never its text; then each change as it's made; a batch the store
/// couldn't take is sent again.
#[test]
fn the_records_follow_to_the_agents_store() {
    let mut s = ready("documents-mirror");
    let dir = folder("mirror");
    std::fs::write(dir.join("a.txt"), b"first words").unwrap();
    let id = indexed(&mut s, &dir);
    let batch = s.documents_take().expect("a whole copy");
    assert_eq!(batch.first(), Some(&DocWrite::Reset));
    let DocWrite::Put { document } = &batch[1] else { panic!("{batch:?}") };
    assert_eq!((document.path.as_str(), document.folder.as_str(), document.source.as_str()), ("a.txt", id.as_str(), "folder"));
    assert!(!serde_json::to_string(&batch).unwrap().contains("first words"), "never its text");
    assert_eq!(s.documents_take(), None, "one batch at a time");
    s.documents_stored(Ok(()));
    assert_eq!(s.documents_take(), None, "nothing changed");

    std::fs::remove_file(dir.join("a.txt")).unwrap();
    std::fs::write(dir.join("b.txt"), b"second words").unwrap();
    s.documents_look_now();
    let batch = s.documents_take().expect("the changes");
    assert!(batch.contains(&DocWrite::Drop { id: id_of(&id, "a.txt") }), "{batch:?}");
    assert!(batch.iter().any(|w| matches!(w, DocWrite::Put { document } if document.path == "b.txt")), "{batch:?}");
    s.documents_stored(Err(DocsNotKept::Unavailable("away".into())));
    assert_eq!(s.documents_take(), None, "waits before it's sent again");
    s.clock.now += 60;
    assert_eq!(s.documents_take(), Some(batch), "sent again, as it was");
}

/// Having the files already in a folder indexed is the person's alone; an agent may ask for the
/// folders to be looked through again, which reads nothing new.
#[test]
fn only_the_person_turns_on_indexing() {
    let mut s = ready("documents-person");
    assert!(crate::agents::PERSON_ONLY.contains(&"ai.saveFolderIndex"));
    assert!(s.agent_command("ai.saveFolderIndex").unwrap_err().contains("Only the person"));
    assert!(s.agent_command("ai.saveFolderLook").is_ok());
    let dir = folder("person");
    let id = grant(&mut s, &dir);
    assert!(!s.prefs.ai.save_folders[0].index_existing, "off until turned on");
    for junk in [json!({}), json!({"folder": id}), json!({"folder": id, "on": "yes"}), json!({"folder": "nope", "on": true})] {
        assert!(s.run("ai.saveFolderIndex", &junk).is_err(), "{junk}");
    }
    // Kept with the folder, and off for one kept before there was such a switch.
    s.run("ai.saveFolderIndex", &json!({"folder": id, "on": true})).unwrap();
    let kept = serde_json::to_value(&s.prefs.ai.save_folders).unwrap();
    assert_eq!(kept[0]["indexExisting"], true);
    let old: Vec<crate::SaveFolder> = serde_json::from_value(json!([{"id": id, "path": dir.to_string_lossy()}])).unwrap();
    assert!(!old[0].index_existing);
}
