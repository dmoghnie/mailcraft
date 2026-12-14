//! A backup asked for over the socket, with a fake window: the whole round trip with
//! `mailcraft-cli`'s own side, a refusal, an ask the window never takes (withdrawn, and never
//! begun after), a second asker, and the words said while it's made.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use mailcraft_engine::model::job::BackupNote;
use mailcraft_net::instance::backup::{Asked, Waits, ask_at, parse_answer, request_line};
use mailcraft_net::instance::{UnixListener, socket_name};

use super::super::{Claim, Handed, claim_at};
use super::*;

/// A window's backups, made up: `begin` refused with `refuse`, else the backup is being made
/// until the test ends it.
#[derive(Default)]
struct Fake {
    refuse: Option<String>,
    begun: Vec<BackupAsk>,
    running: Option<Mark>,
    last: Option<BackupReport>,
}

impl Backups for Fake {
    fn begin(&mut self, ask: &BackupAsk) -> Result<(), String> {
        if let Some(why) = &self.refuse {
            return Err(why.clone());
        }
        self.begun.push(ask.clone());
        self.running =
            Some(Mark { folder: "/Volumes/Backups".into(), name: "MailCraft backup 2026-12-14 0900".into(), new_folder: false, scheduled: false });
        Ok(())
    }

    fn running(&self) -> Option<Mark> {
        self.running.clone()
    }

    fn last(&self) -> Option<BackupReport> {
        self.last.clone()
    }
}

/// A test's socket, in a folder of its own, kept short.
fn socket(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mca-{:x}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(socket_name(Path::new("/data"), ""))
}

fn ask() -> BackupAsk {
    BackupAsk::Into { folder: "/Volumes/Backups".into(), keep: Some(3) }
}

fn waits() -> Waits {
    Waits { first: Duration::from_secs(20), idle: Duration::from_secs(20) }
}

