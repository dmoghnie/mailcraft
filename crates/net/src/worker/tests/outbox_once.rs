//! A message sent from the Outbox goes out once, even when its files can't be taken out of the
//! Outbox (held by another program, a failing disk); and one refused for good isn't tried again
//! when the mark saying so can't be written.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Mutex as StdMutex;
use std::sync::mpsc;

use mailcraft_model::{Security, ServerConfig};
use mailcraft_store::OutboxItem;

use super::*;

/// What the SMTP server below took: each message's subject, and each recipient it refused.
#[derive(Default)]
struct Took {
    messages: Vec<String>,
    refused: Vec<String>,
    /// Done once, as the first message comes.
    meanwhile: Option<Box<dyn FnOnce() + Send>>,
}

/// An SMTP server on localhost taking any number of messages, refusing for good (550) the
/// recipients whose address starts with `refused@`.
fn smtp_server() -> (u16, Arc<StdMutex<Took>>) {
    smtp_server_holding(None)
}

/// [`smtp_server`], which with `hold` says when it has a whole message (its first sender) and
/// takes it only when told (its receiver): a send in flight, for as long as a test wants.
fn smtp_server_holding(hold: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>) -> (u16, Arc<StdMutex<Took>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let took = Arc::new(StdMutex::new(Took::default()));
    let t = took.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(s) = s else { return };
            let mut w = s.try_clone().unwrap();
            let mut r = BufReader::new(s);
            let _ = w.write_all(b"220 test ESMTP\r\n");
            let (mut line, mut data, mut subject) = (String::new(), false, String::new());
            while r.read_line(&mut line).unwrap_or(0) > 0 {
                let cmd = line.trim_end().to_string();
                let upper = cmd.to_ascii_uppercase();
                let answer: &[u8] = if data {
                    if let Some(s) = cmd.strip_prefix("Subject: ") {
                        subject = s.to_string();
                    }
                    if cmd == "." {
                        if let Some((whole, told)) = &hold {
                            let _ = whole.send(());
                            let _ = told.recv_timeout(Duration::from_secs(10));
                        }
                        data = false;
                        t.lock().unwrap().messages.push(std::mem::take(&mut subject));
                        b"250 queued\r\n"
                    } else {
                        b""
                    }
                } else if upper.starts_with("EHLO") {
                    b"250-test\r\n250 AUTH PLAIN\r\n"
                } else if upper.starts_with("AUTH") {
                    if let Some(meanwhile) = t.lock().unwrap().meanwhile.take() {
                        meanwhile();
                    }
                    b"235 ok\r\n"
                } else if upper.starts_with("RCPT TO:<REFUSED@") {
                    t.lock().unwrap().refused.push(cmd.clone());
                    b"550 no such user\r\n"
                } else if upper == "DATA" {
                    data = true;
                    b"354 go\r\n"
                } else if upper == "QUIT" {
                    let _ = w.write_all(b"221 bye\r\n");
                    break;
                } else {
                    b"250 ok\r\n"
                };
                let _ = w.write_all(answer);
                line.clear();
            }
        }
    });
    (port, took)
}

fn queue(store: &Store, id: u64, to: &str, subject: &str) {
    let raw = format!("From: me@example.com\r\nTo: {to}\r\nSubject: {subject}\r\nMessage-ID: <{id}@example.com>\r\n\r\nhi\r\n");
    let item = OutboxItem {
        id,
        from: "me@example.com".into(),
        recipients: vec![to.into()],
        sent_folder: Some("Sent".into()),
        queued: i64::try_from(id).unwrap(),
        ..Default::default()
    };
    store.outbox_add("a1", &item, raw.as_bytes()).unwrap();
}

/// A worker for the account on these servers, as a new start of MailCraft makes one.
fn worker(pool: &Pool, store: &Store, imap: u16, smtp: u16) -> Worker {
    let acc = AccountConfig {
        id: "a1".into(),
        email: "me@example.com".into(),
        username: "me@example.com".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: smtp, security: Security::None },
        ..Default::default()
    };
    Worker::new(acc, Auth::shared("pw"), store.clone(), pool.sink.clone(), SyncOptions::default())
}

fn subjects(took: &StdMutex<Took>) -> Vec<String> {
    took.lock().unwrap().messages.clone()
}

fn in_sent(st: &Arc<std::sync::Mutex<crate::fake::State>>) -> usize {
    st.lock().unwrap().mailbox("Sent").unwrap().msgs.len()
}

