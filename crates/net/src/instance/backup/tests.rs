//! Asking the running window for a backup, against a fake window's socket: what it's sent, each
//! answer it may give, one that never comes, and answers too long, too many or out of turn.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;

use mailcraft_model::job::BackupNote;

use super::super::{UnixListener, socket_name};
use super::*;

const KEY: &str = "this-runs-key";

/// A test's socket and its key beside it, in a folder of its own, kept short (a socket's whole
/// path fits its address: 104 bytes on macOS).
fn socket(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mcb-{:x}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(socket_name(Path::new("/data"), ""));
    std::fs::write(path.with_extension("key"), KEY).unwrap();
    path
}

fn into() -> BackupAsk {
    BackupAsk::Into { folder: "/Volumes/Backups".into(), keep: Some(3) }
}

/// A fake window's socket at `path`: it reads one request, hands it to `answer` with the
/// stream, and gives back the request.
fn window(path: &Path, answer: impl FnOnce(&UnixStream) + Send + 'static) -> std::thread::JoinHandle<serde_json::Value> {
    let listener = UnixListener::bind(path).unwrap();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        answer(&stream);
        serde_json::from_str(&line).unwrap()
    })
}

fn say(stream: &UnixStream, answers: &[Answer]) {
    for a in answers {
        (&*stream).write_all(answer_line(a).as_bytes()).unwrap();
    }
}

fn quick() -> Waits {
    Waits { first: Duration::from_millis(300), idle: Duration::from_millis(300) }
}

/// The round trip: the key and the ask go over, `"begun"` is heard, `"making"` is waited
/// through, and the report comes back as it was.
#[test]
fn a_backup_asked_of_the_window_comes_back_with_its_report() {
    let path = socket("made");
    let report = BackupReport {
        path: Some("/Volumes/Backups/MailCraft backup 2026-12-14 0900".into()),
        files: 12,
        bytes: 3 << 30,
        notes: vec![BackupNote::KeptElsewhere("archive.mailcraft".into())],
        skipped: 1,
        pruned: vec!["/Volumes/Backups/MailCraft backup 2026-12-01 0300".into()],
        ..BackupReport::default()
    };
    let sent = report.clone();
    let fake = window(&path, move |s| say(s, &[Answer::Begun, Answer::Making, Answer::Making, Answer::Ended(Box::new(sent))]));
    let mut begun = 0;
    assert_eq!(ask_at(&path, &into(), quick(), &mut || begun += 1), Asked::Ended(report));
    assert_eq!(begun, 1);
    let request = fake.join().unwrap();
    assert_eq!(request["key"], KEY);
    assert_eq!(ask_in(&request), Some(into()));
}

/// Nothing begun, said each way: no window, the ask not taken in time, a window too old to
/// know the request (it closes), one that never answers, and one that refuses.
#[test]
fn nothing_begun_is_told_apart_from_a_refusal() {
    let path = socket("none");
    assert_eq!(ask_at(&path, &into(), quick(), &mut || {}), Asked::NotRunning, "no socket");
    drop(UnixListener::bind(&path).unwrap());
    assert_eq!(ask_at(&path, &into(), quick(), &mut || {}), Asked::NotRunning, "a socket nobody listens on");
    let _ = std::fs::remove_file(&path);

    let fake = window(&path, |s| say(s, &[Answer::NotTaken]));
    assert!(matches!(ask_at(&path, &into(), quick(), &mut || panic!("not begun")), Asked::NotTaken(_)));
    fake.join().unwrap();
    let _ = std::fs::remove_file(&path);

    let fake = window(&path, |_| {});
    assert!(matches!(ask_at(&path, &into(), quick(), &mut || panic!("not begun")), Asked::NotTaken(_)), "closed unanswered");
    fake.join().unwrap();
    let _ = std::fs::remove_file(&path);

    let (stop, wait) = std::sync::mpsc::channel::<()>();
    let fake = window(&path, move |_| {
        let _ = wait.recv();
    });
    let started = Instant::now();
    assert!(matches!(ask_at(&path, &into(), quick(), &mut || panic!("not begun")), Asked::NotTaken(_)), "silent");
    assert!(started.elapsed() >= Duration::from_millis(300), "waited its time");
    stop.send(()).unwrap();
    fake.join().unwrap();
    let _ = std::fs::remove_file(&path);

    let fake = window(&path, |s| say(s, &[Answer::Refused("a backup is being made already".into())]));
    assert_eq!(ask_at(&path, &into(), quick(), &mut || panic!("not begun")), Asked::Refused("a backup is being made already".into()));
    fake.join().unwrap();
}

