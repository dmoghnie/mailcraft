use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use mailcraft_net::instance::presence::{self, Background, BackgroundStart, WindowStart};

use super::run::{self, Begun, Ended};
use super::standby::{self, Next};
use super::waking;
use crate::desktop::launch::Launch;
use crate::platform::background_agent::proposals;
use crate::platform::background_agent::status::{self, Mode, Status};

mod energy;

/// A data folder of the test's own, emptied.
fn folder(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mailcraft-bg-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The background process's start on `root`, as the system starts it (`--data`).
fn launch(root: &Path) -> Launch {
    Launch::resolve(vec!["--background".into(), "--data".into(), root.to_string_lossy().into_owned()], None)
}

/// `root` with the sample mailbox in data files, closed: each account's data file is held by
/// whichever process has the data folder open, as a second one finds.
fn with_mail(root: &Path) {
    let l = launch(root);
    let store = l.open_store(l.files().as_deref(), &mut None).unwrap();
    mailcraft_engine::sample::seed_if_empty_at(&store, 1_780_000_000, 0).unwrap();
    store.open_data_files().unwrap();
    store.seal_all().unwrap();
}

/// The data files opened as the window opens them: whether they could be (none is held by
/// another), within `wait`.
fn window_opens(root: &Path, wait: Duration) -> bool {
    let l = launch(root);
    let until = Instant::now() + wait;
    loop {
        // A data file another has open is said only as its mail is read (as the CLI finds).
        let opened = l
            .open_store(l.files().as_deref(), &mut None)
            .is_some_and(|s| s.load_folders(mailcraft_engine::sample::SAMPLE_ACCOUNT).is_ok_and(|f| !f.is_empty()) && s.seal_all().is_ok());
        if opened || Instant::now() >= until {
            return opened;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Work begun on `root`, as `background::main` begins it (with no agents' store).
fn working(root: &Path) -> Box<run::Working> {
    let Ok(BackgroundStart::Active(lease)) = presence::background_start(root) else { panic!("the background lock was free") };
    match run::begin(&launch(root), root, lease, run::Asking::default(), false) {
        Ok(Begun::Working(w)) => w,
        Ok(Begun::Window) => panic!("no window was there"),
        Err(e) => panic!("{e}"),
    }
}

/// The window and the background process take turns with the data folder, never both: the
/// window starting asks the working process to yield and waits for it, finds the data files free,
/// and while it's open the background can only wait; once it closes (and stays closed for the
/// grace), the background works again.
#[test]
fn the_window_and_the_background_take_turns_with_the_data_folder() {
    let root = folder("turns");
    with_mail(&root);
    let mut w = working(&root);
    w.pass();
    assert!(w.holds() && presence::background_held(&root));
    assert!(!window_opens(&root, Duration::ZERO), "the background has the data files");
    let (sealed_tx, sealed) = mpsc::channel();
    let background = std::thread::spawn(move || {
        let ended = w.work();
        w.shut_down(ended);
        let _ = sealed_tx.send(Instant::now());
        // As the process is replaced: everything it had goes, its lock last.
        drop(w);
        ended
    });
    let asked = Instant::now();
    let started = presence::window_start(&root, || presence::ask_to_yield(&root), presence::YIELD_WAIT).unwrap();
    let went_on = Instant::now();
    let WindowStart::Ours(window_lock, Background::Yielded) = started else { panic!("{started:?}") };
    assert!(went_on.duration_since(asked) < presence::YIELD_WAIT);
    assert_eq!(background.join().unwrap(), Ended::Yield);
    let sealed = sealed.recv().unwrap();
    assert!(sealed <= went_on, "the background let everything go before the window went on");
    assert!(!presence::background_held(&root));
    assert!(window_opens(&root, Duration::from_secs(10)), "the window opens the data files the background let go");
    // While the window is open the background waits, holding nothing.
    assert!(matches!(presence::background_start(&root), Ok(BackgroundStart::Standby)));
    let waiting_root = root.clone();
    let waiting = std::thread::spawn(move || presence::standby_until_free(&waiting_root, Duration::from_millis(100), std::thread::sleep));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!waiting.is_finished(), "it waits while the window is open");
    drop(window_lock);
    waiting.join().unwrap().unwrap();
    // The window closed: the background works again, and has the data files.
    let mut again = working(&root);
    again.pass();
    assert!(!window_opens(&root, Duration::ZERO), "the background has the data files again");
    again.shut_down(Ended::Quit);
    drop(again);
    let _ = std::fs::remove_dir_all(root);
}

/// Asked to end (work in the background turned off) it ends, sealing what it had; a window that
/// starts afterwards finds nobody to ask.
#[test]
fn turned_off_it_ends() {
    let root = folder("off");
    with_mail(&root);
    let mut w = working(&root);
    let background = std::thread::spawn(move || {
        let ended = w.work();
        w.shut_down(ended);
        drop(w);
        ended
    });
    // Asked as `--background off` asks, again while its socket isn't there yet.
    let mut answer = presence::ask_to_quit(&root);
    for _ in 0..100 {
        if answer.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        answer = presence::ask_to_quit(&root);
    }
    assert_eq!(answer.unwrap(), presence::Answer::Quitting);
    assert_eq!(background.join().unwrap(), Ended::Quit);
    assert!(!presence::background_held(&root));
    assert!(window_opens(&root, Duration::from_secs(10)));
    let _ = std::fs::remove_dir_all(root);
}

/// The system's signal to end, come while the data files opened (it's listened for from the
/// start), ends the process once they're open, before any pass, sealed: a window then opens
/// them at once. It was listened for only once they'd opened, and a signal meanwhile ended the
/// process with them unsealed (wave 2's reviewer).
#[test]
fn asked_to_end_as_it_opened_it_ends_once_open() {
    let root = folder("signal");
    with_mail(&root);
    let Ok(BackgroundStart::Active(lease)) = presence::background_start(&root) else { panic!("the background lock was free") };
    let asking = run::Asking::default();
    // As the signal's listener does.
    asking.stop.store(true, std::sync::atomic::Ordering::Release);
    let Ok(Begun::Working(mut w)) = run::begin(&launch(&root), &root, lease, asking, false) else { panic!("it began") };
    let passes = w.passes();
    assert_eq!(w.work(), Ended::Quit);
    assert_eq!(passes.load(std::sync::atomic::Ordering::Relaxed), 0, "no pass");
    w.shut_down(Ended::Quit);
    drop(w);
    assert!(window_opens(&root, Duration::from_secs(10)));
    let _ = std::fs::remove_dir_all(root);
}

/// A window that holds its lock before the background process listens is seen all the same: the
/// background doesn't begin (the window's lock is looked at again once its socket answers).
#[test]
fn a_window_there_first_keeps_the_background_waiting() {
    let root = folder("first");
    let Ok(BackgroundStart::Active(lease)) = presence::background_start(&root) else { panic!() };
    let window = presence::take_foreground(&root).unwrap().unwrap();
    assert!(matches!(run::begin(&launch(&root), &root, lease, run::Asking::default(), false), Ok(Begun::Window)));
    drop(window);
    let _ = std::fs::remove_dir_all(root);
}

/// A pass runs the window's logic with nothing drawn, and the status says it works, then since
/// when and when it last passed.
#[test]
fn it_works_through_whats_due_and_says_so() {
    let root = folder("status");
    with_mail(&root);
    let mut w = working(&root);
    assert_eq!(status::read(&root).map(|s| s.mode), Some(Mode::Working));
    w.pass();
    assert!(w.app().session.accounts.iter().any(|a| a.config.id == mailcraft_engine::sample::SAMPLE_ACCOUNT), "the mail is open");
    w.shut_down(Ended::Quit);
    let s = status::read(&root).unwrap();
    assert_eq!((s.mode, s.pid), (Mode::Working, std::process::id()));
    assert!(s.last_pass.is_some_and(|at| at >= s.since), "{s:?}");
    drop(w);
    let _ = std::fs::remove_dir_all(root);
}

/// The status file reads as written; a damaged or huge one reads as none.
#[test]
fn the_status_reads_as_written() {
    let root = folder("file");
    assert_eq!(status::read(&root), None);
    let s = Status { pid: 7, version: "mailcraft 1".into(), mode: Mode::Waiting, since: 5, last_pass: Some(4), last_automation: None };
    status::write(&root, &s);
    assert_eq!(status::read(&root), Some(s));
    let waiting = status::begin(&root, Mode::Working);
    assert_eq!((waiting.last_pass, waiting.mode), (Some(4), Mode::Working), "its times kept");
    std::fs::write(status::path(&root), "{not json").unwrap();
    assert_eq!(status::read(&root), None);
    std::fs::write(status::path(&root), format!("{{\"pid\": 1, \"version\": \"{}\"}}", "x".repeat(64 << 10))).unwrap();
    assert_eq!(status::read(&root), None, "read capped");
    let _ = std::fs::remove_dir_all(root);
}

/// The process goes on as it was started (`--data` kept), waiting or working: never with its own
/// options twice.
#[test]
fn it_goes_on_as_it_was_started() {
    let exe = Path::new("/Applications/MailCraft.app/Contents/MacOS/mailcraft");
    let args = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
    let started = args(&["--background", "--data", "/Users/a/Mail"]);
    let shown = |c: &std::process::Command| (c.get_program().to_os_string(), c.get_args().map(OsString::from).collect::<Vec<_>>());
    let standby = standby::command(exe, &started, Next::Standby { backoff: false });
    assert_eq!(shown(&standby), (exe.as_os_str().to_os_string(), args(&["--background", "--data", "/Users/a/Mail", "--standby"])));
    let waiting = args(&["--background", "--data", "/Users/a/Mail", "--standby", "--backoff"]);
    assert_eq!(shown(&standby::command(exe, &waiting, Next::Work)).1, started);
    assert_eq!(
        shown(&standby::command(exe, &waiting, Next::Standby { backoff: true })).1,
        args(&["--background", "--data", "/Users/a/Mail", "--standby", "--backoff"])
    );
}

/// Work begun in a test keeps its keys in memory: its passes, the first of which seals the
/// agents' file with the chats' key, ask the system keychain for no key under MailCraft's own
/// services. A newly built test binary asking for the person's chats' key had macOS ask them to
/// allow it, and the tests here waited on their answer, for forty minutes once.
#[test]
fn work_begun_in_a_test_asks_the_keychain_for_no_key() {
    use crate::platform::secrets;
    let root = folder("keys");
    with_mail(&root);
    let mut w = working(&root);
    w.pass();
    w.pass();
    let asked = secrets::ASKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let ours = [secrets::SERVICE, secrets::PORTABLE_SERVICE, secrets::SAMPLE_SERVICE];
    let keys: Vec<_> = asked.iter().filter(|(service, entry)| ours.contains(&service.as_str()) && entry.starts_with("ai|")).collect();
    assert!(keys.is_empty(), "asked of the system keychain: {keys:?}");
    w.shut_down(Ended::Quit);
    drop(w);
    let _ = std::fs::remove_dir_all(root);
}

/// The next pass: as soon as asked, but never within a second of the last; asked for later, not
/// sooner than five seconds; at the latest after twenty.
#[test]
fn the_next_pass_is_due_as_asked() {
    let last = Instant::now();
    let at = |d: u64| last + Duration::from_millis(d);
    assert_eq!(waking::next(false, None, last), at(20_000));
    assert_eq!(waking::next(true, None, last), at(1_000));
    assert_eq!(waking::next(false, Some(at(100)), last), at(5_000));
    assert_eq!(waking::next(false, Some(at(8_000)), last), at(8_000));
    assert_eq!(waking::next(false, Some(at(60_000)), last), at(20_000));
    assert_eq!(waking::next(true, Some(at(8_000)), last), at(1_000));
    // A wake asked from another thread ends the wait at once once a second has gone.
    let waker = std::sync::Arc::new(waking::Waker::default());
    let asking = std::sync::Arc::clone(&waker);
    let began = Instant::now() - Duration::from_secs(2);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        asking.ask(Duration::ZERO);
    });
    let slept = Instant::now();
    waker.wait(began);
    assert!(slept.elapsed() < Duration::from_secs(10), "{:?}", slept.elapsed());
}

/// What automations proposed is noted for the window by chat and count (nothing else), the
/// newest 64 kept; the window takes it once. A damaged note reads as nothing.
#[test]
fn what_automations_proposed_is_noted_for_the_window() {
    use mailcraft_engine::{AutomationReport, ReportSaid};
    let root = folder("proposed");
    let report = |chat: Option<&str>, said: ReportSaid| AutomationReport {
        name: "Chase quotes".into(),
        chat: chat.map(str::to_string),
        said,
        made: 0,
        waiting: 0,
        proposals: Vec::new(),
        missed: 0,
        late_for: None,
    };
    proposals::note(
        &root,
        &[
            report(Some("c1"), ReportSaid::Proposes(2)),
            report(Some("c2"), ReportSaid::Answered("done".into())),
            report(None, ReportSaid::Failed("no model".into())),
            report(Some("c3"), ReportSaid::Proposes(1)),
        ],
        100,
    );
    let noted = std::fs::read_to_string(root.join(proposals::FILE)).unwrap();
    assert!(!noted.contains("Chase quotes"), "no name: {noted}");
    assert_eq!(proposals::take(&root), [("c1".to_string(), 2), ("c3".to_string(), 1)]);
    assert!(proposals::take(&root).is_empty(), "taken once");
    for i in 0..70 {
        proposals::note(&root, &[report(Some(&format!("c{i}")), ReportSaid::Proposes(1))], i);
    }
    let kept = proposals::take(&root);
    assert_eq!((kept.len(), kept.first().map(|(c, _)| c.as_str())), (64, Some("c6")), "the newest kept");
    std::fs::write(root.join(proposals::FILE), "[{").unwrap();
    assert!(proposals::take(&root).is_empty());
    let _ = std::fs::remove_dir_all(root);
}

/// A launch with a link reaching the background process through the socket (before it took the
/// window's lock, as an older launch does) is told to wait: once the background has let go, it
/// claims the socket itself and its own window opens the link. And a window taking its lock
/// first has the background let go before anything opens.
#[test]
fn a_launch_reaching_the_background_gets_the_data_folder() {
    use crate::startup::{args::Handed, single_instance::Claim, taking_over};
    let root = folder("launch");
    with_mail(&root);
    let mut w = working(&root);
    let background = std::thread::spawn(move || {
        let ended = w.work();
        w.shut_down(ended);
        drop(w);
        ended
    });
    let handed = Handed::opening(vec!["mailto:ana@studio.example".into()]);
    match taking_over::claim(&root, &handed, false) {
        Claim::Primary(server) => server.close(),
        _ => panic!("this launch's window answers now"),
    }
    assert_eq!(background.join().unwrap(), Ended::Yield);
    assert!(!presence::background_held(&root));

    let mut w = working(&root);
    let background = std::thread::spawn(move || {
        let ended = w.work();
        w.shut_down(ended);
        drop(w);
        ended
    });
    let lock = taking_over::take(&root).expect("the window's lock");
    assert_eq!(background.join().unwrap(), Ended::Yield);
    // The work let go of here still has threads holding its data files (those `assemble::seal`
    // lets go and never waits for): the real process ends, and they with it, before its lock
    // goes. This test's process goes on, so they're waited for, as long
    // as they take: the data files were still held a moment after every yield, and for over 10 s
    // with four test runs at once.
    assert!(window_opens(&root, crate::waiting::DEADLINE));
    drop(lock);
    let _ = std::fs::remove_dir_all(root);
}

/// A window started while the CLI (a command, an agent's read) has the window lock takes it once
/// the CLI lets it go, and holds it while it runs: work in the background then keeps waiting,
/// rather than finding the lock free and starting again and again while the window is open.
#[test]
fn a_window_started_while_the_cli_had_the_folder_takes_it_once_let_go() {
    let root = folder("cli-first");
    let cli = presence::take_foreground(&root).unwrap().unwrap();
    let window = crate::startup::taking_over::take(&root);
    assert!(window.is_some(), "the window's lock, to be taken");
    drop(cli);
    let until = Instant::now() + Duration::from_secs(10);
    while !presence::foreground_held(&root) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(presence::foreground_held(&root), "the window has the lock once the CLI let it go");
    assert!(matches!(presence::background_start(&root), Ok(BackgroundStart::Standby)), "the background waits");
    drop(window);
    let until = Instant::now() + Duration::from_secs(10);
    while presence::foreground_held(&root) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!presence::foreground_held(&root), "let go as the window ends");
    let _ = std::fs::remove_dir_all(root);
}

/// The reviewer's case (wave 2): the agents' store stopped and an import paused took most of the
/// window's wait, and a slow send then waited its whole 25 s: the window stopped waiting first and
/// found its data files "open in another copy". A send is now waited for only until
/// [`run::LET_GO_BY`] after letting go began, which leaves the data files sealed and the process
/// gone before the window, or launchd at signing out, stops waiting. The window's own close waits
/// as long as it did.
#[test]
fn a_slow_send_is_waited_for_only_while_the_window_waits() {
    use crate::startup::assemble::{SENDS_WAIT, sends_wait};
    let began = Instant::now();
    let by = began.checked_add(run::LET_GO_BY);
    assert_eq!(sends_wait(None, began + Duration::from_secs(15)), SENDS_WAIT, "the window's own close");
    assert_eq!(sends_wait(by, began), SENDS_WAIT.min(run::LET_GO_BY));
    assert_eq!(sends_wait(by, began + Duration::from_secs(15)), run::LET_GO_BY - Duration::from_secs(15), "what's left");
    assert_eq!(sends_wait(by, began + Duration::from_secs(40)), Duration::ZERO, "nothing left");
    // Room after it to seal the data files, write and end.
    let room = Duration::from_secs(5);
    assert!(run::LET_GO_BY + room <= presence::YIELD_WAIT, "within the window's wait");
    let exit = Duration::from_secs(crate::platform::background_agent::EXIT_TIME_OUT);
    assert!(run::LET_GO_BY + room <= exit, "within launchd's ExitTimeOut");
    // The agents' store stopped first, then an import paused and a backup stopped (10 and 5 s at
    // most, the pool's own), leave that room too: the store had no limit (wave 3's reviewer).
    let paused = Duration::from_secs(10 + 5);
    assert!(run::AGENTS_STOP_MOST + paused + room <= presence::YIELD_WAIT, "within the window's wait");
    assert!(run::AGENTS_STOP_MOST + paused + room <= exit, "within launchd's ExitTimeOut");
}

/// Work in the background runs on the settings it can read, and writes none over a file it
/// couldn't: damaged or unreadable settings are the window's to set aside and say (it wrote
/// MailCraft's own over them before the window ever saw them). No file at all is a first start.
#[test]
fn settings_that_cant_be_read_are_left_for_the_window() {
    let dir = folder("settings");
    let path = dir.join("ui.json");
    assert_eq!(run::settings_at(&path), (None, true), "no settings yet: they're written as usual");
    std::fs::write(&path, b"\xef\xbb\xbf{\"dark\": true}").unwrap();
    assert_eq!(run::settings_at(&path), (Some(serde_json::json!({"dark": true})), true), "read past a byte order mark");
    for damaged in [&b"{\"dark\": tr"[..], b"[1, 2]", b""] {
        std::fs::write(&path, damaged).unwrap();
        assert_eq!(run::settings_at(&path), (None, false), "{:?} isn't written over", String::from_utf8_lossy(damaged));
        assert_eq!(std::fs::read(&path).unwrap(), damaged, "nor set aside: the window does that, and says so");
    }
    // A folder where the file should be can't be read as one.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_eq!(run::settings_at(&path), (None, false));
    let _ = std::fs::remove_dir_all(&dir);
}
