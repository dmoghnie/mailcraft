//! Design H: a command that opens the data files has MailCraft working in the background let the
//! data folder go first, and lets go of it as it ends, for the background to work again.

use std::io::{BufRead, BufReader, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use mailcraft_net::instance::presence::{self, BackgroundStart};

/// A process working in the background on `root`, as a test has it: its lock held, and its
/// socket answering a yield by letting the lock go. How often it was asked is counted.
fn background(root: &std::path::Path) -> (Arc<AtomicUsize>, std::path::PathBuf) {
    let BackgroundStart::Active(lease) = presence::background_start(root).unwrap() else { panic!("nobody else works there") };
    let socket = mailcraft_net::instance::socket_path(root).unwrap();
    let _ = std::fs::remove_file(&socket);
    let listener = mailcraft_net::instance::UnixListener::bind(&socket).unwrap();
    std::fs::write(socket.with_extension("key"), "test-key").unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    std::thread::spawn(move || {
        let mut lease = Some(lease);
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let mut line = String::new();
            let _ = BufReader::new(&stream).read_line(&mut line);
            if line.contains("\"yield\":true") && line.contains("test-key") {
                let _ = (&stream).write_all(b"yielding\n");
                counted.fetch_add(1, Ordering::SeqCst);
                drop(lease.take());
            }
        }
    });
    (asked, socket)
}

#[test]
fn a_command_takes_the_data_folder_from_the_background_and_gives_it_back() {
    let root = std::env::temp_dir().join(format!("mailcraft-cli-background-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let (asked, socket) = background(&root);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mailcraft-cli")).arg("--data").arg(&root).arg("accounts").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(asked.load(Ordering::SeqCst), 1, "asked to let the data folder go");
    assert!(!presence::background_held(&root));
    assert!(!presence::foreground_held(&root), "let go as it ended");
    let _ = std::fs::remove_file(&socket);
    let _ = std::fs::remove_file(socket.with_extension("key"));
    let _ = std::fs::remove_dir_all(&root);
}