/// Sent, but its two files can't be removed: it leaves the Outbox all the same, and neither
/// the next flush nor the next start sends it again. Its files go once they can.
#[test]
fn a_sent_message_whose_files_cant_be_removed_isnt_sent_again() {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    let (smtp, took) = smtp_server();
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    queue(&store, 7, "ana@example.com", "Held");
    store.fail(None, Some("outbox/7.json|outbox/7.eml"));
    let mut w = worker(&pool, &store, imap, smtp);
    w.flush_outbox();
    assert_eq!(subjects(&took), ["Held"]);
    assert_eq!(in_sent(&st), 1, "its copy filed");
    w.flush_outbox();
    assert_eq!(subjects(&took), ["Held"], "sent once");
    assert!(store.outbox("a1").is_empty(), "out of the Outbox: {:?}", store.outbox("a1"));
    worker(&pool, &store, imap, smtp).flush_outbox();
    assert_eq!(subjects(&took), ["Held"], "sent once, after a new start too");
    assert_eq!(in_sent(&st), 1);
    // The files can go now: the next flush takes them.
    store.fail(None, None);
    queue(&store, 8, "ana@example.com", "Next");
    worker(&pool, &store, imap, smtp).flush_outbox();
    assert_eq!(subjects(&took), ["Held", "Next"]);
    assert!(store.outbox("a1").is_empty());
    assert!(store.outbox_raw("a1", 7).is_none(), "its source removed");
    assert_eq!(in_sent(&st), 2);
}

/// Nothing in the Outbox can be changed at all: this run of MailCraft doesn't send it again,
/// and says the message is still there.
#[test]
fn a_sent_message_nothing_can_take_out_isnt_sent_again_while_running() {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    let (smtp, took) = smtp_server();
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    queue(&store, 7, "ana@example.com", "Stuck");
    store.fail(None, Some("outbox/7.json|outbox/7.eml|outbox/7.gone"));
    let mut w = worker(&pool, &store, imap, smtp);
    w.flush_outbox();
    w.flush_outbox();
    assert_eq!(subjects(&took), ["Stuck"], "sent once");
    let mut said = Vec::new();
    while let Some(e) = pool.wait(Duration::from_millis(100)) {
        said.push(e);
    }
    assert!(said.iter().any(|e| matches!(e, Event::Notice { message, .. } if message.contains("Outbox"))), "{said:?}");
    assert_eq!(said.iter().filter(|e| matches!(e, Event::Sent { id: 7, .. })).count(), 1, "{said:?}");
}

/// Refused for good, and the mark saying so can't be written: not tried again by this run.
#[test]
fn a_refused_message_whose_mark_cant_be_written_isnt_tried_again() {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    let (smtp, took) = smtp_server();
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    queue(&store, 7, "refused@example.com", "Refused");
    store.fail(None, Some("outbox/7.json"));
    let mut w = worker(&pool, &store, imap, smtp);
    w.flush_outbox();
    w.flush_outbox();
    assert_eq!(took.lock().unwrap().refused.len(), 1, "asked once");
    assert!(subjects(&took).is_empty());
    assert_eq!(store.outbox("a1").len(), 1, "it waits in the Outbox to be changed");
}

/// Refused for good is a mark of its own, not words in its error: the error says only what the
/// server said, and one marked so (or kept so by an earlier MailCraft, in its error's words)
/// isn't tried again, whatever its error says.
#[test]
fn a_refused_message_is_marked_so_and_left() {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    let (smtp, took) = smtp_server();
    let store = Store::memory();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    queue(&store, 7, "refused@example.com", "Refused");
    worker(&pool, &store, imap, smtp).flush_outbox();
    let item = store.outbox("a1").remove(0);
    assert!(item.refused, "{item:?}");
    assert!(item.error.as_deref().is_some_and(|e| !e.starts_with("refused") && e.contains("no such user")), "{item:?}");
    // Marked, whatever its error says: left.
    for (id, error) in [(8, None), (9, Some("refused: sending failed: 550 no such user"))] {
        queue(&store, id, "ana@example.com", "Marked");
        let mut item = store.outbox("a1").into_iter().find(|i| i.id == id).unwrap();
        item.error = error.map(str::to_string);
        item.refused = error.is_none();
        store.outbox_update("a1", &item).unwrap();
    }
    worker(&pool, &store, imap, smtp).flush_outbox();
    assert_eq!(took.lock().unwrap().refused.len(), 1, "asked once");
    assert!(subjects(&took).is_empty(), "{:?}", subjects(&took));
    assert_eq!(store.outbox("a1").len(), 3);
}

