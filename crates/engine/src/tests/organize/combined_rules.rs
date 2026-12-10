//! Rules whose conditions combine as a query's `where` does (all, any, not, nested; texts
//! compared as each says): added as rules are written now and as they were before, run on the
//! Inbox, and refused past the limits.

use mailcraft_model::organize::{CONDITION_DEPTH, Condition};

use super::*;

/// The senders of the Inbox's mail, in the sample mailbox.
fn inbox_senders(s: &mut Session) -> Vec<String> {
    s.folder_state("sample", "INBOX").messages.iter().map(|m| m.from.email.clone()).collect()
}

/// A rule's `where` runs on what it says: Zoe's storyboard mail moves, Sam's reply to it (whose
/// subject starts with "Re:") stays.
#[test]
fn a_combined_rule_runs_on_what_it_says() {
    let mut s = sample_session("rule-combined");
    let rule = json!({"name": "Storyboard, not replies", "where": {"if": "all", "of": [
        {"if": "subject", "value": "storyboard"},
        {"if": "not", "of": {"if": "subject", "value": "re:", "op": "startsWith"}},
    ]}, "actions": [{"do": "moveToRole", "value": "archive"}]});
    s.run("rules.add", &json!({ "rule": rule })).unwrap();
    assert_eq!(s.run("rules.run", &json!({"index": 0, "inbox": true})).unwrap()["matched"], 1);
    let senders = inbox_senders(&mut s);
    assert!(!senders.iter().any(|e| e == "zoe@studio.example"), "Zoe's moved: {senders:?}");
    assert!(senders.iter().any(|e| e == "sam@studio.example"), "the reply stays");
    let listed = s.run("rules.list", &json!({})).unwrap();
    assert_eq!(listed[0]["where"]["of"][1]["of"]["op"], "startsWith", "{listed}");
}

/// A rule written as rules were before their conditions combined (a list, and whether all or
/// any of it) is added and runs as it did.
#[test]
fn a_rule_written_before_runs_as_it_did() {
    let mut s = sample_session("rule-before");
    let rule = json!({"name": "Sam or Ana", "conditions": [{"if": "from", "value": "sam@"}, {"if": "from", "value": "ana@"}], "matchAll": false, "actions": [{"do": "moveToRole", "value": "archive"}]});
    s.run("rules.add", &json!({ "rule": rule })).unwrap();
    assert_eq!(s.rules[0].filter, Condition::Any { of: vec![Condition::from("sam@"), Condition::from("ana@")] });
    assert_eq!(s.run("rules.run", &json!({"index": 0, "inbox": true})).unwrap()["matched"], 2);
    let senders = inbox_senders(&mut s);
    assert!(!senders.iter().any(|e| e.starts_with("sam@") || e.starts_with("ana@")), "{senders:?}");
}

/// Conditions nested past the limit are refused, and nothing's added. A rule that looks at
/// nothing is kept, as it was before, and matches nothing: rules once saved never stop the
/// rest from being saved.
#[test]
fn rules_past_the_limits_are_refused() {
    let mut s = sample_session("rule-limits");
    let mut deep = json!({"if": "bulk"});
    for _ in 0..CONDITION_DEPTH {
        deep = json!({"if": "not", "of": deep});
    }
    let refused = s.run("rules.add", &json!({"rule": {"name": "Deep", "where": deep, "actions": [{"do": "flag"}]}}));
    assert!(matches!(&refused, Err(CmdError::Params(m)) if m.contains("nest too deep")), "{refused:?}");
    assert!(s.rules.is_empty());
    s.run("rules.add", &json!({"rule": {"name": "Nothing", "conditions": [], "actions": [{"do": "flag"}]}})).unwrap();
    s.run("rules.add", &json!({"rule": {"name": "Bulk", "where": {"if": "bulk"}, "actions": [{"do": "flag"}]}})).unwrap();
    assert_eq!(s.rules.len(), 2);
    assert_eq!(s.run("rules.run", &json!({"index": 0, "inbox": true})).unwrap()["matched"], 0);
}

