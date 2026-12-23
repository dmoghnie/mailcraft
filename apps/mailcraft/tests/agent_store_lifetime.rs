//! The real database helper follows one desktop owner, including abrupt owner exit.
#![cfg(any(target_os = "macos", target_os = "linux"))]

use mailcraft_agent_store::unix_worker::Client;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_mailcraft");

#[test]
#[ignore = "disposable desktop owner launched by the lifecycle test"]
fn desktop_owner() {
    let root = std::path::PathBuf::from(std::env::var_os("MAILCRAFT_TEST_STORE_OWNER").unwrap());
    let mut client = Client::open(Path::new(EXE), &root.join("agent-store"), None).unwrap();
    // Waited for as the window waits: a first start unpacks PostgreSQL and makes the database,
    // minutes of work on a busy computer.
    client.start("local.ready", Duration::from_secs(60), || true).unwrap();
    let credential = root.join("fixture-session.json");
    let session: Value = if credential.exists() {
        serde_json::from_slice(&std::fs::read(&credential).unwrap()).unwrap()
    } else {
        let session = client.call("agents.sessionCreate", &json!({})).unwrap()["value"].clone();
        let mut set = session.clone();
        set["key"] = json!("marker");
        set["value"] = json!("still here");
        client.call("agents.scratchWrite", &set).unwrap();
        let limits = json!({"Limits":{"session":session["session"],"run":32,"agent":64}});
        client.call("local.storage", &limits).unwrap();
        set["value"] = json!("x".repeat(64));
        assert_eq!(client.call("agents.scratchWrite", &set).unwrap_err().kind(), std::io::ErrorKind::StorageFull);
        set["credential"] = json!("invalid");
        assert_eq!(client.call("agents.scratchWrite", &set).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
        std::fs::write(credential, serde_json::to_vec(&session).unwrap()).unwrap();
        session
    };
    for next in std::io::stdin().lock().lines() {
        let command = next.unwrap();
        if command == "quit" {
            break;
        }
        assert_eq!(command, "read");
        let mut read = session.clone();
        read["key"] = json!("marker");
        assert_eq!(client.call("agents.scratchRead", &read).unwrap()["value"]["value"], "still here");
        std::fs::write(root.join("read.complete"), []).unwrap();
    }
}

struct Owner(Child);

impl Owner {
    fn start(root: &Path) -> Self {
        std::fs::create_dir_all(root).unwrap();
        Self(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "desktop_owner", "--ignored"])
                .env("MAILCRAFT_TEST_STORE_OWNER", root)
                // The helper keeps its PostgreSQL runtime in the user's cache folder: this test's
                // own, never the one the MailCraft installed here keeps its in.
                .env("HOME", root.with_file_name("home"))
                .env("XDG_CACHE_HOME", root.with_file_name("home").join("cache"))
                .stdin(Stdio::piped())
                .spawn()
                .unwrap(),
        )
    }

    fn read(&mut self, root: &Path) {
        let done = root.join("read.complete");
        if done.exists() {
            std::fs::remove_file(&done).unwrap();
        }
        writeln!(self.0.stdin.as_mut().unwrap(), "read").unwrap();
        let until = Instant::now() + Duration::from_secs(120);
        while !done.exists() {
            assert!(self.0.try_wait().unwrap().is_none(), "owner exited before reading");
            assert!(Instant::now() < until, "timed out reading fixture");
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.0.stdin.take();
        let _ = self.0.wait();
    }
}

#[test]
fn quitting_or_killing_one_owner_closes_its_server_and_preserves_its_data() {
    let temp = std::env::temp_dir().join(format!("mc-store-lifetime-{}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&temp).unwrap();
    let a = temp.join("a");
    let b = temp.join("b");
    let mut other = Owner::start(&b);
    other.read(&b);
    for crash in [false, true] {
        let mut owner = Owner::start(&a);
        owner.read(&a);
        let lock = a.join("agent-store/postmaster.pid");
        assert!(lock.exists());
        if crash {
            owner.0.kill().unwrap();
        }
        drop(owner);
        let until = Instant::now() + Duration::from_secs(15);
        while lock.exists() {
            assert!(Instant::now() < until, "the departed owner's PostgreSQL server survived");
            std::thread::sleep(Duration::from_millis(25));
        }
        other.read(&b);
    }
    let mut reopened = Owner::start(&a);
    reopened.read(&a);
    drop(reopened);
    drop(other);
    std::fs::remove_dir_all(temp).unwrap();
}
