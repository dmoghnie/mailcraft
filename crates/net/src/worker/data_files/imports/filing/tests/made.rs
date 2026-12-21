//! Fork issue 228: messages MailCraft made (a document its AI files as a message) go into a
//! server's folder as read mail, each on its own day.

use mailcraft_mime::{Filed, OutAttachment, filed_message, is_filed_address};
use mailcraft_model::job::MadeMail;

use super::*;

/// 9 October 2026 at noon.
const NINTH: i64 = 1_791_547_200;

/// A scanned letter filed as a message, with Message-ID `id`.
fn letter(id: &str, subject: &str) -> MadeMail {
    let filed = Filed {
        source: "PostScan Mail".into(),
        id: "197299".into(),
        subject: subject.into(),
        body: "Scanned on arrival.\n".into(),
        date: NINTH,
        to: None,
        file: OutAttachment { name: "197299.pdf".into(), mime: "application/pdf".into(), data: b"%PDF-1.4 scan".to_vec(), content_id: String::new() },
    };
    MadeMail { id: id.into(), raw: filed_message(&filed, id).unwrap(), date: NINTH }
}

/// A pool signed in to the server `st`.
fn online(name: &str, st: &std::sync::Arc<std::sync::Mutex<State>>) -> (Pool, Store) {
    let store = crate::fake::store(name);
    crate::fakes::fake_dav::looked_for_today(&store, "a1");
    let mut pool = Pool::new(store.clone(), std::sync::Arc::new(MemoryCredentials::default()));
    pool.opts.prefetch = 0;
    let account = AccountConfig { smtp: no_smtp(), ..imap_account("a1", serve_tcp(st)) };
    pool.submit(Job::Start { account, password: Some(Secret("pw".into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    (pool, store)
}

/// On an IMAP account each goes to the server's folder as it was made, with its file and the
/// header, read; the folder is read again, where it's dated its own day; each is answered for
/// by its Message-ID.
#[test]
fn made_mail_goes_into_a_server_folder_read_and_dated() {
    let st = State::new();
    let (mut pool, store) = online("filing-made", &st);
    let mail = vec![letter("one@filed.mailcraft.invalid", "Statement"), letter("two@filed.mailcraft.invalid", "Receipt")];
    let sent: Vec<Vec<u8>> = mail.iter().map(|m| m.raw.clone()).collect();
    pool.submit(Job::FileMade { account: "a1".into(), folder: "Archive".into(), mail });
    let seen = until(&pool, "filed", |e| matches!(e, Event::MadeFiled { .. }));
    let Some(Event::MadeFiled { done, failed, folder, .. }) = seen.last() else { panic!() };
    assert_eq!(
        (done.as_slice(), failed.len(), folder.as_str()),
        (&["one@filed.mailcraft.invalid".to_string(), "two@filed.mailcraft.invalid".to_string()][..], 0, "Archive")
    );
    {
        let s = st.lock().unwrap();
        let archive = s.boxes.iter().find(|b| b.name == "Archive").unwrap();
        assert_eq!(archive.msgs.iter().map(|m| m.raw.clone()).collect::<Vec<_>>(), sent, "as they were made");
        assert!(archive.msgs.iter().all(|m| m.flags.iter().any(|f| f == "\\Seen") && !m.flags.iter().any(|f| f == "\\Draft")), "as read mail");
        let raw = &archive.msgs[0].raw;
        assert!(raw.starts_with(b"X-MailCraft-Filed: postscan-mail; id=197299\r\n"));
        let p = mailcraft_mime::parse(raw).unwrap();
        let file = mailcraft_mime::attachment_out(raw, p.attachments[0].index).unwrap();
        assert_eq!((file.name.as_str(), file.data.as_slice()), ("197299.pdf", &b"%PDF-1.4 scan"[..]));
    }
    let kept = store.load_folder("a1", "Archive").unwrap();
    assert_eq!(kept.messages.len(), 2, "the folder read again");
    assert!(kept.messages.iter().all(|m| m.date == NINTH && m.flags.seen && is_filed_address(&m.from.email)), "{:?}", kept.messages);
}

/// A server that won't keep the day a message came on still takes it, asked again without it;
/// one that takes none is named with why, and nothing says it went.
#[test]
fn made_mail_a_server_wont_take_is_said() {
    let st = State::new();
    st.lock().unwrap().refuse_appends = Some("-Oct-2026");
    let (mut pool, _) = online("filing-made-undated", &st);
    pool.submit(Job::FileMade { account: "a1".into(), folder: "Archive".into(), mail: vec![letter("one@filed.mailcraft.invalid", "Statement")] });
    let seen = until(&pool, "filed", |e| matches!(e, Event::MadeFiled { .. }));
    assert!(matches!(seen.last(), Some(Event::MadeFiled { done, failed, .. }) if done.len() == 1 && failed.is_empty()), "{seen:?}");
    assert_eq!(st.lock().unwrap().boxes.iter().find(|b| b.name == "Archive").unwrap().msgs.len(), 1, "sent with its day first, then without");

    st.lock().unwrap().refuse_appends = Some("Archive");
    pool.submit(Job::FileMade { account: "a1".into(), folder: "Archive".into(), mail: vec![letter("two@filed.mailcraft.invalid", "Receipt")] });
    let seen = until(&pool, "refused", |e| matches!(e, Event::MadeFiled { .. }));
    let Some(Event::MadeFiled { done, failed, .. }) = seen.last() else { panic!() };
    assert!(done.is_empty() && failed.len() == 1 && failed[0].0 == "two@filed.mailcraft.invalid", "{failed:?}");
    assert_eq!(st.lock().unwrap().boxes.iter().find(|b| b.name == "Archive").unwrap().msgs.len(), 1);
}