/// Gap 24: a rule on any header by its name. Adding it tells the sync to keep that header on the
/// list's entries (ahead of anything queued, and again only when the names change, or as
/// MailCraft starts); mail arriving with it kept matches as it comes, mail without it doesn't;
/// mail already there is looked at in its source kept here when the rules run now. A name that
/// isn't one, or more names than are kept, is refused.
#[test]
fn a_rule_on_a_header_by_its_name() {
    let mut s = sample_session("rule-header");
    s.take_jobs();
    let alerts = json!({"name": "Acme alerts", "where": {"if": "header", "name": "X-Mailer", "value": "acme", "op": "contains"},
        "actions": [{"do": "moveToRole", "value": "archive"}]});
    s.run("rules.add", &json!({ "rule": alerts })).unwrap();
    let jobs = s.take_jobs();
    assert!(matches!(jobs.first(), Some(Job::KeepHeaders { names }) if names == &["x-mailer"]), "{jobs:?}");
    let same = json!({"name": "Off", "enabled": false, "where": {"if": "headerExists", "name": "x-mailer"}, "actions": [{"do": "flag"}]});
    s.run("rules.add", &json!({ "rule": same })).unwrap();
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::KeepHeaders { .. })), "the same names: not said again");

    // Mail arriving, its header kept by the sync: the rule moves it as it comes.
    s.take_new_mail();
    let store = s.store.clone().unwrap();
    let arriving = |uid: u32, subject: &str, mailer: Option<&str>| {
        let mut m = mailcraft_model::Summary::clone(&store.load_folder("sample", "INBOX").unwrap().messages[0]);
        m.key.uid = uid;
        m.subject = subject.into();
        m.message_id = format!("{uid}@monitor.example");
        m.date = NOW;
        m.headers = mailer.map(|v| vec![("x-mailer".to_string(), v.to_string())]).unwrap_or_default();
        m.headers_read = if mailer.is_some() { "x-mailer".into() } else { String::new() };
        m
    };
    file_in(&mut s, arriving(960, "Disk almost full", Some("Acme Monitor 2")), None);
    file_in(&mut s, arriving(961, "Lunch?", Some("Studio Mail")), None);
    let inbox = |s: &mut Session| s.folder_state("sample", "INBOX").messages.iter().map(|m| m.subject.clone()).collect::<Vec<_>>();
    assert!(!inbox(&mut s).contains(&"Disk almost full".to_string()), "moved as it came");
    assert!(s.folder_state("sample", "Archive").messages.iter().any(|m| m.subject == "Disk almost full"));
    assert!(inbox(&mut s).contains(&"Lunch?".to_string()), "another mailer's stays");

    // Mail that came before the rule asked for the header: its entry hasn't it, its source has.
    let raw = b"From: Acme Monitor <alerts@monitor.example>\r\nTo: riley@studio.example\r\nSubject: Backup done\r\n\
X-Mailer: Acme Monitor 2\r\nMessage-ID: <962@monitor.example>\r\n\r\nAll fine.\r\n";
    let mut before = arriving(962, "Backup done", None);
    before.date = NOW - 86_400;
    file_in(&mut s, before, Some(raw));
    assert!(inbox(&mut s).contains(&"Backup done".to_string()), "nothing kept to look at as it came");
    assert_eq!(s.run("rules.run", &json!({"index": 0, "inbox": true})).unwrap()["matched"], 1);
    assert!(!inbox(&mut s).contains(&"Backup done".to_string()), "run now: read from its source");

    // A name that isn't one, and more names than are kept.
    let bad = json!({"name": "Bad", "where": {"if": "headerExists", "name": "X Mailer:"}, "actions": [{"do": "flag"}]});
    let refused = s.run("rules.add", &json!({ "rule": bad }));
    assert!(matches!(&refused, Err(CmdError::Params(m)) if m.contains("header name")), "{refused:?}");
    let many: Vec<Value> =
        (0..=mailcraft_model::organize::KEPT_HEADER_NAMES).map(|i| json!({"if": "headerExists", "name": format!("X-{i}")})).collect();
    let refused = s.run("rules.add", &json!({"rule": {"name": "Many", "where": {"if": "any", "of": many}, "actions": [{"do": "flag"}]}}));
    assert!(matches!(&refused, Err(CmdError::Params(m)) if m.contains("headers by name")), "{refused:?}");

    // As MailCraft starts again: the sync is told before anything else.
    let mut again = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    let jobs = again.take_jobs();
    assert!(matches!(jobs.first(), Some(Job::KeepHeaders { names }) if names == &["x-mailer"]), "{jobs:?}");
}