/// The first test through a real server on this computer, by hand: GreenMail's SMTP and IMAP
/// (any password), `MAILCRAFT_REAL_OUTBOX="23025 23143"`. Delivered once to the recipient, one
/// copy in Sent.
#[test]
#[ignore = "needs real SMTP and IMAP servers in MAILCRAFT_REAL_OUTBOX"]
fn real_outbox_sends_once() {
    let Some((smtp, imap)) = std::env::var("MAILCRAFT_REAL_OUTBOX").ok().and_then(|v| {
        let mut p = v.split_whitespace().map(|p| p.parse::<u16>().ok());
        Some((p.next()??, p.next()??))
    }) else {
        eprintln!("MAILCRAFT_REAL_OUTBOX isn't set: skipped");
        return;
    };
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let subject = format!("Outbox once {}", std::process::id());
    let to = format!("ana{}@example.com", std::process::id());
    queue(&store, 7, &to, &subject);
    store.fail(None, Some("outbox/7.json|outbox/7.eml"));
    let mut w = worker(&pool, &store, imap, smtp);
    w.flush_outbox();
    w.flush_outbox();
    worker(&pool, &store, imap, smtp).flush_outbox();
    let found = |user: &str, folder: &str| {
        let cfg = ServerConfig { host: "127.0.0.1".into(), port: imap, security: Security::None };
        let mut c = crate::imap::Client::connect(&cfg).unwrap();
        c.login(user, "pw").unwrap();
        c.select(folder, true).unwrap();
        c.uid_search(&format!("SUBJECT \"{subject}\"")).unwrap().len()
    };
    // GreenMail delivers at once.
    assert_eq!(found(&to, "INBOX"), 1, "delivered once");
    assert_eq!(found("me@example.com", "Sent"), 1, "one copy in Sent");
    assert!(store.outbox("a1").is_empty());
}

/// A message held in the Outbox keeps its ask for delivery reports: when it goes, what came of
/// the ask is said after it went (this server offers none); one that asked nothing says nothing.
#[test]
fn a_held_message_keeps_its_ask_for_delivery_reports() {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    let (smtp, took) = smtp_server();
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    queue(&store, 7, "ana@example.com", "Plain");
    queue(&store, 8, "ana@example.com", "Tracked");
    let mut item = store.outbox("a1").into_iter().find(|i| i.id == 8).unwrap();
    item.dsn = Some(mailcraft_model::DsnAsk { envid: "mc.l1.1".into(), success: true, ret_headers: true });
    store.outbox_update("a1", &item).unwrap();
    worker(&pool, &store, imap, smtp).flush_outbox();
    assert_eq!(subjects(&took), ["Plain", "Tracked"]);
    let mut said = Vec::new();
    while let Some(e) = pool.wait(Duration::from_millis(100)) {
        said.push(e);
    }
    let reports: Vec<(u64, bool)> =
        said.iter().filter_map(|e| if let Event::DeliveryReports { id, offered, .. } = e { Some((*id, *offered)) } else { None }).collect();
    assert_eq!(reports, [(8, false)], "{said:?}");
    let sent = said.iter().position(|e| matches!(e, Event::Sent { id: 8, .. }));
    let reported = said.iter().position(|e| matches!(e, Event::DeliveryReports { .. }));
    assert!(sent.is_some() && sent < reported, "{said:?}");
}

/// Work in the background lets the data folder go to the window (or the window to it) with a
/// message being sent from the Outbox: the server has it, and hasn't said it took it. The process
/// letting go waits for that send ([`crate::worker::wait_for_sends`]) before it ends, so the one
/// taking over finds the message sent, and doesn't send it again.
#[test]
fn a_send_in_flight_as_the_data_folder_is_handed_over_isnt_sent_again() {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    let (whole_tx, whole) = mpsc::channel();
    let (take, take_rx) = mpsc::channel();
    let (smtp, took) = smtp_server_holding(Some((whole_tx, take_rx)));
    let store = Store::memory();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    queue(&store, 7, "ana@example.com", "Handed over");
    let mut letting_go = worker(&pool, &store, imap, smtp);
    let sending = std::thread::spawn(move || letting_go.flush_outbox());
    whole.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(store.outbox_in_use(), "a message is being sent");
    assert!(!crate::worker::wait_for_sends(&store, Duration::from_millis(100)), "not sent yet");
    let taken = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let _ = take.send(());
    });
    assert!(crate::worker::wait_for_sends(&store, Duration::from_secs(10)), "the send ended");
    // The process taking over sends what the Outbox has.
    worker(&pool, &store, imap, smtp).flush_outbox();
    sending.join().unwrap();
    taken.join().unwrap();
    assert_eq!(subjects(&took), ["Handed over"], "sent once");
    assert!(store.outbox("a1").is_empty());
}