/// Begun, then silent past its time, or closed, or out of turn: lost, never taken for nothing
/// begun (the window may still be making it).
#[test]
fn a_window_that_stops_answering_after_it_began_is_lost() {
    let path = socket("lost");
    let (stop, wait) = std::sync::mpsc::channel::<()>();
    let fake = window(&path, move |s| {
        say(s, &[Answer::Begun]);
        let _ = wait.recv();
    });
    assert!(matches!(ask_at(&path, &into(), quick(), &mut || {}), Asked::Lost(_)), "silent");
    stop.send(()).unwrap();
    fake.join().unwrap();
    let _ = std::fs::remove_file(&path);

    let fake = window(&path, |s| say(s, &[Answer::Begun, Answer::Making]));
    assert!(matches!(ask_at(&path, &into(), quick(), &mut || {}), Asked::Lost(_)), "closed");
    fake.join().unwrap();
    let _ = std::fs::remove_file(&path);

    let fake = window(&path, |s| say(s, &[Answer::Begun, Answer::NotTaken]));
    assert!(matches!(ask_at(&path, &into(), quick(), &mut || {}), Asked::Lost(_)), "not taken once begun");
    fake.join().unwrap();
    let _ = std::fs::remove_file(&path);

    let fake = window(&path, |s| say(s, &[Answer::Ended(Box::default())]));
    assert!(matches!(ask_at(&path, &into(), quick(), &mut || panic!("not said to begin")), Asked::Lost(_)), "ended before begun");
    fake.join().unwrap();
}

/// A line past [`MAX_ANSWER`] is never read whole; a report's lists and texts come back capped.
#[test]
fn answers_too_long_are_refused_and_reports_are_capped() {
    let path = socket("long");
    let fake = window(&path, |s| {
        say(s, &[Answer::Begun]);
        let long = format!("{{\"refused\":\"{}\"}}\n", "x".repeat(usize::try_from(MAX_ANSWER).unwrap()));
        let _ = (&*s).write_all(long.as_bytes());
    });
    assert!(matches!(ask_at(&path, &into(), quick(), &mut || {}), Asked::Lost(_)));
    fake.join().unwrap();

    let many = BackupReport {
        path: Some(format!("/{}", "é".repeat(5000))),
        notes: (0..500).map(|n| BackupNote::KeptElsewhere(format!("{n}.mailcraft"))).collect(),
        pruned: (0..500).map(|n| format!("/b/{n}")).collect(),
        left: vec!["l".repeat(9000)],
        error: Some(BackupFailure::Other { error: "e".repeat(9000) }),
        ..BackupReport::default()
    };
    let Some(Answer::Ended(r)) = parse_answer(&answer_line(&Answer::Ended(Box::new(many)))) else { panic!("an answer") };
    assert!(r.path.as_ref().is_some_and(|p| p.len() <= MAX_TEXT && p.ends_with('é')), "cut at a character's end");
    assert_eq!((r.notes.len(), r.pruned.len()), (MAX_LISTED, MAX_LISTED));
    assert_eq!(r.left[0].len(), MAX_TEXT);
    assert!(matches!(&r.error, Some(BackupFailure::Other { error }) if error.len() == MAX_TEXT));
    assert!(within_caps(&Answer::Ended(r)));
    for junk in ["", "\n", "{}", "\"begun\" \"making\"", "{\"ended\": 5}", "[1,2]", "\"other\""] {
        assert_eq!(parse_answer(junk), None, "{junk}");
    }
}

/// An ask names a full path, and nothing else is one.
#[test]
fn only_an_ask_with_a_full_path_is_one() {
    let request = |backup: serde_json::Value| serde_json::json!({"key": KEY, "backup": backup});
    assert_eq!(
        ask_in(&request(serde_json::json!({"ask": "newFolder", "folder": "/b/today"}))),
        Some(BackupAsk::NewFolder { folder: "/b/today".into() })
    );
    assert_eq!(ask_in(&request(serde_json::json!({"ask": "into", "folder": "/b"}))), Some(BackupAsk::Into { folder: "/b".into(), keep: None }));
    // `--password-stdin`'s: the backup asked for, with the password it's locked with.
    let locked = |backup: serde_json::Value| serde_json::json!({"ask": "locked", "backup": backup, "password": "studio pass"});
    let plain = serde_json::json!({"ask": "into", "folder": "/b"});
    assert!(matches!(
        ask_in(&request(locked(plain.clone()))),
        Some(BackupAsk::Locked { backup, password }) if *backup == BackupAsk::Into { folder: "/b".into(), keep: None } && password.0 == "studio pass"
    ));
    for bad in [
        locked(serde_json::json!({"ask": "into", "folder": "b"})),
        locked(locked(plain.clone())),
        serde_json::json!({"ask": "locked", "backup": plain}),
    ] {
        assert_eq!(ask_in(&request(bad.clone())), None, "{bad}");
    }
    for bad in [
        serde_json::json!({"ask": "into", "folder": "Backups"}),
        serde_json::json!({"ask": "into", "folder": format!("/{}", "x".repeat(MAX_TEXT))}),
        serde_json::json!({"ask": "into", "folder": "/b", "keep": -1}),
        serde_json::json!({"ask": "restore", "folder": "/b"}),
        serde_json::json!({"folder": "/b"}),
        serde_json::json!("/b"),
    ] {
        assert_eq!(ask_in(&request(bad.clone())), None, "{bad}");
    }
    assert_eq!(ask_in(&serde_json::json!({"key": KEY, "open": []})), None, "a launch's request");
    assert!(fuzz_answer(request_line(KEY, &into()).as_bytes()));
    assert!(fuzz_answer(answer_line(&Answer::Ended(Box::default())).as_bytes()));
}
