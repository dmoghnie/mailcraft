//! Gap 25: contact groups made, renamed, given members and having them taken out, and deleted
//! in the address book, each with Undo; on a CardDAV server's address book, and kept on this
//! computer for an Exchange account.

use mailcraft_model::pim::{BookInfo, DavSync, LOCAL, StoredCard};
use mailcraft_model::vcard::{Card, Member, Typed};

use super::*;

fn person(uid: &str, name: &str, email: &str, book: &str) -> StoredCard {
    let emails = vec![Typed { value: email.into(), kind: String::new() }];
    StoredCard { book: book.into(), card: Card { uid: uid.into(), name: name.into(), emails, ..Default::default() }, ..Default::default() }
}

/// An account with Ana, Ben and Cy in its address book on this computer.
fn with_people(name: &str) -> (Session, String) {
    let mut s = sample_session(name);
    let id = s.run("account.add", &json!({"email": "dana@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let p = s.pim_mut(&id);
    for (uid, name, email) in [("ana", "Ana Lima", "ana@x.example"), ("ben", "Ben Ode", "ben@x.example"), ("cy", "Cy Nunes", "cy@x.example")] {
        p.cards.push(person(uid, name, email, LOCAL));
    }
    s.take_jobs();
    (s, id)
}

fn card<'a>(s: &'a Session, uid: &str) -> Option<&'a StoredCard> {
    s.pim.values().flat_map(|p| &p.cards).find(|c| c.card.uid == uid)
}

/// Who's in the group, as `contactGroup.members` names them: the name, else the address.
fn names(s: &mut Session, uid: &str) -> Vec<String> {
    let v = s.run("contactGroup.members", &json!({"uid": uid})).unwrap();
    v.as_array().unwrap().iter().map(|m| m["name"].as_str().filter(|n| !n.is_empty()).or(m["email"].as_str()).unwrap().to_string()).collect()
}

#[test]
fn a_group_is_made_renamed_changed_and_deleted_each_with_undo() {
    let (mut s, id) = with_people("contact-group-edit");
    // A typed entry that isn't an address: refused, nothing made.
    let bad = s.run("contactGroup.create", &json!({"name": "Crew", "account": id, "addresses": "Zed <zed@y.example>; nope"}));
    assert!(bad.unwrap_err().to_string().contains("not an email address"));
    assert!(s.run("contactGroup.create", &json!({"name": "  ", "account": id})).is_err(), "a name is needed");
    let made =
        s.run("contactGroup.create", &json!({"name": " Crew\n", "account": id, "contacts": ["ana"], "addresses": "Zed <zed@y.example>"})).unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    let g = card(&s, &uid).unwrap();
    assert!(g.card.is_group() && g.card.name == "Crew" && g.book == LOCAL && !g.dirty);
    assert_eq!(g.card.members(), [Member::Card("urn:uuid:ana".into()), Member::Address("zed@y.example".into())]);
    assert_eq!(names(&mut s, &uid), ["Ana Lima", "zed@y.example"]);
    // Listed and suggested as any contact group is.
    assert_eq!(s.contact_groups_named("cre", 5).first().map(|(a, n)| (a.name.clone(), *n)), Some(("Crew".into(), 2)));

    // People added from the address book, and addresses typed; each once, and never itself.
    s.run("contactGroup.add", &json!({"uid": uid, "contacts": ["cy", "ana"], "addresses": "Dee <dee@y.example>, ZED@y.example"})).unwrap();
    assert_eq!(names(&mut s, &uid), ["Ana Lima", "zed@y.example", "Cy Nunes", "dee@y.example"]);
    let e = s.run("contactGroup.add", &json!({"uid": uid, "contacts": [uid]})).unwrap_err().to_string();
    assert!(e.contains("can't be in itself"), "{e}");
    assert!(s.run("contactGroup.add", &json!({"uid": uid, "contacts": ["nobody"]})).is_err());
    assert!(s.run("contactGroup.add", &json!({"uid": uid})).is_err(), "nothing named");
    assert!(s.run("contactGroup.add", &json!({"uid": "ana", "addresses": "x@y.example"})).is_err(), "a person isn't a group");

    // Taken out, by contact or address.
    s.run("contactGroup.remove", &json!({"uid": uid, "contacts": ["ana"], "addresses": ["DEE@y.example"]})).unwrap();
    assert_eq!(names(&mut s, &uid), ["zed@y.example", "Cy Nunes"]);
    assert!(s.run("contactGroup.remove", &json!({"uid": uid, "contacts": ["ana"]})).is_err(), "not in it any more");
    s.run("contactGroup.rename", &json!({"uid": uid, "name": "Film crew"})).unwrap();
    assert_eq!(card(&s, &uid).unwrap().card.name, "Film crew");

    // Each undone in turn.
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(card(&s, &uid).unwrap().card.name, "Crew");
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(names(&mut s, &uid), ["Ana Lima", "zed@y.example", "Cy Nunes", "dee@y.example"]);

    // Deleted, its people stay; Undo puts it back as it was.
    s.run("contactGroup.delete", &json!({"uid": uid})).unwrap();
    assert!(card(&s, &uid).is_none());
    assert!(card(&s, "ana").is_some() && card(&s, "cy").is_some());
    assert!(s.run("contactGroup.delete", &json!({"uid": "ana"})).is_err(), "a person isn't deleted as a group");
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(names(&mut s, &uid), ["Ana Lima", "zed@y.example", "Cy Nunes", "dee@y.example"]);
    // Back past the additions, then the group made is gone again.
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(names(&mut s, &uid), ["Ana Lima", "zed@y.example"]);
    s.run("edit.undo", &json!({})).unwrap();
    assert!(card(&s, &uid).is_none());
}

#[test]
fn a_group_inside_a_group_and_a_contact_of_another_account() {
    let (mut s, id) = with_people("contact-group-nested");
    let other = s.run("account.add", &json!({"email": "riley@example.net", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.pim_mut(&other).cards.push(person("eve", "Eve Moss", "eve@z.example", LOCAL));
    s.pim_mut(&other).cards.push(person("nomail", "No Mail", "", LOCAL));
    s.pim_mut(&other).cards.iter_mut().filter(|c| c.card.uid == "nomail").for_each(|c| c.card.emails.clear());
    let kids =
        s.run("contactGroup.create", &json!({"name": "Kids", "account": id, "contacts": ["cy"]})).unwrap()["uid"].as_str().unwrap().to_string();
    let entry = s.contact_groups_named("kids", 1).first().map(|(a, _)| a.to_string()).unwrap();
    // A group put in by its entry, as a recipient box holds it; another account's contact by its address.
    let fam = s.run("contactGroup.create", &json!({"name": "Family", "account": id, "contacts": ["eve"], "addresses": entry})).unwrap();
    let fam = fam["uid"].as_str().unwrap().to_string();
    let v = s.run("contactGroup.members", &json!({"uid": fam})).unwrap();
    assert_eq!((v[0]["name"].as_str(), v[0]["email"].as_str(), v[0]["contact"].as_str()), (Some("Eve Moss"), Some("eve@z.example"), Some("")));
    assert_eq!((v[1]["name"].as_str(), v[1]["group"].as_bool()), (Some("Kids"), Some(true)));
    assert_eq!(s.contact_group_people(&fam, true).unwrap().people.len(), 2, "Eve, and Cy from Kids");
    let e = s.run("contactGroup.add", &json!({"uid": fam, "contacts": ["nomail"]})).unwrap_err().to_string();
    assert!(e.contains("has no email address"), "{e}");
    // A member gone from the address book is listed as one.
    s.pim_mut(&id).cards.retain(|c| c.card.uid != kids);
    let v = s.run("contactGroup.members", &json!({"uid": fam})).unwrap();
    assert_eq!((v[1]["missing"].as_bool(), v[1]["contact"].as_str()), (Some(true), Some(format!("urn:uuid:{kids}").as_str())));
    s.run("contactGroup.remove", &json!({"uid": fam, "contacts": [kids]})).unwrap();
    assert_eq!(names(&mut s, &fam), ["Eve Moss"]);
}

/// A CardDAV server's address book: a group goes there as a card of its own (Apple's form in a
/// book of vCard 3.0 cards), and a deletion that hasn't reached the server yet is taken back by
/// Undo; one in a shared book can't be changed.
#[test]
fn a_group_goes_to_the_servers_address_book() {
    let mut s = Session::open(Some(temp("contact-group-dav")), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let home = "https://dav.example.org/card/zoe/";
    let book = format!("{home}main/");
    let shared = format!("{home}shared/");
    let mut ana = person("ana", "Ana Lima", "ana@x.example", &book);
    ana.card.version = "3.0".into();
    ana.href = format!("{book}ana.vcf");
    let mut theirs = StoredCard { book: shared.clone(), href: format!("{shared}t.vcf"), ..Default::default() };
    theirs.card = Card::new_group("t", "Theirs", false);
    let sync = DavSync {
        carddav_home: Some(home.into()),
        books: Some(vec![
            BookInfo { id: book.clone(), name: "Contacts".into(), ..Default::default() },
            BookInfo { id: shared.clone(), name: "Shared".into(), read_only: true, ..Default::default() },
        ]),
        synced_books: vec![book.clone(), shared.clone()],
        cards: vec![ana, theirs],
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    s.take_jobs();
    let uid =
        s.run("contactGroup.create", &json!({"name": "Crew", "account": id, "contacts": ["ana"]})).unwrap()["uid"].as_str().unwrap().to_string();
    let g = card(&s, &uid).unwrap().clone();
    assert!(g.book == book && g.dirty, "{g:?}");
    let text = mailcraft_model::vcard::write(&g.card);
    assert!(
        text.contains("VERSION:3.0") && text.contains("X-ADDRESSBOOKSERVER-KIND:group") && text.contains("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:ana"),
        "{text}"
    );
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "sent to the server");
    // As the server took it: then deleted, and put back before the deletion went.
    s.pim_mut(&id).cards.iter_mut().filter(|c| c.card.uid == uid).for_each(|c| {
        c.href = format!("{book}crew.vcf");
        c.etag = "\"1\"".into();
        c.dirty = false;
    });
    s.run("contactGroup.delete", &json!({"uid": uid})).unwrap();
    assert_eq!(s.pim[&id].deleted.len(), 1);
    s.run("edit.undo", &json!({})).unwrap();
    assert!(s.pim[&id].deleted.is_empty(), "the deletion is taken back");
    let back = card(&s, &uid).unwrap();
    assert_eq!((back.href.as_str(), back.etag.as_str(), back.card.name.as_str()), (format!("{book}crew.vcf").as_str(), "\"1\"", "Crew"));
    // The organisation's group is only read.
    let e = s.run("contactGroup.rename", &json!({"uid": "t", "name": "Mine"})).unwrap_err().to_string();
    assert!(e.contains("shared address book"), "{e}");
    assert!(s.run("contactGroup.delete", &json!({"uid": "t"})).is_err());
}

/// An Exchange account's contact groups aren't synced: one made there stays on this computer,
/// in an address book of its own beside the server's.
#[test]
fn an_exchange_accounts_group_stays_on_this_computer() {
    let mut s = sample_session("contact-group-exchange");
    let p = json!({"email": "riley@contoso.example", "password": "pw", "username": "CONTOSO\\riley", "ews": "mail.contoso.example"});
    let id = s.run("account.add", &p).unwrap()["account"].as_str().unwrap().to_string();
    s.pim_mut(&id).books = vec![BookInfo { id: "contacts".into(), name: "Contacts".into(), ..Default::default() }];
    s.take_jobs();
    let uid = s.run("contactGroup.create", &json!({"name": "Crew", "account": id, "addresses": "ana@x.example"})).unwrap()["uid"]
        .as_str()
        .unwrap()
        .to_string();
    let g = card(&s, &uid).unwrap();
    assert!(g.book == LOCAL && !g.dirty);
    assert!(s.pim[&id].books.iter().any(|b| b.id == LOCAL));
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })));
}

/// A group of more members than one changed here holds isn't cut to that by a change: a
/// server's (read to one past it) isn't changed at all, and one imported (kept whole on this
/// computer) is renamed, but its members aren't changed. Both are deleted as any group is.
#[test]
fn a_group_of_more_than_it_holds_isnt_cut_short() {
    let mut s = Session::open(Some(temp("contact-group-large")), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let home = "https://dav.example.org/card/zoe/";
    let book = format!("{home}main/");
    let many = mailcraft_model::vcard::MEMBERS_MAX + 100;
    let mut text = String::from("BEGIN:VCARD\r\nVERSION:4.0\r\nUID:big\r\nFN:Everyone\r\nKIND:group\r\n");
    for i in 0..many {
        text.push_str(&format!("MEMBER:mailto:p{i}@studio.example\r\n"));
    }
    text.push_str("END:VCARD\r\n");
    let [big] = mailcraft_model::vcard::parse(&text).try_into().unwrap();
    let theirs = StoredCard { book: book.clone(), href: format!("{book}big.vcf"), etag: "\"1\"".into(), card: big, ..Default::default() };
    let mut imported = Card::new_group("local-big", "Imported", false);
    imported.extra.extend((0..many).map(|i| format!("MEMBER:mailto:q{i}@studio.example")));
    let sync = DavSync {
        carddav_home: Some(home.into()),
        books: Some(vec![BookInfo { id: book.clone(), name: "Contacts".into(), ..Default::default() }]),
        synced_books: vec![book.clone()],
        cards: vec![theirs],
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    s.pim_mut(&id).cards.push(StoredCard { book: LOCAL.into(), card: imported, ..Default::default() });
    s.take_jobs();
    let before = card(&s, "big").unwrap().clone();
    for (cmd, p) in [
        ("contactGroup.rename", json!({"uid": "big", "name": "All"})),
        ("contactGroup.remove", json!({"uid": "big", "addresses": ["p0@studio.example"]})),
        ("contactGroup.add", json!({"uid": "big", "addresses": "new@studio.example"})),
    ] {
        let e = s.run(cmd, &p).unwrap_err().to_string();
        assert!(e.contains("more than"), "{cmd}: {e}");
        assert_eq!(card(&s, "big"), Some(&before), "{cmd}: unchanged");
    }
    let e = s.run("contactGroup.remove", &json!({"uid": "local-big", "addresses": ["q0@studio.example"]})).unwrap_err().to_string();
    assert!(e.contains("more than"), "{e}");
    s.run("contactGroup.rename", &json!({"uid": "local-big", "name": "All of them"})).unwrap();
    let kept = card(&s, "local-big").unwrap();
    assert_eq!((kept.card.name.as_str(), kept.card.members().len()), ("All of them", many));
    s.run("contactGroup.delete", &json!({"uid": "big"})).unwrap();
    assert!(card(&s, "big").is_none());
}

/// A server's group names only cards of its own address book: a contact on this computer (one
/// imported) goes in by its address, which the server and its other apps can follow, and a
/// group on this computer isn't put in it. A group on this computer names any of its account's.
#[test]
fn a_servers_group_names_only_cards_of_its_own_book() {
    let mut s = Session::open(Some(temp("contact-group-books")), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let home = "https://dav.example.org/card/zoe/";
    let book = format!("{home}main/");
    let mut ana = person("ana", "Ana Lima", "ana@x.example", &book);
    ana.href = format!("{book}ana.vcf");
    let sync = DavSync {
        carddav_home: Some(home.into()),
        books: Some(vec![BookInfo { id: book.clone(), name: "Contacts".into(), ..Default::default() }]),
        synced_books: vec![book.clone()],
        cards: vec![ana],
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    let p = s.pim_mut(&id);
    p.books.push(BookInfo::local());
    p.cards.push(person("lo", "Lou Imported", "lou@x.example", LOCAL));
    let mut here = Card::new_group("here", "Kept here", false);
    here.set_members(&[Member::Card("ana".into()), Member::Card("lo".into())], &[]);
    p.cards.push(StoredCard { book: LOCAL.into(), card: here, ..Default::default() });
    s.take_jobs();

    let uid = s.run("contactGroup.create", &json!({"name": "Crew", "account": id, "contacts": ["ana", "lo"]})).unwrap()["uid"]
        .as_str()
        .unwrap()
        .to_string();
    let g = card(&s, &uid).unwrap();
    assert_eq!(g.book, book);
    assert_eq!(g.card.members(), [Member::Card("urn:uuid:ana".into()), Member::Address("lou@x.example".into())]);
    assert_eq!(names(&mut s, &uid), ["Ana Lima", "Lou Imported"]);
    let entry = s.contact_groups_named("kept", 1).first().map(|(a, _)| a.to_string()).unwrap();
    let e = s.run("contactGroup.add", &json!({"uid": uid, "addresses": entry})).unwrap_err().to_string();
    assert!(e.contains("isn't a contact group of this address book"), "{e}");
    let e = s.run("contactGroup.add", &json!({"uid": uid, "contacts": ["here"]})).unwrap_err().to_string();
    assert!(e.contains("isn't a contact group of this address book"), "{e}");
    // The group on this computer takes the server's group by its card.
    s.run("contactGroup.add", &json!({"uid": "here", "contacts": [uid]})).unwrap();
    assert_eq!(card(&s, "here").unwrap().card.members().last(), Some(&Member::Card(format!("urn:uuid:{uid}"))));
}
