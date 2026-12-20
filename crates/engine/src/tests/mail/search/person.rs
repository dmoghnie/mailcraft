//! Engine tests: everything with one person (issue #178).

use super::*;

use mailcraft_model::{EmailAddress, Folder, MessageKey, Summary};

fn addr(name: &str, email: &str) -> EmailAddress {
    EmailAddress { name: name.into(), email: email.into() }
}

/// One account (`me@studio.example`) whose mail with Pat Example is: their message in the Inbox
/// (a file, a link and a signature), a copy of it in the Archive, the user's answer in Sent with
/// Lee on copy, and their offer in Junk; and a message with no one of them in it.
fn pats_mailbox() -> Session {
    let store = Store::memory();
    store.save_accounts(&[mailcraft_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    let folder = |path: &str, role: FolderRole| Folder { account: "a1".into(), path: path.into(), role, selectable: true, ..Default::default() };
    store
        .save_folders(
            "a1",
            &[
                folder("INBOX", FolderRole::Inbox),
                folder("Sent", FolderRole::Sent),
                folder("Archive", FolderRole::Archive),
                folder("Junk", FolderRole::Junk),
            ],
        )
        .unwrap();
    let pat = addr("Pat Example", "Pat@Far.example");
    let me = addr("Me", "me@studio.example");
    let theirs = "From: Pat Example <Pat@Far.example>\r\nTo: me@studio.example\r\nSubject: The cut\r\nMessage-ID: <p1@far.example>\r\n\
        MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\n\
        The second cut is at https://share.example/cut-2 for you.\r\n\r\n-- \r\nPat Example\r\nTel +44 20 7946 0958\r\nhttps://pat.example/portfolio\r\n\
        --b\r\nContent-Type: application/pdf; name=\"notes.pdf\"\r\nContent-Disposition: attachment; filename=\"notes.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n--b--\r\n";
    let answer = "From: Me <me@studio.example>\r\nTo: Pat Example <pat@far.example>\r\nCc: Lee <lee@far.example>\r\nSubject: Re: The cut\r\n\r\nLooks good, Pat.\r\n";
    let summary = |folder: &str, uid: u32, id: &str, subject: &str, from: EmailAddress, to: Vec<EmailAddress>, ago: i64| Summary {
        key: MessageKey { account: "a1".into(), folder: folder.into(), validity: 1, uid },
        message_id: id.into(),
        subject: subject.into(),
        from,
        to,
        date: NOW - ago,
        has_attachments: subject == "The cut",
        ..Default::default()
    };
    let mut answer_summary = summary("Sent", 1, "p2@studio.example", "Re: The cut", me.clone(), vec![addr("Pat Example", "pat@far.example")], 60);
    answer_summary.in_reply_to = "p1@far.example".into();
    answer_summary.cc = vec![addr("Lee", "lee@far.example")];
    let folders: Vec<(&str, Vec<(Summary, Option<&str>)>)> = vec![
        (
            "INBOX",
            vec![
                (summary("INBOX", 1, "p1@far.example", "The cut", pat.clone(), vec![me.clone()], 3_600), Some(theirs)),
                (summary("INBOX", 2, "x1@else.example", "Lunch", addr("Kim", "kim@else.example"), vec![me.clone()], 120), None),
            ],
        ),
        ("Sent", vec![(answer_summary, Some(answer))]),
        ("Archive", vec![(summary("Archive", 1, "p1@far.example", "The cut", pat.clone(), vec![me.clone()], 3_600), Some(theirs))]),
        ("Junk", vec![(summary("Junk", 1, "j1@far.example", "A prize", pat, vec![me], 30), None)]),
    ];
    for (path, list) in folders {
        let mut st = mailcraft_store::FolderState { validity: 1, ..Default::default() };
        for (m, raw) in list {
            if let Some(raw) = raw {
                store.write_body(&m.key, raw.as_bytes()).unwrap();
            }
            st.messages.push(m.into());
        }
        mailcraft_model::sort_newest_first(&mut st.messages);
        store.save_folder("a1", path, &st).unwrap();
    }
    let mut s = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    s
}

/// Their mail in every folder but Junk, once each, by conversation; the file, the links and the
/// signature's details from what's on this computer; the others on it, never the user.
#[test]
fn everything_with_someone_from_their_mail() {
    let mut s = pats_mailbox();
    let a = s.person_activity(" PAT@far.example ");
    assert_eq!(a.email, "pat@far.example");
    assert_eq!(a.name, "Pat Example", "the name their mail gives, with no contact");
    assert_eq!(a.contact, None);
    assert_eq!(a.message_count(), 2, "the Archive's copy once, the Junk not, Kim's lunch not");
    assert_eq!(a.threads.len(), 1);
    let subjects: Vec<&str> = a.threads[0].messages.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, ["Re: The cut", "The cut"], "the newest first");
    assert_eq!(a.threads[0].subject, "The cut");
    let files: Vec<(&str, bool)> = a.files.iter().map(|f| (f.name.as_str(), f.from_them)).collect();
    assert_eq!(files, [("notes.pdf", true)]);
    assert_eq!(a.files[0].key.folder, "INBOX");
    let links: Vec<&str> = a.links.iter().map(|l| l.url.as_str()).collect();
    assert_eq!(links, ["https://share.example/cut-2", "https://pat.example/portfolio"]);
    assert_eq!(a.found.phones, ["+44 20 7946 0958"]);
    assert_eq!(a.found.websites, ["https://pat.example/portfolio"]);
    let people: Vec<(&str, usize)> = a.people.iter().map(|p| (p.email.as_str(), p.count)).collect();
    assert_eq!(people, [("lee@far.example", 1)], "not the user, not them");
    assert_eq!(a.not_downloaded, 0);
    assert!(!a.cut_short);

    // Narrowed: the mail as a search does, the rest by words.
    let r = a.refined("from:pat");
    assert_eq!(r.message_count(), 1);
    assert_eq!(r.threads[0].messages[0].subject, "The cut");
    let r = a.refined("portfolio");
    assert_eq!(r.links.len(), 1);
    assert!(r.files.is_empty() && r.people.is_empty());
    assert_eq!(r.message_count(), 1, "the message the link is in");
    assert_eq!(a.refined("  ").message_count(), 2, "an empty search narrows nothing");
    // A word of a message's text its summary doesn't have: found in the text read; a file's name.
    let r = a.refined("second");
    assert_eq!((r.message_count(), r.threads[0].messages[0].subject.as_str()), (1, "The cut"));
    assert_eq!(a.refined("notes").message_count(), 1, "by its file's name");
    assert_eq!(a.refined("attachment:notes").message_count(), 1);
    assert_eq!(a.refined("attachment:second").message_count(), 0, "a word of the text isn't a file's name");
    assert_eq!(a.refined("-attachment:second").message_count(), 2);
    assert_eq!(a.refined("nowhere-word").message_count(), 0);

    // Someone with no mail, and no address at all.
    let none = s.person_activity("nobody@nowhere.example");
    assert_eq!((none.message_count(), none.name.as_str()), (0, "nobody@nowhere.example"));
    assert_eq!(s.person_activity("not an address").message_count(), 0);
}

/// The names it's searched by are those its files are listed by, a PDF its text refers to and one
/// with a name made up included, and a forwarded message's files'; not a picture the text shows.
#[test]
fn everything_with_someone_by_its_files_and_those_forwarded() {
    const LOGO: &str = "Content-Type: image/png; name=\"logo.png\"\r\nContent-ID: <logo>\r\nContent-Disposition: inline\r\n\r\nx";
    const PLAN: &str = "Content-Type: application/pdf; name=\"plan.pdf\"\r\nContent-ID: <plan>\r\nContent-Disposition: inline\r\n\r\nx";
    const NAMELESS: &str = "Content-Type: application/pdf\r\nContent-Disposition: attachment\r\n\r\nx";
    const FORWARDED: &str = "Content-Type: message/rfc822\r\n\r\nFrom: Ana <ana@far.example>\r\nSubject: Last quarter\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/mixed; boundary=\"in\"\r\n\r\n--in\r\nContent-Type: text/plain\r\n\r\nSee it.\r\n--in\r\n\
        Content-Type: application/pdf; name=\"invoice.pdf\"\r\nContent-Disposition: attachment\r\n\r\nx\r\n--in--";
    let mut s = pats_mailbox();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let raw = format!(
        "From: Pat Example <pat@far.example>\r\nSubject: The cut\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n\
         --b\r\nContent-Type: text/html\r\n\r\n<p>Hi <img src=\"cid:logo\"><a href=\"cid:plan\">Plan</a></p>\r\n--b\r\n{LOGO}\r\n--b\r\n{PLAN}\r\n--b\r\n{NAMELESS}\r\n--b\r\n{FORWARDED}\r\n--b--\r\n"
    );
    s.store.as_ref().unwrap().write_body(&key, raw.as_bytes()).unwrap();
    let a = s.person_activity("pat@far.example");
    assert_eq!(a.refined("attachment:invoice").message_count(), 1, "in the message forwarded");
    assert_eq!(a.refined("attachment:logo").message_count(), 0, "shown in the text");
    let names: Vec<&str> = a.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!((names.len(), names[0]), (3, "plan.pdf"), "{names:?}");
    for name in names {
        let r = a.refined(&format!("attachment:\"{name}\""));
        assert_eq!((r.message_count(), r.files.len()), (1, 1), "{name}");
    }
}

/// A message nested deeper, or of more parts, than the search box reads still has its own text
/// and files: a word, or a name, it doesn't have is known to be missing.
#[test]
fn everything_with_someone_knows_what_a_message_hasnt() {
    let mut s = pats_mailbox();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let deep: String = (0..9).map(|i| format!("Content-Type: multipart/mixed; boundary=\"n{i}\"\r\n\r\n--n{i}\r\n")).collect();
    let many: String = (0..1_100)
        .map(|i| format!("--b\r\nContent-Type: application/pdf; name=\"page{i}.pdf\"\r\nContent-Disposition: attachment\r\n\r\nx\r\n"))
        .collect();
    for raw in [
        format!("Subject: The cut\r\nMIME-Version: 1.0\r\n{deep}Content-Type: text/plain\r\n\r\nHello there.\r\n"),
        format!(
            "Subject: The cut\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n\
             --b\r\nContent-Type: text/plain\r\n\r\nHello there.\r\n{many}--b--\r\n"
        ),
    ] {
        s.store.as_ref().unwrap().write_body(&key, raw.as_bytes()).unwrap();
        let a = s.person_activity("pat@far.example");
        assert_eq!(a.refined("from:pat -body:absent").message_count(), 1);
        assert_eq!(a.refined("from:pat -attachment:absent").message_count(), 1);
        assert_eq!(a.refined("from:pat -attachment:page1099").message_count(), usize::from(a.files.is_empty()));
    }
}

/// `attachment:` narrows the files by their names too, as it does the mail.
#[test]
fn everything_with_someone_narrows_the_files_by_attachment() {
    let mut s = pats_mailbox();
    let mut a = s.person_activity("pat@far.example");
    let other = crate::PersonFile { name: "Q3 plan.xlsx".into(), index: 1, ..a.files[0].clone() };
    a.files.push(other);
    let names = |q: &str| a.refined(q).files.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
    assert_eq!(names("attachment:notes"), ["notes.pdf"]);
    assert_eq!(names("attachment:\"q3 plan\""), ["Q3 plan.xlsx"]);
    assert_eq!(names("-attachment:notes"), ["Q3 plan.xlsx"]);
    assert_eq!(names("attachment:notes,plan"), ["notes.pdf", "Q3 plan.xlsx"]);
    assert_eq!(names("second attachment:notes"), ["notes.pdf"], "the word is for the mail");
    assert!(names("attachment:absent").is_empty());
    // What else a term asks is asked of the file's own message.
    assert_eq!(names("attachment:notes OR (from:pat attachment:plan)"), ["notes.pdf", "Q3 plan.xlsx"]);
    assert_eq!(names("attachment:notes OR (from:kim attachment:plan)"), ["notes.pdf"]);
    // With none asked for, as before.
    assert_eq!(names("plan"), ["Q3 plan.xlsx"]);
    assert_eq!(names("from:pat").len(), 2);
}

/// In the sample mailbox: Zoe's two conversations (one with Sam's answer, one in the Archive),
/// her file, the meeting she organises, Sam beside her; her contact, whose phone isn't offered
/// again.
#[test]
fn everything_with_zoe_in_the_sample() {
    let mut s = sample_session("person_zoe");
    let a = s.person_activity("Zoe@Studio.example");
    assert_eq!(a.name, "Zoe Park");
    assert!(a.contact.is_some(), "her contact");
    let subjects: Vec<&str> = a.threads.iter().map(|t| t.subject.as_str()).collect();
    assert_eq!(subjects, ["Storyboard review on Thursday", "Kick-off notes"]);
    assert_eq!(a.threads[0].messages.len(), 2, "Sam's answer to her in her conversation");
    assert!(a.files.iter().any(|f| f.name == "colour-key.png" && f.from_them));
    let meetings: Vec<(&str, bool)> = a.meetings.iter().map(|m| (m.summary.as_str(), m.theirs)).collect();
    assert_eq!(meetings, [("Storyboard review", true)]);
    let people: Vec<&str> = a.people.iter().map(|p| p.email.as_str()).collect();
    assert_eq!(people, ["sam@studio.example"], "not Riley, the user");
    assert!(a.found.phones.is_empty());

    // Sam is a guest of that meeting, not its organiser.
    let sam = s.person_activity("sam@studio.example");
    assert!(sam.meetings.iter().any(|m| m.summary == "Storyboard review" && !m.theirs));
    assert!(a.refined("kick-off").threads.iter().all(|t| t.subject == "Kick-off notes"));
    // The end of her message's text, past its preview.
    let r = a.refined("consistent");
    assert_eq!(r.message_count(), 1);
    assert_eq!(r.threads[0].messages[0].from.email, "zoe@studio.example");
    assert_eq!(a.refined("kick-off").threads.len(), 1);
}

/// One account whose Inbox has `n` messages from Pat (uid 1 the oldest, an hour apart), each
/// downloaded, with nothing of its text in its summary; the oldest says `oldest`, the second
/// oldest `older`.
fn pats_long_mailbox(name: &str, n: u32, oldest: &str, older: &str) -> Session {
    let store = temp(name);
    store.save_accounts(&[mailcraft_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    store
        .save_folders("a1", &[Folder { account: "a1".into(), path: "INBOX".into(), role: FolderRole::Inbox, selectable: true, ..Default::default() }])
        .unwrap();
    let mut st = mailcraft_store::FolderState { validity: 1, ..Default::default() };
    for uid in 1..=n {
        let word = match uid {
            1 => oldest,
            2 => older,
            _ => "nothing much",
        };
        let raw = format!(
            "From: Pat Example <pat@far.example>\r\nTo: me@studio.example\r\nSubject: Week {uid}\r\nMessage-ID: <w{uid}@far.example>\r\n\r\nThis week: {word}.\r\n"
        );
        let m = Summary {
            key: MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid },
            message_id: format!("w{uid}@far.example"),
            subject: format!("Week {uid}"),
            from: addr("Pat Example", "pat@far.example"),
            to: vec![addr("Me", "me@studio.example")],
            date: NOW - i64::from(n + 1 - uid) * 3_600,
            ..Default::default()
        };
        store.write_body(&m.key, raw.as_bytes()).unwrap();
        st.messages.push(m.into());
    }
    mailcraft_model::sort_newest_first(&mut st.messages);
    store.save_folder("a1", "INBOX", &st).unwrap();
    let mut s = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    s
}

/// Their search finds a word in the text of every message of theirs here, not only the newest
/// read for files and links: from the account's index, as the mail search does (a message whose
/// source is gone since is still found by it); from the source of one not indexed yet.
#[test]
fn their_search_reads_all_their_mail_here() {
    let mut s = pats_long_mailbox("person_all_text", 305, "zanzibar", "quokka");
    let a = s.person_activity("pat@far.example");
    assert_eq!(a.message_count(), 305);
    assert_eq!(a.refined("zanzibar").message_count(), 0, "the text read at once is the newest messages'");
    let n = index_now(&s, "a1");
    indexed(&mut s, "a1", n);
    // The oldest's source gone: only the index has its words.
    s.store.as_ref().unwrap().remove_body(&MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 });
    let r = s.person_searched(&a, "zanzibar");
    assert_eq!(r.message_count(), 1);
    assert_eq!(r.threads[0].messages[0].subject, "Week 1");
    assert_eq!(s.person_searched(&a, "quokka").message_count(), 1);
    assert_eq!(s.person_searched(&a, "nowhere-word").message_count(), 0);
    // As the window steps it: the first result at once, the rest once it's done.
    let mut search = a.text_search("zanzibar").expect("words only the text has");
    assert!(a.text_search("Week").is_none(), "the summaries settle it");
    assert!(a.text_search(" ").is_none());
    let mut units = 0;
    while !s.person_search_step(&mut search) {
        units += 1;
        assert!(units < 1_000, "it ends");
    }
    assert_eq!(a.refined_with("zanzibar", Some(&search)).message_count(), 1);
    assert_eq!(a.refined_with("quokka", Some(&search)).message_count(), 0, "another search's finds aren't this one's");
    // The command too.
    let r = s.run("person.activity", &json!({"email": "pat@far.example", "query": "zanzibar"})).unwrap();
    assert_eq!(r["messages"], 1);
}

/// With no index yet, their older messages' sources are read for it.
#[test]
fn their_search_reads_sources_with_no_index() {
    let mut s = pats_long_mailbox("person_no_index", 305, "zanzibar", "quokka");
    let a = s.person_activity("pat@far.example");
    let mut search = a.text_search("zanzibar").unwrap();
    while !s.person_search_step(&mut search) {}
    assert_eq!(a.refined_with("zanzibar", Some(&search)).message_count(), 1);
    assert_eq!(search.unchecked(), 0);
}

/// A word past the part of a recent message's text kept with the files (its first 32,000
/// characters) is found too: that message's whole text is searched as an older one's is.
#[test]
fn their_search_reads_past_the_text_kept() {
    let long = format!("{}zanzibar", "lorem ipsum dolor\r\n".repeat(2_500));
    let mut s = pats_long_mailbox("person_long_text", 1, &long, "");
    let a = s.person_activity("pat@far.example");
    assert_eq!(a.texts.len(), 1, "read with the files");
    assert_eq!(a.refined("lorem").message_count(), 1, "what's kept is searched at once");
    assert_eq!(a.refined("zanzibar").message_count(), 0, "at once: only what's kept");
    assert_eq!(s.person_searched(&a, "zanzibar").message_count(), 1, "the whole text");
    assert_eq!(s.person_searched(&a, "lorem").message_count(), 1);
    assert_eq!(s.person_searched(&a, "nowhere-word").message_count(), 0);
}

/// Their signatures are read from the newest few of their messages with one, not only the
/// newest: each kind of detail from the newest signature that has it, so an older number isn't
/// offered beside the one they've changed it to, and a web address only an older one gives is.
#[test]
fn their_newest_signatures_give_their_details() {
    let store = Store::memory();
    store.save_accounts(&[mailcraft_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    store
        .save_folders("a1", &[Folder { account: "a1".into(), path: "INBOX".into(), role: FolderRole::Inbox, selectable: true, ..Default::default() }])
        .unwrap();
    let signed = [
        // The newest: their phone's short signature, the new number.
        (5, "Sent from the train.\r\n\r\n-- \r\nPat Example\r\nTel +44 20 7946 0111\r\n"),
        // No signature at all.
        (4, "Yes.\r\n"),
        // The old number, and their web address.
        (3, "See you then.\r\n\r\n-- \r\nPat Example\r\nTel +44 20 7946 0958\r\nhttps://pat.example/portfolio\r\n"),
        // An older web address.
        (2, "Hello.\r\n\r\n-- \r\nPat Example\r\nhttps://old.pat.example\r\n"),
    ];
    let mut st = mailcraft_store::FolderState { validity: 1, ..Default::default() };
    for (uid, body) in signed {
        let m = Summary {
            key: MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid },
            message_id: format!("s{uid}@far.example"),
            subject: format!("Note {uid}"),
            from: addr("Pat Example", "pat@far.example"),
            to: vec![addr("Me", "me@studio.example")],
            date: NOW - i64::from(10 - uid) * 3_600,
            ..Default::default()
        };
        let raw = format!("From: Pat Example <pat@far.example>\r\nTo: me@studio.example\r\nSubject: Note {uid}\r\n\r\n{body}");
        store.write_body(&m.key, raw.as_bytes()).unwrap();
        st.messages.push(m.into());
    }
    mailcraft_model::sort_newest_first(&mut st.messages);
    store.save_folder("a1", "INBOX", &st).unwrap();
    let mut s = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    let a = s.person_activity("pat@far.example");
    assert_eq!(a.found.phones, ["+44 20 7946 0111"], "the newest number, not the one it replaced");
    assert_eq!(a.found.websites, ["https://pat.example/portfolio"], "from an older signature, the newest that has one");
}

/// Someone writing from an address their contact doesn't have (another at her organisation): the
/// one contact with the name their mail gives is pointed out (to add the address to), never
/// joined by itself; not when two contacts have that name, nor for a name that doesn't say who
/// someone is.
#[test]
fn a_contact_with_their_name_is_pointed_out() {
    let mut s = sample_session("person_same_name");
    let zoe = s.contact_by_address("zoe@studio.example").map(|c| c.uid.clone()).unwrap();
    let deliver = |s: &mut Session, from: &str| {
        let raw = format!("From: {from}\r\nTo: riley@studio.example\r\nSubject: Hello\r\nMessage-ID: <{}@x>\r\n\r\nHi.\r\n", s.clock.now);
        let key = next_key(s, "sample", "INBOX");
        file_whole(s, key, raw.as_bytes());
        s.clock.now += 1;
    };
    deliver(&mut s, "\"Park, Zoe\" <zoe.park@studio.example>");
    let a = s.person_activity("zoe.park@studio.example");
    assert_eq!(a.contact, None);
    assert_eq!(a.same_name, Some(("sample".to_string(), zoe.clone())), "her name, in any order");
    assert_eq!(a.addresses, ["zoe.park@studio.example"], "not joined by itself");
    let r = s.run("person.activity", &json!({"email": "zoe.park@studio.example"})).unwrap();
    assert_eq!(r["sameName"]["uid"], json!(zoe));
    // Her own address: her contact, nothing to point out.
    assert_eq!(s.person_activity("zoe@studio.example").same_name, None);
    // A first name alone says too little.
    deliver(&mut s, "Zoe <zoe1@mail.example>");
    assert_eq!(s.person_activity("zoe1@mail.example").same_name, None);
    // Two contacts of that name: which one isn't known.
    let other = mailcraft_model::vcard::Card { name: "Zoe Park".into(), ..Default::default() };
    s.create_card(Some("sample"), other).unwrap();
    assert_eq!(s.person_activity("zoe.park@studio.example").same_name, None);
}

/// A contact's exact name on an address at a mail service, or at another organisation, is how
/// she's impersonated (issue #29): the reading pane warns of that sender, and their address is
/// never offered for her contact, where it would make the impersonator's mail look trusted. Her
/// name on another address at her own organisation still is.
#[test]
fn an_impersonators_address_is_not_offered_for_the_contact() {
    let mut s = sample_session("person_same_name_impersonated");
    let jane = mailcraft_model::vcard::Card {
        uid: "jane-director".into(),
        name: "Jane Director".into(),
        emails: vec![mailcraft_model::vcard::Typed { value: "jane@corp.example".into(), ..Default::default() }],
        ..Default::default()
    };
    s.create_card(Some("sample"), jane).unwrap();
    let deliver = |s: &mut Session, from: &str| {
        let raw = format!("From: {from}\r\nTo: riley@studio.example\r\nSubject: Wire\r\nMessage-ID: <{}@x>\r\n\r\nUrgent.\r\n", s.clock.now);
        let key = next_key(s, "sample", "INBOX");
        file_whole(s, key, raw.as_bytes());
        s.clock.now += 1;
    };
    for email in ["jane.director1984@gmail.com", "jane@corp-payments.example"] {
        deliver(&mut s, &format!("Jane Director <{email}>"));
        assert!(s.sender_warning(&addr("Jane Director", email)).is_some(), "the reading pane warns of {email}");
        assert_eq!(s.person_activity(email).same_name, None, "{email}");
        let r = s.run("person.activity", &json!({"email": email})).unwrap();
        assert!(r["sameName"].is_null(), "{email}: {r}");
    }
    // Another address at her organisation: no warning, and offered.
    deliver(&mut s, "Jane Director <j.director@corp.example>");
    assert!(s.sender_warning(&addr("Jane Director", "j.director@corp.example")).is_none());
    assert_eq!(s.person_activity("j.director@corp.example").same_name, Some(("sample".to_string(), "jane-director".to_string())));
}

/// A name made to look like a contact's is not taken for it: letters of another script drawn
/// like Latin ones, or digits drawn like letters, as the impersonation check reads them, don't
/// point the contact out; case, accents and the words' order still don't count.
#[test]
fn a_name_drawn_like_a_contacts_is_not_theirs() {
    let mut s = sample_session("person_same_name_lookalike");
    let zoe = s.contact_by_address("zoe@studio.example").map(|c| c.uid.clone()).unwrap();
    let deliver = |s: &mut Session, from: &str| {
        let raw = format!("From: {from}\r\nTo: riley@studio.example\r\nSubject: Hello\r\nMessage-ID: <{}@x>\r\n\r\nHi.\r\n", s.clock.now);
        let key = next_key(s, "sample", "INBOX");
        file_whole(s, key, raw.as_bytes());
        s.clock.now += 1;
    };
    // A Cyrillic о, and a zero.
    // At her organisation, where her own name would be pointed out.
    deliver(&mut s, "Z\u{043e}e Park <zoe.park@studio.example>");
    assert_eq!(s.person_activity("zoe.park@studio.example").same_name, None, "another script's letter");
    deliver(&mut s, "Z0e Park <zoe.p@studio.example>");
    assert_eq!(s.person_activity("zoe.p@studio.example").same_name, None, "a digit");
    deliver(&mut s, "=?utf-8?q?PARK_Zo=C3=AB?= <zp@studio.example>");
    assert_eq!(s.person_activity("zp@studio.example").same_name, Some(("sample".to_string(), zoe)), "case, accent and order");
}

/// Another contact with their name in a book that can't be changed (an organisation's shared
/// contacts) still leaves it unknown which of the two they are: neither is pointed out.
#[test]
fn a_namesake_in_a_read_only_book_leaves_it_unknown() {
    use mailcraft_model::pim::{BookInfo, DavSync, StoredCard};
    let mut s = sample_session("person_same_name_read_only");
    let raw = b"From: Zoe Park <zoe.park@studio.example>\r\nTo: riley@studio.example\r\nSubject: Hello\r\nMessage-ID: <ro@x>\r\n\r\nHi.\r\n";
    let key = next_key(&s, "sample", "INBOX");
    file_whole(&mut s, key, raw);
    assert!(s.person_activity("zoe.park@studio.example").same_name.is_some(), "one contact of that name");
    let card = mailcraft_model::vcard::Card { uid: "other-zoe".into(), name: "Zoe Park".into(), ..Default::default() };
    let mut books = s.pim.get("sample").unwrap().books.clone();
    books.push(BookInfo { id: "public:pc".into(), name: "Company contacts".into(), read_only: true, ctag: String::new() });
    let sync = DavSync {
        books: Some(books),
        cards: vec![StoredCard { book: "public:pc".into(), href: "public:other-zoe".into(), card, ..Default::default() }],
        synced_books: vec!["public:pc".into()],
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: "sample".into(), sync: Box::new(sync) });
    assert_eq!(s.person_activity("zoe.park@studio.example").same_name, None);
}

/// The command: each part's first `limit`, its count; an address it can't be is refused.
#[test]
fn the_person_command() {
    let mut s = sample_session("person_cmd");
    let r = s.run("person.activity", &json!({"email": "zoe@studio.example", "limit": 1})).unwrap();
    assert_eq!(r["name"], "Zoe Park");
    assert_eq!(r["messages"], 3);
    assert_eq!(r["threadCount"], 2);
    assert_eq!(r["threads"].as_array().unwrap().len(), 1, "the limit");
    assert_eq!(r["threads"][0]["subject"], "Storyboard review on Thursday");
    assert_eq!(r["meetings"][0]["theirs"], true);
    let r = s.run("person.activity", &json!({"email": "zoe@studio.example", "query": "kick-off"})).unwrap();
    assert_eq!(r["threadCount"], 1);
    assert!(matches!(s.run("person.activity", &json!({"email": "zoe"})), Err(CmdError::Params(_))));
    assert!(s.run("person.activity", &json!({})).is_err());
}

/// How long everything with someone takes on a mailbox the size of a real file's
/// ([`sample::big`]: 50,000 messages in 40 folders, on disk), for a sender of about a thousand of
/// them: gathered (on opening it), and narrowed (each letter typed in its search). Run in release
/// under the machine's lock: `cargo test --release -p mailcraft-engine --lib
/// measure_everything_with_someone -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement: run in release"]
fn measure_everything_with_someone() {
    use std::time::Instant;
    let store = temp("person_big");
    sample::big::generate(&store, NOW, sample::big::Shape::default()).unwrap();
    let mut s = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    for round in 0..3 {
        let t = Instant::now();
        let a = s.person_activity("member0@studio.example");
        let gathered = t.elapsed();
        let t = Instant::now();
        let r = a.refined("thank");
        let narrowed = t.elapsed();
        println!(
            "MEASURE round {round}: gathered {} messages, {} conversations, {} files in {:.1} ms; narrowed to {} in {:.1} ms",
            a.message_count(),
            a.threads.len(),
            a.files.len(),
            gathered.as_secs_f64() * 1000.0,
            r.message_count(),
            narrowed.as_secs_f64() * 1000.0
        );
    }
}