/// Gap 24: a rule on a header goes to a rules file and comes back as it was, the sync told of
/// its header on the computer it comes to; a file whose header name isn't one is refused whole.
#[test]
fn a_header_rule_goes_to_a_file_and_back() {
    let mut s = sample_session("rule-header-io");
    let rule = json!({"name": "Not spam", "where": {"if": "all", "of": [
        {"if": "header", "name": "X-Spam-Status", "value": "no", "op": "startsWith"},
        {"if": "headerExists", "name": "X-Mailer"},
    ]}, "actions": [{"do": "flag"}]});
    s.run("rules.add", &json!({ "rule": rule })).unwrap();
    let file = s.store.as_ref().unwrap().root().join("headers.mailcraft-rules");
    s.run("rules.export", &json!({"path": file.to_string_lossy()})).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"headerExists\"") && text.contains("X-Spam-Status"), "{text}");

    let mut other = sample_session("rule-header-io-2");
    other.run("rules.import", &json!({"path": file.to_string_lossy()})).unwrap();
    assert_eq!(other.rules, s.rules);
    let jobs = other.take_jobs();
    assert!(matches!(jobs.first(), Some(Job::KeepHeaders { names }) if names == &["x-mailer", "x-spam-status"]), "{jobs:?}");

    std::fs::write(&file, text.replace("X-Spam-Status", "X-Spam Status:")).unwrap();
    assert!(other.run("rules.import", &json!({"path": file.to_string_lossy(), "replace": true})).is_err());
    assert_eq!(other.rules, s.rules, "a bad file changes nothing");
}

/// Gap 24: rules that couldn't be saved (the disk full) still run as they are, so the sync is
/// told the headers they name all the same; told nothing, it kept none till MailCraft started
/// again, as saving the same names later says nothing new.
#[test]
fn a_header_rule_not_saved_still_has_its_header_kept() {
    let mut s = sample_session("rule-header-unsaved");
    let doc = s.store.as_ref().unwrap().root().join("rules.json");
    let _ = std::fs::remove_file(&doc);
    std::fs::create_dir_all(doc.join("in-the-way")).unwrap();
    s.take_jobs();
    let rule = json!({"name": "Acme", "where": {"if": "header", "name": "X-Mailer", "value": "acme"}, "actions": [{"do": "flag"}]});
    let failed = s.run("rules.add", &json!({ "rule": rule }));
    assert!(matches!(&failed, Err(CmdError::Failed(m)) if m.contains("couldn't be saved")), "{failed:?}");
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::KeepHeaders { names } if names == &["x-mailer"])), "{jobs:?}");
}

