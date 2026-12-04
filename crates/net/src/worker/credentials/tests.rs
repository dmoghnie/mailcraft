use std::sync::Arc;

use mailcraft_store::Store;

use super::super::{Auth, Pool, SyncOptions, Worker};
use super::*;

/// Found in review: the password just given was kept for signing in only when the account's lock
/// on it could be had whole, unlike everywhere else it's taken: after a thread panicked holding
/// it, the account signed in with no password, and nothing said why.
#[test]
fn a_password_given_is_kept_after_a_thread_panicked_holding_the_lock() {
    let store = Store::memory();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let acc = AccountConfig { id: "a1".into(), ..Default::default() };
    let mut w = Worker::new(acc, Auth::shared(""), store, pool.sink.clone(), SyncOptions::default());
    w.creds = Some(Arc::new(MemoryCredentials::default()));
    w.keychain = Some(Some("pw".into()));
    let held = w.auth.clone();
    let _ = std::thread::spawn(move || {
        let _held = held.lock();
        panic!("a thread panicking with the lock held");
    })
    .join();
    assert!(w.auth.is_poisoned());
    assert!(w.settle_password());
    assert_eq!(w.auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner).secret, "pw");
}

/// An account at `port` on this computer, as the fake IMAP server knows it (password `pw`);
/// nothing is sent, and its calendars were looked for today (no address looked up for them).
fn on_this_computer(store: &Store, port: u16) -> AccountConfig {
    use mailcraft_model::{Security, ServerConfig};
    crate::fakes::fake_dav::looked_for_today(store, "a1");
    let at = |port| ServerConfig { host: "127.0.0.1".into(), port, security: Security::None };
    AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: at(port),
        smtp: at(1),
        ..Default::default()
    }
}

fn start(pool: &mut Pool, account: &AccountConfig, password: &str) {
    let password = Some(mailcraft_model::job::Secret(password.into()));
    pool.submit(mailcraft_model::Job::Start { account: account.clone(), password });
}

fn status(e: &mailcraft_model::Event, f: impl Fn(&mailcraft_model::SyncStatus) -> bool) -> bool {
    matches!(e, mailcraft_model::Event::Status { account, status } if account == "a1" && f(status))
}

/// A password typed into Sign in again went into the keychain before the server was asked, so a
/// mistyped one, refused, had already replaced the one kept there, which may have been right (a
/// server refuses a good one at times, after connections time out).
#[test]
fn a_password_given_is_kept_once_the_server_takes_it() {
    use mailcraft_model::SyncStatus;
    let st = crate::fake::State::new();
    let port = crate::fake::serve_tcp(&st);
    let store = Store::memory();
    let account = on_this_computer(&store, port);
    let creds = Arc::new(MemoryCredentials::default());
    // The one kept before the password was changed on the server.
    creds.set(&account, "old").unwrap();
    let mut pool = Pool::new(store, creds.clone());

    start(&mut pool, &account, "typo");
    crate::waiting::until(&pool, "the password refused", |e| status(e, |s| matches!(s, SyncStatus::NeedsPassword { .. })));
    assert_eq!(creds.get(&account).as_deref(), Some("old"), "a password the server refused replaced the one kept");

    start(&mut pool, &account, "pw");
    crate::waiting::until(&pool, "online", |e| status(e, |s| matches!(s, SyncStatus::Online { .. })));
    assert_eq!(creds.get(&account).as_deref(), Some("pw"), "the password the server took isn't kept");
    pool.submit(mailcraft_model::Job::Remove { account: "a1".into() });
}