/// A message sent straight away (not from the Outbox) goes on the account's second connection.
/// Handed over while it's being sent, the process letting go waits for it too
/// ([`crate::worker::wait_for_sends`]): cut off by `exec`, it would be lost or sent with no copy
/// in Sent Items, and the session never told it went.
#[test]
fn a_send_on_the_second_connection_is_waited_for_at_a_hand_over() {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    let (whole_tx, whole) = mpsc::channel();
    let (take, take_rx) = mpsc::channel();
    let (smtp, took) = smtp_server_holding(Some((whole_tx, take_rx)));
    let store = Store::memory();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut quick = worker(&pool, &store, imap, smtp);
    let raw = b"From: me@example.com\r\nTo: ana@example.com\r\nSubject: Straight away\r\nMessage-ID: <9@example.com>\r\n\r\nhi\r\n".to_vec();
    let send = Job::Send {
        account: "a1".into(),
        id: 9,
        raw,
        from: "me@example.com".into(),
        recipients: vec!["ana@example.com".into()],
        sent_folder: Some("Sent".into()),
        dsn: None,
    };
    let sending = std::thread::spawn(move || quick.send_quick(send));
    whole.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(store.outbox_in_use(), "a message is being sent");
    assert!(!crate::worker::wait_for_sends(&store, Duration::from_millis(100)), "not sent yet");
    let _ = take.send(());
    assert!(crate::worker::wait_for_sends(&store, Duration::from_secs(10)), "the send ended");
    sending.join().unwrap();
    assert_eq!(subjects(&took), ["Straight away"]);
    assert_eq!(in_sent(&st), 1, "its copy filed before the hand-over");
}

/// Found in the thirty-third review: an account moved to Microsoft Graph keeps its id and its
/// Outbox, which the IMAP connection still at work went on sending over SMTP (so some went
/// twice), and marked refused for what its server said. It leaves the Outbox alone.
#[test]
fn the_outbox_of_an_account_moved_is_left_to_its_new_connection() {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    // Moved before its turn to send, and as it sends the first, which its server takes or refuses.
    for (at_work, first) in [(false, "ana@example.com"), (true, "ana@example.com"), (true, "refused@example.com")] {
        let (smtp, took) = smtp_server();
        let store = Store::memory();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let waiting = move |store: &Store| {
            queue(store, 7, first, "First");
            queue(store, 8, "ana@example.com", "Second");
        };
        waiting(&store);
        let mut w = worker(&pool, &store, imap, smtp);
        let moves = {
            let store = store.clone();
            move || {
                store.remove_account("a1").unwrap();
                waiting(&store);
            }
        };
        if at_work {
            took.lock().unwrap().meanwhile = Some(Box::new(moves));
        } else {
            moves();
        }
        w.flush_outbox();
        let refused = took.lock().unwrap().refused.len();
        let went = at_work && first == "ana@example.com";
        assert_eq!((refused, subjects(&took)), (usize::from(at_work && !went), if went { vec!["First".to_string()] } else { Vec::new() }));
        let left: Vec<_> = store.outbox("a1").iter().map(|i| (i.id, i.refused, i.attempts)).collect();
        assert_eq!(left, if went { vec![(8, false, 0)] } else { vec![(7, false, 0), (8, false, 0)] }, "{at_work}");
        assert!(!pool.rx.try_iter().any(|(e, _)| matches!(e, Event::SendFailed { .. } | Event::Queued { .. })), "{at_work}");
    }
}

/// Found in the thirty-fourth review: the message being sent as its account moved, or as its
/// connection was started again, was sent by the new connection too. It's the old one's, and
/// goes once, though the move puts it back in the Outbox after it went. One that didn't go is
/// anyone's again.
#[test]
fn a_message_being_sent_is_left_to_the_connection_sending_it() {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    let ((smtp, took), (next, took_next)) = (smtp_server(), smtp_server());
    let store = Store::memory();
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut connection = |smtp| {
        let mut w = worker(&pool, &store, imap, smtp);
        w = Worker::with(w.acc, w.auth, pool.shared("a1"));
        w
    };
    queue(&store, 7, "ana@example.com", "First");
    queue(&store, 8, "ana@example.com", "Second");
    // No server to take it: still to be sent, by any.
    connection(1).flush_outbox();
    let (mut old, mut new) = (connection(smtp), connection(next));
    took.lock().unwrap().meanwhile = Some(Box::new(move || new.flush_outbox()));
    old.flush_outbox();
    assert_eq!((subjects(&took), subjects(&took_next)), (vec!["First".to_string()], vec!["Second".to_string()]));
    assert!(store.outbox("a1").is_empty());
    queue(&store, 7, "ana@example.com", "First");
    connection(next).flush_outbox();
    assert_eq!(subjects(&took_next), ["Second"], "gone already");
}
