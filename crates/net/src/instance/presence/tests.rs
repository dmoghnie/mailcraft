use std::sync::{Arc, Mutex};

use super::*;

/// A data folder of the test's own, emptied.
fn root(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mcp-{:x}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The window first: the background process finds it there, holds nothing and waits.
#[test]
fn a_background_process_after_the_window_waits() {
    let root = root("window-first");
    let window = take_foreground(&root).unwrap().unwrap();
    assert!(window.holds());
    assert!(matches!(background_start(&root).unwrap(), BackgroundStart::Standby));
    assert!(!background_held(&root), "on standby it holds nothing");
    drop(window);
    assert!(matches!(background_start(&root).unwrap(), BackgroundStart::Active(_)), "the window gone, it works");
    let _ = std::fs::remove_dir_all(root);
}

/// The background process first: the window asks it to yield, and has the folder once it let
/// its lock go (here, a thread doing what the background process does as it's asked).
#[test]
fn a_window_after_the_background_process_has_it_yield() {
    let root = root("background-first");
    let BackgroundStart::Active(working) = background_start(&root).unwrap() else { panic!("nobody else is there") };
    let working = Arc::new(Mutex::new(Some(working)));
    let asked = Arc::new(Mutex::new(0));
    let (theirs, counted) = (Arc::clone(&working), Arc::clone(&asked));
    let started = window_start(
        &root,
        move || {
            *counted.lock().unwrap() += 1;
            let theirs = Arc::clone(&theirs);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                theirs.lock().unwrap().take();
            });
            Ok(Answer::Yielding)
        },
        YIELD_WAIT,
    )
    .unwrap();
    assert!(matches!(started, WindowStart::Ours(_, Background::Yielded)), "{started:?}");
    assert_eq!(*asked.lock().unwrap(), 1);
    // And now the background process, looking again, waits.
    assert!(matches!(background_start(&root).unwrap(), BackgroundStart::Standby));
    let _ = std::fs::remove_dir_all(root);
}

/// Both at once: the background process took its lock, the window its own before the background
/// process looked at it. The background process goes to standby; the window, whose ask found no
/// socket yet, still waits for the lock to go.
#[test]
fn a_window_and_a_background_process_started_together_end_with_one_writer() {
    let root = root("together");
    let background = take_background(&root).unwrap().unwrap();
    let window = take_foreground(&root).unwrap().unwrap();
    // The background process's look at the window's lock.
    assert!(foreground_held(&root));
    let letting_go = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(background);
    });
    drop(window);
    let started = window_start(&root, || Err(std::io::ErrorKind::NotFound.into()), YIELD_WAIT).unwrap();
    assert!(matches!(started, WindowStart::Ours(_, Background::Yielded | Background::None)), "{started:?}");
    letting_go.join().unwrap();
    assert!(!background_held(&root));
    drop(started);
    // Many of each at once: never both working.
    for _ in 0..20 {
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let (r, b) = (root.clone(), Arc::clone(&barrier));
        let background = std::thread::spawn(move || {
            b.wait();
            background_start(&r).unwrap()
        });
        barrier.wait();
        let window = window_start(&root, || Ok(Answer::Yielding), Duration::from_millis(100)).unwrap();
        let background = background.join().unwrap();
        match (&window, &background) {
            (WindowStart::Ours(_, Background::StillThere), BackgroundStart::Active(_)) => {}
            (WindowStart::Ours(_, _), BackgroundStart::Active(_)) => panic!("both work: {window:?} {background:?}"),
            (WindowStart::Ours(_, _), _) => {}
            other => panic!("{other:?}"),
        }
        drop((window, background));
    }
    let _ = std::fs::remove_dir_all(root);
}

/// A background process that doesn't let go in time: the window goes on, and says so.
#[test]
fn a_background_process_that_stays_is_waited_for_only_so_long() {
    let root = root("stays");
    let BackgroundStart::Active(_working) = background_start(&root).unwrap() else { panic!("nobody else is there") };
    let started = window_start(&root, || Ok(Answer::Yielding), Duration::from_millis(100)).unwrap();
    assert!(matches!(started, WindowStart::Ours(_, Background::StillThere)), "{started:?}");
    let _ = std::fs::remove_dir_all(root);
}

/// One window, one background process: a second of either is kept out (two handles in one
/// process keep each other out, as two processes do).
#[test]
fn a_second_of_each_is_kept_out() {
    let root = root("second");
    let BackgroundStart::Active(_first) = background_start(&root).unwrap() else { panic!("nobody else is there") };
    assert!(matches!(background_start(&root).unwrap(), BackgroundStart::Busy));
    let _window = take_foreground(&root).unwrap().unwrap();
    assert!(take_foreground(&root).unwrap().is_none());
    assert!(matches!(window_start(&root, || Ok(Answer::Stays), YIELD_WAIT).unwrap(), WindowStart::Elsewhere));
    let _ = std::fs::remove_dir_all(root);
}

