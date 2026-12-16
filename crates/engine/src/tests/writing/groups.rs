//! Issue #321: a distribution group in a message's To, Cc or Bcc, as Outlook's: known to be one
//! once the account's server says (asked once per address, as it's put in), and expanded into
//! its people in its place, one level at a time.

use mailcraft_model::pim::GroupMember;

use super::*;

mod editing;

/// The sample session with an Exchange account writing a message to `to`; the account's id.
fn writing(name: &str, to: &str) -> (Session, String) {
    let mut s = sample_session(name);
    let p = json!({"email": "riley@contoso.example", "password": "pw", "username": "CONTOSO\\riley", "ews": "mail.contoso.example"});
    let account = s.run("account.add", &p).unwrap()["account"].as_str().unwrap().to_string();
    s.run("mail.new", &json!({"account": account})).unwrap();
    s.run("compose.update", &json!({"to": to})).unwrap();
    s.take_jobs();
    (s, account)
}

/// The addresses the session asked the server about.
fn asked(s: &mut Session) -> Vec<String> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::ExpandGroups { addresses, .. } => Some(addresses),
            _ => None,
        })
        .flatten()
        .collect()
}

fn member(name: &str, email: &str, group: bool) -> GroupMember {
    GroupMember { name: name.into(), email: email.into(), group, person: !group }
}

fn to(s: &Session) -> String {
    s.compose.as_ref().map(|c| c.to.clone()).unwrap_or_default()
}

#[test]
fn a_group_in_to_is_found_and_expanded_in_its_place() {
    let (mut s, account) = writing("group-expand", "Zoe Park <zoe@studio.example>; Everyone <All@contoso.example>; dan@contoso.example; still typ");
    s.tick();
    // The addresses typed whole, each once; what's still being typed isn't one yet.
    assert_eq!(asked(&mut s), ["zoe@studio.example", "all@contoso.example", "dan@contoso.example"]);
    s.tick();
    assert!(asked(&mut s).is_empty(), "asked once");
    let everyone = vec![
        member("Dan Ito", "dan@contoso.example", false),
        member("Post, production", "post@contoso.example", true),
        member("Bob Stone", "bob@contoso.example", false),
    ];
    s.apply(Event::GroupsExpanded {
        account: account.clone(),
        groups: vec![("zoe@studio.example".into(), None), ("all@contoso.example".into(), Some(everyone)), ("dan@contoso.example".into(), None)],
        error: None,
    });
    assert_eq!(s.recipient_group("all@contoso.example").map(<[GroupMember]>::len), Some(3));
    assert!(s.recipient_group("zoe@studio.example").is_none());
    // Not a group: refused, the box as it was.
    assert!(s.run("compose.expandGroup", &json!({"field": "to", "address": "zoe@studio.example"})).is_err());
    assert!(s.run("compose.expandGroup", &json!({"field": "cc", "address": "all@contoso.example"})).is_err(), "not in Cc");
    let r = s.run("compose.expandGroup", &json!({"field": "to", "address": "all@contoso.example"})).unwrap();
    assert_eq!(r["people"], 2, "Dan is in To already");
    assert_eq!(
        to(&s),
        "Zoe Park <zoe@studio.example>; \"Post, production\" <post@contoso.example>; Bob Stone <bob@contoso.example>; dan@contoso.example; still typ"
    );
    // The group inside it is asked about in turn, and expanded the same way.
    s.tick();
    assert_eq!(asked(&mut s), ["post@contoso.example", "bob@contoso.example"]);
    let post = vec![member("Bob Stone", "bob@contoso.example", false), member("Carol Reyes", "carol@contoso.example", false)];
    s.apply(Event::GroupsExpanded { account, groups: vec![("post@contoso.example".into(), Some(post))], error: None });
    s.run("compose.expandGroup", &json!({"field": "to", "address": "post@contoso.example"})).unwrap();
    assert_eq!(
        to(&s),
        "Zoe Park <zoe@studio.example>; Carol Reyes <carol@contoso.example>; Bob Stone <bob@contoso.example>; dan@contoso.example; still typ"
    );
}

#[test]
fn only_an_exchange_message_asks_and_a_failure_is_asked_again_later() {
    let (mut s, account) = writing("group-ask-again", "all@contoso.example; ");
    s.tick();
    assert_eq!(asked(&mut s), ["all@contoso.example"]);
    s.apply(Event::GroupsExpanded { account, groups: Vec::new(), error: Some("offline".into()) });
    s.tick();
    assert!(asked(&mut s).is_empty(), "not at once");
    s.clock.now += 61;
    s.tick();
    assert_eq!(asked(&mut s), ["all@contoso.example"], "a minute on");
    // From the sample's own account (no Exchange): nothing asked.
    let mut s = sample_session("group-no-exchange");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "all@contoso.example; "})).unwrap();
    s.take_jobs();
    s.tick();
    assert!(asked(&mut s).is_empty());
    assert!(s.run("compose.expandGroup", &json!({"field": "to", "address": "all@contoso.example"})).is_err());
}