/// Gap 24: a rule on a header's absence acts only on mail whose header was read and is missing.
/// Mail whose entry wasn't read for it (listed without headers, as Graph's and EWS's listings,
/// and not downloaded) is neither: the rule leaves it, as it leaves it under the header's
/// presence. It moved all of it.
#[test]
fn a_rule_on_a_missing_header_leaves_mail_whose_header_wasnt_read() {
    let mut s = sample_session("rule-header-not");
    let rule = json!({"name": "Not automatic", "where": {"if": "not", "of": {"if": "headerExists", "name": "X-Auto-Response-Suppress"}},
        "actions": [{"do": "moveToRole", "value": "archive"}]});
    s.run("rules.add", &json!({ "rule": rule })).unwrap();
    s.take_new_mail();
    let store = s.store.clone().unwrap();
    let arriving = |uid: u32, subject: &str, read: &str| {
        let mut m = mailcraft_model::Summary::clone(&store.load_folder("sample", "INBOX").unwrap().messages[0]);
        m.key.uid = uid;
        m.subject = subject.into();
        m.message_id = format!("{uid}@out.example");
        m.date = NOW;
        m.headers_read = read.into();
        m
    };
    file_in(&mut s, arriving(970, "Listed without headers", ""), None);
    file_in(&mut s, arriving(971, "Read, and missing", "x-auto-response-suppress"), None);
    let inbox: Vec<String> = s.folder_state("sample", "INBOX").messages.iter().map(|m| m.subject.clone()).collect();
    assert!(inbox.contains(&"Listed without headers".to_string()), "not known: left as it is");
    assert!(!inbox.contains(&"Read, and missing".to_string()), "known missing: moved");
    // Run now reads the header from the sources kept here: those without it move; the one not
    // downloaded stays, its header still not known.
    assert!(s.run("rules.run", &json!({"index": 0, "inbox": true})).unwrap()["matched"].as_u64() > Some(0));
    let inbox: Vec<String> = s.folder_state("sample", "INBOX").messages.iter().map(|m| m.subject.clone()).collect();
    assert_eq!(inbox, ["Listed without headers"]);
}

/// Gap 24: **Run now** reads a message's source for the headers rules name only when its entry
/// wasn't read for them, and no more than [`RUN_NOW_SOURCES`] sources a run, on the window's
/// thread: an Inbox of thousands kept here froze the window while it read every one, each time.
/// How many more there were is said.
#[test]
fn run_now_reads_few_sources_for_headers() {
    use mailcraft_model::MessageKey;

    use crate::session::RUN_NOW_SOURCES;
    let mut s = sample_session("rule-header-reads");
    let rule = json!({"name": "Spam", "where": {"if": "headerExists", "name": "X-Spam-Flag"}, "actions": [{"do": "flag"}]});
    s.run("rules.add", &json!({ "rule": rule })).unwrap();
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder("sample", "INBOX").unwrap();
    let first = mailcraft_model::Summary::clone(&st.messages[0]);
    let raw = b"From: a@example.com\r\nSubject: Old\r\n\r\nHello.\r\n";
    // An entry the sync read for the header, its source kept: never read again.
    let listed = mailcraft_model::Summary { key: MessageKey { uid: 5000, ..first.key.clone() }, headers_read: "x-spam-flag".into(), ..first.clone() };
    store.write_body(&listed.key, raw).unwrap();
    st.messages.insert(0, listed.into());
    for i in 0..RUN_NOW_SOURCES + 5 {
        let key = MessageKey { uid: 6000 + u32::try_from(i).unwrap(), ..first.key.clone() };
        store.write_body(&key, raw).unwrap();
        st.messages.push(mailcraft_model::Summary { key, message_id: format!("{i}@old.example"), ..first.clone() }.into());
    }
    store.save_folder("sample", "INBOX", &st).unwrap();
    s.apply(Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    let to_read = s.folder_state("sample", "INBOX").messages.iter().filter(|m| !m.header_read("x-spam-flag") && store.has_body(&m.key)).count();
    let reads = store.reads();
    let ran = s.run("rules.run", &json!({"index": 0, "inbox": true})).unwrap();
    assert_eq!(store.reads() - reads, RUN_NOW_SOURCES as u64, "no more than that read");
    assert_eq!(ran["headersUnread"], to_read - RUN_NOW_SOURCES, "{ran}");
}