/// On standby: back to work only once the window's lock is free and stays so through the grace
/// period; a window opened again during it is waited for again.
#[test]
fn standby_waits_out_a_window_opened_again() {
    let root = root("standby");
    let window = take_foreground(&root).unwrap().unwrap();
    let (r, again) = (root.clone(), Arc::new(Mutex::new(None::<Lease>)));
    let reopened = Arc::clone(&again);
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let standby = std::thread::spawn(move || {
        let mut pauses = 0;
        let ended = standby_until_free(&r, Duration::from_millis(10), |_| {
            pauses += 1;
            if pauses == 1 {
                // The window opened again in the grace period, closed a moment later.
                *reopened.lock().unwrap() = take_foreground(&r).unwrap();
                let reopened = Arc::clone(&reopened);
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(150));
                    reopened.lock().unwrap().take();
                });
            }
        });
        let _ = done_tx.send((ended.is_ok(), pauses));
    });
    assert!(done_rx.recv_timeout(Duration::from_millis(200)).is_err(), "it waits while the window is open");
    drop(window);
    let (ended, pauses) = done_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(ended);
    assert_eq!(pauses, 2, "waited again for the window opened during the grace");
    standby.join().unwrap();
    assert!(!foreground_held(&root), "standby lets the window's lock go");
    let _ = std::fs::remove_dir_all(root);
}

/// Where the file system can lock, background work is offered; where it can't, it isn't, the
/// background lock is refused, and the window's holds nothing and goes on.
#[test]
fn a_file_system_without_locks_refuses_background_work() {
    let root = root("locks");
    assert!(locks_work(&root));
    assert_eq!(tried(Ok(())), Tried::Taken);
    assert_eq!(tried(Err(TryLockError::WouldBlock)), Tried::Held);
    assert_eq!(tried(Err(TryLockError::Error(std::io::ErrorKind::Unsupported.into()))), Tried::NoLocks);
    // The lock files stay, never read or written.
    let _held = take_background(&root).unwrap().unwrap();
    assert!(locks_work(&root), "held by another is locking too");
    assert_eq!(std::fs::metadata(lock_path(&root, BACKGROUND)).unwrap().len(), 0);
    let _ = std::fs::remove_dir_all(root);
}

/// The asks and answers as lines; junk is no ask and no answer.
#[test]
fn asks_and_answers_read_back() {
    for ask in [Ask::Yield, Ask::Quit] {
        let line = request_line("k", ask);
        let value: serde_json::Value = serde_json::from_str(line.trim_end()).unwrap();
        assert_eq!((ask_in(&value), value["key"].as_str()), (Some(ask), Some("k")));
    }
    assert_eq!(ask_in(&serde_json::json!({ "key": "k", "yield": true, "quit": true })), Some(Ask::Quit), "a quit wins");
    assert_eq!(ask_in(&serde_json::json!({ "key": "k", "yield": "yes" })), None);
    assert_eq!(ask_in(&serde_json::json!({ "key": "k", "open": [] })), None);
    for answer in [Answer::Stays, Answer::Yielding, Answer::Quitting] {
        assert_eq!(Answer::parse(answer.line()), Some(answer));
    }
    assert_eq!(Answer::parse("yielding and more\n"), None);
    assert_eq!(Answer::parse(""), None);
}

/// A server at a test's socket answering each line with `answer` (what it read sent back).
fn serving(test: &str, answer: String) -> (PathBuf, std::thread::JoinHandle<String>) {
    let path = std::env::temp_dir().join(format!("mcp-{:x}-{test}", std::process::id())).join("s.sock");
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(path.with_extension("key"), "the-key").unwrap();
    let listener = super::super::UnixListener::bind(&path).unwrap();
    let served = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        let mut writer = &stream;
        let _ = writer.write_all(answer.as_bytes());
        line
    });
    (path, served)
}