/// Gap 25: contact groups in an address book (a card with members: addresses, and other cards
/// by their UIDs, a group among them).
mod contact_groups {
    use mailcraft_model::pim::{LOCAL, StoredCard};
    use mailcraft_model::vcard::{Card, Typed};

    use super::*;

    fn person(uid: &str, name: &str, email: &str) -> StoredCard {
        let emails = vec![Typed { value: email.into(), kind: String::new() }];
        StoredCard { book: LOCAL.into(), card: Card { uid: uid.into(), name: name.into(), emails, ..Default::default() }, ..Default::default() }
    }

    fn group(uid: &str, name: &str, members: &[&str]) -> StoredCard {
        let mut extra = vec!["KIND:group".to_string()];
        extra.extend(members.iter().map(|m| format!("MEMBER:{m}")));
        StoredCard { book: LOCAL.into(), card: Card { uid: uid.into(), name: name.into(), extra, ..Default::default() }, ..Default::default() }
    }

    /// An account that sends, its address book holding Family (Ana, Ben by address alone, and
    /// Kids, a group with Cy and Family itself in it) and Kids.
    fn with_groups(name: &str) -> (Session, String) {
        let mut s = sample_session(name);
        let id = s.run("account.add", &json!({"email": "dana@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
        let p = s.pim_mut(&id);
        p.cards.push(person("ana", "Ana Lima", "ana@x.example"));
        p.cards.push(person("ben", "Ben Ode", "ben@x.example"));
        p.cards.push(person("cy", "Cy Nunes", "cy@x.example"));
        p.cards.push(group("urn:uuid:fam-1", "Family", &["urn:uuid:ana", "mailto:ben@x.example", "urn:uuid:kids"]));
        p.cards.push(group("kids", "Kids", &["urn:uuid:cy", "urn:uuid:fam-1", "mailto:ana@x.example"]));
        s.take_jobs();
        (s, id)
    }

    fn family(s: &Session) -> String {
        s.contact_groups_named("fam", 5).first().map(|(a, _)| a.to_string()).expect("Family suggested")
    }

    #[test]
    fn a_group_is_suggested_and_listed_with_how_many_are_in_it() {
        let (mut s, id) = with_groups("contact-group-suggest");
        let found = s.run("contacts.suggest", &json!({"query": "fam"})).unwrap();
        let first = &found[0];
        assert_eq!((first["name"].as_str(), first["group"].as_bool()), (Some("Family"), Some(true)));
        assert_eq!(first["address"], "Family <group:urn:uuid:fam-1>");
        // By a word of its name too; a person's name isn't a group's.
        assert_eq!(s.contact_groups_named("kid", 5).len(), 1);
        assert!(s.contact_groups_named("ana", 5).is_empty());
        let listed = s.run("contact.addressBook", &json!({"source": "people"})).unwrap();
        let groups: Vec<(&str, u64)> = listed
            .as_array()
            .unwrap()
            .iter()
            .filter(|x| x["group"] == true)
            .map(|x| (x["name"].as_str().unwrap(), x["people"].as_u64().unwrap()))
            .collect();
        assert_eq!(groups, [("Family", 3), ("Kids", 3)]);
        // Only the address books that hold them list them.
        assert!(s.contact_groups_listed(&format!("book:{id}:elsewhere"), "").is_empty());
        assert!(s.contact_groups_listed("directory", "").is_empty());
    }

    #[test]
    fn a_group_in_to_is_shown_as_one_and_expanded_with_the_groups_inside_it() {
        let (mut s, id) = with_groups("contact-group-expand");
        s.run("mail.new", &json!({"account": id})).unwrap();
        let fam = family(&s);
        s.run("compose.update", &json!({"to": format!("ben@x.example; {fam}; dee@y.example; ")})).unwrap();
        assert_eq!(s.recipient_group_sizes().get("group:urn:uuid:fam-1"), Some(&3));
        // Asked for on every frame: not walked again until the boxes or the address books change.
        s.pim_mut(&id).cards.push(person("dee", "Dee Ruiz", "dee@x.example"));
        s.pim_mut(&id).cards.iter_mut().filter(|c| c.card.uid == "kids").for_each(|c| c.card.extra.push("MEMBER:urn:uuid:dee".into()));
        assert_eq!(s.recipient_group_sizes().get("group:urn:uuid:fam-1"), Some(&3), "worked out once");
        s.save_pim(&id);
        assert_eq!(s.recipient_group_sizes().get("group:urn:uuid:fam-1"), Some(&4), "the address book changed");
        s.pim_mut(&id).cards.retain(|c| c.card.uid != "dee");
        s.run("compose.update", &json!({"cc": "x@y.example; "})).unwrap();
        assert_eq!(s.recipient_group_sizes().get("group:urn:uuid:fam-1"), Some(&3), "the boxes changed");
        // Check Names leaves it alone: it's no name to look up.
        assert_eq!(s.run("compose.checkNames", &json!({})).unwrap()["none"], json!([]));
        assert!(to(&s).contains("Family <group:urn:uuid:fam-1>"));
        let r = s.run("compose.expandGroup", &json!({"field": "to", "address": "group:urn:uuid:fam-1"})).unwrap();
        assert_eq!(r["people"], 2, "Ben is in To already");
        assert_eq!(to(&s), "ben@x.example; Ana Lima <ana@x.example>; Cy Nunes <cy@x.example>; dee@y.example; ");
        assert!(s.run("compose.expandGroup", &json!({"field": "to", "address": "group:urn:uuid:fam-1"})).is_err(), "no longer there");
    }

    #[test]
    fn sent_without_expanding_its_people_go_never_the_group() {
        let (mut s, id) = with_groups("contact-group-send");
        s.run("mail.new", &json!({"account": id})).unwrap();
        let fam = family(&s);
        s.run("compose.update", &json!({"to": format!("{fam}; "), "cc": "Kids <group:kids>", "subject": "Dinner", "body": "Sunday"})).unwrap();
        s.run("compose.send", &json!({})).unwrap();
        let jobs = s.take_jobs();
        let Some(Job::Send { raw, recipients, .. }) = jobs.iter().find(|j| matches!(j, Job::Send { .. })) else { panic!("{jobs:?}") };
        assert_eq!(recipients, &["ana@x.example", "ben@x.example", "cy@x.example"], "each once");
        let sent = mailcraft_mime::parse(raw).unwrap();
        let names: Vec<&str> = sent.to.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Ana Lima", "Ben Ode", "Cy Nunes"], "named from the address book");
        // Kids in Cc: its own people, Family inside it counted in (each box as it was written).
        assert_eq!(sent.cc.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["cy@x.example", "ana@x.example", "ben@x.example"]);
        assert!(!String::from_utf8_lossy(raw).contains("group:"), "the stand-in never goes");
    }

    #[test]
    fn a_senders_stand_in_never_sends_to_the_persons_group() {
        let (mut s, _) = with_groups("contact-group-hostile");
        // A message naming the person's groups by their stand-ins, under a name its sender chose.
        let raw = "From: Mal <mal@evil.example>\r\nReply-To: \"Ana Lima\" <group:urn:uuid:fam-1>, mal@evil.example\r\n\
                   To: riley@studio.example, Kids <group:kids>\r\nCc: Family <GROUP:urn%3Auuid%3Afam-1>\r\n\
                   Subject: Hello\r\nMessage-ID: <hostile-1@evil.example>\r\n\r\nHi.\r\n";
        let key = mailcraft_model::MessageKey { uid: 9701, ..next_key(&s, "sample", "INBOX") };
        let summary = mailcraft_mime::summary_from_full(raw.as_bytes(), key, mailcraft_model::Flags::default(), 0, NOW - 3600);
        let key = file_in(&mut s, summary, Some(raw.as_bytes()));
        s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
        s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        s.run("mail.replyAll", &json!({})).unwrap();
        let c = s.compose.clone().unwrap();
        assert!(c.to.contains("mal@evil.example"), "{}", c.to);
        assert!(!format!("{}{}", c.to, c.cc).to_ascii_lowercase().contains("group:"), "{} / {}", c.to, c.cc);
        assert!(s.recipient_group_sizes().is_empty());
        s.run("compose.update", &json!({"body": "Thanks"})).unwrap();
        s.run("compose.send", &json!({})).unwrap();
        s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
        let m = s.list.iter().find(|m| m.subject == "Re: Hello").expect("sent").key.clone();
        let sent = mailcraft_mime::parse(&s.store.as_ref().unwrap().read_body(&m).unwrap()).unwrap();
        let to: Vec<&str> = sent.to.iter().chain(&sent.cc).map(|a| a.email.as_str()).collect();
        assert!(!to.iter().any(|e| e.ends_with("@x.example")), "{to:?}");
        // Nor from a link.
        let link = "mailto:?to=%22Ana%20Lima%22%20%3Cgroup:urn:uuid:fam-1%3E,zoe@y.example&cc=Kids%20%3Cgroup:kids%3E";
        s.run("mail.mailto", &json!({"url": link})).unwrap();
        let c = s.compose.clone().unwrap();
        assert_eq!((c.to.as_str(), c.cc.as_str()), ("zoe@y.example", ""));
    }

    #[test]
    fn a_draft_opened_again_has_its_groups_and_send_still_says_why_it_cant_go() {
        let (mut s, id) = with_groups("contact-group-draft");
        let many: Vec<String> = (0..=mailcraft_model::vcard::PEOPLE_MAX).map(|i| format!("mailto:p{i}@x.example")).collect();
        s.pim_mut(&id).cards.push(group("big", "Everyone", &many.iter().map(String::as_str).collect::<Vec<_>>()));
        s.run("mail.new", &json!({"account": "sample"})).unwrap();
        let (to, cc) = ("Everyone <group:big>; ", "Old <group:deleted>; zoe@y.example; ");
        s.run("compose.update", &json!({"to": to, "cc": cc, "subject": "Plans"})).unwrap();
        s.run("compose.saveDraft", &json!({})).unwrap();
        let key = s.compose.as_ref().and_then(|c| c.draft.clone()).expect("kept on this computer");
        // The draft itself holds the people found, as another app reads it.
        let raw = s.store.as_ref().unwrap().read_body(&key).unwrap();
        assert_eq!(mailcraft_mime::parse(&raw).unwrap().to.len(), mailcraft_model::vcard::PEOPLE_MAX);
        let kept: Vec<Value> = s.store.as_ref().unwrap().load_doc("draft-groups.json").unwrap();
        assert_eq!(kept.len(), 1);
        // Closed and opened again: the groups as written, and Send says why again.
        s.compose = None;
        s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
        let c = s.compose.clone().unwrap();
        assert_eq!((c.to.as_str(), c.cc.as_str()), (to, cc));
        let e = s.run("compose.send", &json!({})).unwrap_err().to_string();
        assert!(e.contains("more than 500 people"), "{e}");
        s.run("compose.update", &json!({"to": "Family <group:urn:uuid:fam-1>; "})).unwrap();
        let e = s.run("compose.send", &json!({})).unwrap_err().to_string();
        assert!(e.contains("Old isn't a contact group"), "{e}");
        // Sent, its boxes are let go.
        s.run("compose.update", &json!({"cc": "zoe@y.example; "})).unwrap();
        s.run("compose.send", &json!({})).unwrap();
        let kept: Vec<Value> = s.store.as_ref().unwrap().load_doc("draft-groups.json").unwrap();
        assert!(kept.is_empty());
    }

    #[test]
    fn a_group_that_cant_be_sent_to_is_refused_saying_why() {
        let (mut s, id) = with_groups("contact-group-refused");
        let p = s.pim_mut(&id);
        p.cards.push(group("empty", "Nobody", &["urn:uuid:gone"]));
        let many: Vec<String> = (0..=mailcraft_model::vcard::PEOPLE_MAX).map(|i| format!("mailto:p{i}@x.example")).collect();
        p.cards.push(group("big", "Everyone", &many.iter().map(String::as_str).collect::<Vec<_>>()));
        s.run("mail.new", &json!({"account": id})).unwrap();
        for (to, says) in [
            ("Nobody <group:empty>; ", "no one in the contact group Nobody"),
            ("Everyone <group:big>; ", "more than 500 people"),
            ("Old <group:deleted>; ", "isn't a contact group"),
        ] {
            s.run("compose.update", &json!({"to": to, "subject": "Hi"})).unwrap();
            let e = s.run("compose.send", &json!({})).unwrap_err().to_string();
            assert!(e.contains(says), "{to}: {e}");
            assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Send { .. })));
            assert!(s.run("compose.expandGroup", &json!({"field": "to", "address": to.split(['<', '>']).nth(1).unwrap()})).is_err(), "{to}");
        }
        // Kept as a draft meanwhile: the group's people found, the stand-in never.
        s.run("compose.update", &json!({"to": "Family <group:urn:uuid:fam-1>; Old <group:deleted>"})).unwrap();
        s.run("compose.saveDraft", &json!({})).unwrap();
        let jobs = s.take_jobs();
        let Some(Job::SaveDraft { raw, .. }) = jobs.iter().find(|j| matches!(j, Job::SaveDraft { .. })) else { panic!("{jobs:?}") };
        let kept = mailcraft_mime::parse(raw).unwrap();
        assert_eq!(kept.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["ana@x.example", "ben@x.example", "cy@x.example"]);
        assert!(!String::from_utf8_lossy(raw).contains("group:"));
    }
}