/// With none kept yet (a new account), the password given is kept at once: there's nothing it
/// could replace, and kept only once a server that can't be reached yet took it, the account
/// would ask for it again after MailCraft was closed.
#[test]
fn a_password_given_with_none_kept_is_kept_at_once() {
    use mailcraft_model::SyncStatus;
    let port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    let store = Store::memory();
    let account = on_this_computer(&store, port);
    let creds = Arc::new(MemoryCredentials::default());
    let mut pool = Pool::new(store, creds.clone());

    start(&mut pool, &account, "pw");
    crate::waiting::until(&pool, "no server there", |e| status(e, |s| !matches!(s, SyncStatus::Connecting)));
    assert_eq!(creds.get(&account).as_deref(), Some("pw"));
    pool.submit(mailcraft_model::Job::Remove { account: "a1".into() });
}

/// A store where keeping a sign-in is chosen, as a portable copy's (issue #260): what was asked
/// of it, in order.
#[derive(Default)]
struct Choosing {
    asked: Mutex<Vec<String>>,
    remembered: Mutex<HashMap<String, bool>>,
    kept: MemoryCredentials,
}

impl Choosing {
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Credentials for Choosing {
    fn get(&self, account: &AccountConfig) -> Option<String> {
        self.asked.lock().unwrap().push("get".into());
        self.kept.get(account)
    }
    fn set(&self, account: &AccountConfig, password: &str) -> std::result::Result<(), String> {
        self.asked.lock().unwrap().push(format!("set {password}"));
        self.kept.set(account, password)
    }
    fn delete(&self, account: &AccountConfig) {
        self.kept.delete(account);
    }
    fn get_smtp(&self, _: &AccountConfig) -> Option<String> {
        None
    }
    fn set_smtp(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
        Ok(())
    }
    fn delete_smtp(&self, _: &AccountConfig) {}
    fn remember(&self, account: &AccountConfig, on: bool) {
        self.asked.lock().unwrap().push(format!("remember {on}"));
        self.remembered.lock().unwrap().insert(account.id.clone(), on);
    }
    fn remembered(&self, account: &AccountConfig) -> Option<bool> {
        Some(self.remembered.lock().unwrap().get(&account.id).copied().unwrap_or(false))
    }
}

/// Everything the pool says within a moment.
fn said(pool: &Pool) -> Vec<mailcraft_model::Event> {
    std::iter::from_fn(|| pool.wait(std::time::Duration::from_millis(50))).collect()
}

/// Issue #260: the choice to keep a sign-in reaches the store before the password it's for, and
/// one found kept is said, so the box asking for it again starts ticked; one held for the run
/// alone says nothing.
#[test]
fn keeping_a_sign_in_is_chosen_before_it_is_given() {
    let store = Store::memory();
    let creds = Arc::new(Choosing::default());
    let mut pool = Pool::new(store.clone(), creds.clone());
    // Working offline, the start is kept on this thread, where the order can be read.
    pool.submit(mailcraft_model::Job::WorkOffline { on: true });
    let acc = AccountConfig { id: "a1".into(), ..Default::default() };
    pool.submit(mailcraft_model::Job::Remember { account: acc.clone(), on: true });
    pool.submit(mailcraft_model::Job::Start { account: acc.clone(), password: Some(mailcraft_model::job::Secret("pw".into())) });
    assert_eq!(creds.asked(), ["remember true", "set pw"]);
    let _ = said(&pool);

    // At the next start, read from where it was kept: said.
    let start = |pool: &Pool| {
        let mut w = Worker::new(acc.clone(), Auth::shared(""), store.clone(), pool.sink.clone(), SyncOptions::default());
        w.creds = Some(creds.clone());
        w.keychain = Some(None);
        assert!(w.settle_password());
        assert_eq!(w.auth.lock().unwrap().secret, "pw");
    };
    start(&pool);
    let events = said(&pool);
    assert!(events.iter().any(|e| matches!(e, mailcraft_model::Event::Remembered { account } if account == "a1")), "{events:?}");

    // Held for the run alone: nothing said.
    pool.submit(mailcraft_model::Job::Remember { account: acc.clone(), on: false });
    start(&pool);
    let events = said(&pool);
    assert!(!events.iter().any(|e| matches!(e, mailcraft_model::Event::Remembered { .. })), "{events:?}");
}