/// The ask goes with the key beside the socket, and the answer comes back; an answer that isn't
/// one (or is too long) is an error, never read whole.
#[test]
fn the_ask_reaches_the_running_mailcraft() {
    let (path, served) = serving("asked", "yielding\n".into());
    assert_eq!(ask_at(&path, Ask::Yield).unwrap(), Answer::Yielding);
    let sent: serde_json::Value = serde_json::from_str(served.join().unwrap().trim_end()).unwrap();
    assert_eq!((sent["key"].as_str(), ask_in(&sent)), (Some("the-key"), Some(Ask::Yield)));
    let _ = std::fs::remove_dir_all(path.parent().unwrap());

    let (path, served) = serving("junk", "y".repeat(1 << 20));
    assert!(ask_once(&path, Ask::Quit).is_err());
    served.join().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());

    // No socket at all: told at once.
    let gone = std::env::temp_dir().join(format!("mcp-{:x}-none", std::process::id())).join("s.sock");
    assert!(ask_at(&gone, Ask::Yield).is_err());
}

/// A MailCraft that takes the ask but never answers is asked once: each ask waits out
/// [`TIMEOUT`], and asking it again would hold a starting window that much longer each time,
/// before its own wait for the background lock even begins.
#[test]
fn a_running_mailcraft_that_doesnt_answer_is_asked_once() {
    let path = std::env::temp_dir().join(format!("mcp-{:x}-mute", std::process::id())).join("s.sock");
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(path.with_extension("key"), "the-key").unwrap();
    let listener = super::super::UnixListener::bind(&path).unwrap();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let mute = std::thread::spawn(move || {
        // Every connection taken and held, nothing said.
        listener.set_nonblocking(true).unwrap();
        let mut held = Vec::new();
        let mut accepted = 0;
        while done_rx.try_recv().is_err() {
            match listener.accept() {
                Ok((stream, _)) => {
                    accepted += 1;
                    held.push(stream);
                }
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        accepted
    });
    let started = Instant::now();
    let asked = ask_at(&path, Ask::Yield);
    let took = started.elapsed();
    let _ = done_tx.send(());
    let accepted = mute.join().unwrap();
    assert!(asked.is_err());
    assert_eq!(accepted, 1, "asked once, after {took:?}");
    assert!(took < TIMEOUT * 2, "{took:?}");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// A background process that took its lock and looked at the window's before the window took
/// it, but doesn't listen yet: the window's first asks don't reach it. Asked again while the
/// window waits, it's reached once it listens, and lets go; asked once, it never learned of the
/// window and kept the data folder.
#[test]
fn a_background_process_not_listening_yet_is_asked_again() {
    let root = root("not-listening");
    let BackgroundStart::Active(working) = background_start(&root).unwrap() else { panic!("nobody else is there") };
    let working = Arc::new(Mutex::new(Some(working)));
    let asks = Arc::new(Mutex::new(0));
    let (theirs, counted) = (Arc::clone(&working), Arc::clone(&asks));
    let started = window_start(
        &root,
        move || {
            let mut n = counted.lock().unwrap();
            *n += 1;
            if *n < 3 {
                // Its socket isn't there yet.
                return Err(std::io::ErrorKind::NotFound.into());
            }
            let theirs = Arc::clone(&theirs);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                theirs.lock().unwrap().take();
            });
            Ok(Answer::Yielding)
        },
        Duration::from_secs(5),
    )
    .unwrap();
    assert!(matches!(started, WindowStart::Ours(_, Background::Yielded)), "{started:?}");
    assert_eq!(*asks.lock().unwrap(), 3, "asked until reached, then no more");
    let _ = std::fs::remove_dir_all(root);
}

/// Another window (or the CLI) holding the window lock is told at once, not after [`TAKE_WAIT`]:
/// a launch handing a link to the running window isn't kept waiting. With nobody there the
/// lock is taken; a moment's hold, as a background process on standby's, isn't another window.
#[test]
fn a_window_held_elsewhere_is_told_at_once() {
    let root = root("take-over");
    let other = take_foreground(&root).unwrap().unwrap();
    let t = Instant::now();
    assert!(matches!(take_over(&root).unwrap(), WindowStart::Elsewhere));
    assert!(t.elapsed() < TAKE_WAIT, "{:?}", t.elapsed());
    drop(other);
    let WindowStart::Ours(lease, Background::None) = take_over(&root).unwrap() else { panic!("nobody is there") };
    assert!(lease.holds() && foreground_held(&root));
    drop(lease);
    // Held for a moment only, as standby takes it to learn it's free.
    let moment = std::thread::spawn({
        let root = root.clone();
        move || {
            let held = take_foreground(&root).unwrap();
            std::thread::sleep(Duration::from_millis(5));
            drop(held);
        }
    });
    std::thread::sleep(Duration::from_millis(1));
    let started = take_over(&root).unwrap();
    moment.join().unwrap();
    assert!(matches!(started, WindowStart::Ours(_, Background::None)), "{started:?}");
    let _ = std::fs::remove_dir_all(root);
}