/// Follow the window's frames, `frame` each, until `done` says so (or ten seconds).
fn frames(server: &Server, fake: &mut Fake, mut frame: impl FnMut(&mut Fake), done: impl Fn() -> bool) {
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !done() && std::time::Instant::now() < until {
        server.follow_backups(fake);
        frame(fake);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `mailcraft-cli`'s side asks the first MailCraft on the data folder; its window begins the
/// backup on a frame, and as it ends the report goes back whole.
#[test]
fn a_backup_asked_over_the_socket_is_made_by_the_window_and_reported() {
    let path = socket("round");
    let Claim::Primary(server) = claim_at(&path, &Handed::default(), false) else { panic!("the first launch listens") };
    let report = BackupReport {
        path: Some("/Volumes/Backups/MailCraft backup 2026-12-14 0900".into()),
        files: 12,
        bytes: 3 << 30,
        notes: vec![BackupNote::KeptElsewhere("archive.mailcraft".into())],
        ..BackupReport::default()
    };
    let asker = {
        let path = path.clone();
        std::thread::spawn(move || ask_at(&path, &ask(), waits(), &mut || {}))
    };
    let mut fake = Fake::default();
    let mut seen = 0;
    let sent = report.clone();
    frames(
        &server,
        &mut fake,
        |f| {
            // Made over a few frames, then ended.
            if f.running.is_some() {
                seen += 1;
                if seen == 3 {
                    f.running = None;
                    f.last = Some(sent.clone());
                }
            }
        },
        || asker.is_finished(),
    );
    assert_eq!(asker.join().unwrap(), Asked::Ended(report));
    assert_eq!(fake.begun, [ask()]);
    assert!(server.take().is_none(), "no window shown for it");
    server.close();
}

/// A window that won't make it now says why, and nothing is begun.
#[test]
fn a_window_that_cant_make_it_now_says_why() {
    let path = socket("refused");
    let Claim::Primary(server) = claim_at(&path, &Handed::default(), false) else { panic!("the first launch listens") };
    let asker = {
        let path = path.clone();
        std::thread::spawn(move || ask_at(&path, &ask(), waits(), &mut || panic!("not begun")))
    };
    let mut fake = Fake { refuse: Some("a backup is being made already".into()), ..Fake::default() };
    frames(&server, &mut fake, |_| {}, || asker.is_finished());
    assert_eq!(asker.join().unwrap(), Asked::Refused("a backup is being made already".into()));
    assert!(fake.begun.is_empty());
    server.close();
}

/// An asker talked with by hand: the request, then each answer line.
struct Asker {
    lines: BufReader<UnixStream>,
}

impl Asker {
    fn answer(&mut self) -> Option<Answer> {
        let mut line = String::new();
        self.lines.read_line(&mut line).ok()?;
        parse_answer(&line)
    }
}

/// A server's ends at `path`: the window's, and an asker's whose request the socket's thread
/// read, handed over with `times`.
fn asked_with(path: &Path, server: &Server, times: Times) -> Asker {
    let listener = UnixListener::bind(path).unwrap();
    let mut ours = UnixStream::connect(path).unwrap();
    let (theirs, _) = listener.accept().unwrap();
    // Set while the other end is open: macOS refuses it on a socket closed at the other end.
    ours.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    ours.write_all(request_line(&server.key, &ask()).as_bytes()).unwrap();
    let mut line = String::new();
    BufReader::new(&theirs).read_line(&mut line).unwrap();
    let asked = asked(&line, &server.key).expect("a backup's request");
    hand_over(theirs, &server.asks, asked, times).unwrap();
    Asker { lines: BufReader::new(ours) }
}

fn server_at(path: &Path) -> Server {
    Server { asks: Arc::default(), path: path.to_path_buf(), key: "this-runs-key".into(), following: Mutex::default() }
}

/// An ask the window doesn't take in time is withdrawn and said so: the window, when it next
/// looks, finds nothing to begin, so the asker can copy the files itself with no backup made
/// beside it here. Then another asker may ask.
#[test]
fn an_ask_not_taken_in_time_is_withdrawn_and_never_begun() {
    let path = socket("untaken");
    let server = server_at(&path);
    let quick = Times { take: Duration::from_millis(100), alive: Duration::from_millis(50) };
    let mut asker = asked_with(&path, &server, quick);
    assert_eq!(asker.answer(), Some(Answer::NotTaken));
    let mut fake = Fake::default();
    server.follow_backups(&mut fake);
    assert!(fake.begun.is_empty(), "never begun after");
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while server.asks.backup.open.load(Ordering::Acquire) && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!server.asks.backup.open.load(Ordering::Acquire), "the next asker is heard");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// While a backup is made for one asker the thread says so every so often, a second asker is
/// refused, and the first hears how it ended.
#[test]
fn one_asker_at_a_time_hears_the_backup_go_on_and_end() {
    let path = socket("making");
    let server = server_at(&path);
    let times = Times { take: Duration::from_secs(10), alive: Duration::from_millis(30) };
    let mut first = asked_with(&path, &server, times);
    let mut fake = Fake::default();
    frames(&server, &mut fake, |_| {}, || following(&server));
    assert_eq!(first.answer(), Some(Answer::Begun));
    assert_eq!(first.answer(), Some(Answer::Making), "still being made");

    let _ = std::fs::remove_file(&path);
    let mut second = asked_with(&path, &server, times);
    assert!(matches!(second.answer(), Some(Answer::Refused(_))), "one asker at a time");

    fake.running = None;
    fake.last = Some(BackupReport { cancelled: true, ..BackupReport::default() });
    server.follow_backups(&mut fake);
    let ended = std::iter::from_fn(|| first.answer()).find(|a| *a != Answer::Making);
    assert_eq!(ended, Some(Answer::Ended(Box::new(BackupReport { cancelled: true, ..BackupReport::default() }))));
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Whether the window is making a backup for an asker.
fn following(server: &Server) -> bool {
    server.following.lock().unwrap().0.is_some()
}

/// A backup's request is read only with the key, and only for a full path.
#[test]
fn only_a_backups_request_with_the_key_is_one() {
    let key = "this-runs-key";
    assert_eq!(asked(&request_line(key, &ask()), key), Some(ask()));
    assert_eq!(asked(&request_line("another-key", &ask()), key), None);
    assert_eq!(asked(&request_line(key, &ask()), ""), None, "no key here: nothing is");
    let relative = BackupAsk::NewFolder { folder: "Backups".into() };
    assert_eq!(asked(&request_line(key, &relative), key), None);
    assert_eq!(asked(r#"{"key":"this-runs-key","open":[]}"#, key), None, "a launch's");
}
