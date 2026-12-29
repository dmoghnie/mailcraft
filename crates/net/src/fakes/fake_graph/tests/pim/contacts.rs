//! A contact's details (issue #324) and picture (gap 12) to Exchange Online and back through Graph.

use super::*;
use crate::exchange::details::{assert_details, detailed_card};
use crate::graph_pim::CONTACTS;
use mailcraft_model::pim::{DavSync, LOCAL, Pim, StoredCard};
use mailcraft_model::vcard::{Card, Typed};

/// A contact made here with a middle name, title, suffix, nickname, department, profession, web
/// page and IM addresses is made on the server with them (the fake refuses a property Graph's
/// contact hasn't), read back with them (asked for by name: the fake gives only those), and a
/// change to one goes as a change. Its anniversary isn't sent: Graph's contact has none.
#[test]
fn a_contacts_details_go_to_exchange_online_and_come_back() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut pim = Pim::default();
    pim.cards.push(StoredCard { book: LOCAL.into(), card: detailed_card("p1"), dirty: true, ..Default::default() });
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000, Zone::UTC).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let read = sync.cards.iter().find(|k| k.card.given == "Zoë").unwrap().clone();
    assert_details(&read.card, false);
    {
        let d = server.data.lock().unwrap();
        let kept = d.contacts.iter().find(|c| c["givenName"] == "Zoë").unwrap();
        assert_eq!((&kept["title"], &kept["generation"], &kept["imAddresses"][1]), (&json!("Dr."), &json!("Jr."), &json!("sip:zoe@voip.example")));
    }
    // Changed here: the change goes, the rest stays.
    let mut changed = read.clone();
    changed.card.set_nickname("Zed");
    changed.card.set_role("Writer");
    changed.dirty = true;
    let pim = Pim { cards: vec![changed], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000, Zone::UTC).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let back = &sync.cards.iter().find(|k| k.href == read.href).unwrap().card;
    assert_eq!((back.nickname(), back.role(), back.middle(), back.prefix()), ("Zed".into(), "Writer".into(), "Marie".into(), "Dr.".into()));
    assert_eq!(server.data.lock().unwrap().contacts.len(), 1, "changed, not made again");
}

/// A contact cached before its details were read from Graph (an earlier MailCraft asked for
/// none) and changed here keeps the details Outlook has: the change doesn't send them empty,
/// which would clear them there.
#[test]
fn a_contact_cached_without_its_details_keeps_them_on_exchange_online() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.contacts.push(json!({
        "id": "CT1", "changeKey": "ck1", "displayName": "Ana Silva", "givenName": "Ana", "surname": "Silva",
        "mobilePhone": "+1 555 0100", "middleName": "Maria", "title": "Dr.", "generation": "Jr.", "nickName": "Annie",
        "department": "Sales", "profession": "Buyer", "businessHomePage": "https://shop.example/ana", "imAddresses": ["sip:ana@x.example"],
    }));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    // As an earlier MailCraft read it: none of its details; its number changed here.
    let card = Card {
        uid: "CT1".into(),
        name: "Ana Silva".into(),
        given: "Ana".into(),
        family: "Silva".into(),
        phones: vec![Typed { value: "+1 555 0199".into(), kind: "cell".into() }],
        ..Default::default()
    };
    let pim = Pim {
        cards: vec![StoredCard { book: CONTACTS.into(), href: "contact:CT1".into(), etag: "ck1".into(), card, dirty: true }],
        ..Default::default()
    };
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000, Zone::UTC).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    {
        let d = server.data.lock().unwrap();
        let kept = &d.contacts[0];
        assert_eq!(kept["mobilePhone"], "+1 555 0199", "the change went");
        for (k, v) in [("middleName", "Maria"), ("title", "Dr."), ("generation", "Jr."), ("nickName", "Annie"), ("department", "Sales")] {
            assert_eq!(kept[k], v, "{k}: {kept}");
        }
        assert_eq!((&kept["profession"], &kept["businessHomePage"]), (&json!("Buyer"), &json!("https://shop.example/ana")));
        assert_eq!(kept["imAddresses"], json!(["sip:ana@x.example"]));
    }
    let back = &sync.cards.iter().find(|k| k.href == "contact:CT1").unwrap().card;
    assert_eq!((back.nickname(), back.department.as_str(), back.ims().len()), ("Annie".into(), "Sales", 1));
}

/// What the fake takes is what Graph's contact has: a property it hasn't is refused.
#[test]
fn the_fake_refuses_a_property_a_contact_hasnt() {
    let mut d = Data::default();
    assert_eq!(d.new_contact(&json!({"displayName": "Zoë", "anniversary": "2010-06-05"})).0, 400);
    assert_eq!(d.new_contact(&json!({"displayName": "Zoë", "nickName": "Zo"})).0, 201);
}

/// Gap 12: a contact's picture made or changed here goes to Exchange Online after its fields
/// (`PUT …/photo/$value`, as a picture of its kind), and comes back with it without being read
/// again; one there, or changed there, is read (only for a contact that says it has one); a
/// contact not changed since keeps the picture it had, unread.
#[test]
fn a_contacts_picture_goes_to_exchange_online_and_comes_back() {
    let (theirs, mine, changed) = (b"\xff\xd8\xff\xe0theirs".to_vec(), b"\x89PNG\r\n\x1a\nmine".to_vec(), b"\xff\xd8\xff\xe0again".to_vec());
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.contacts.push(json!({"id": "ANA", "changeKey": "ck1", "displayName": "Ana Silva", "emailAddresses": [{"address": "ana@x.example"}]}));
    d.contacts.push(json!({"id": "BO", "changeKey": "ck1", "displayName": "Bo Lind"}));
    d.contact_photos.push(("ANA".into(), theirs.clone()));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let photo_reads =
        || server.data.lock().unwrap().calls.iter().filter(|c| c.starts_with("GET /me/contacts/") && c.ends_with("/photo/$value")).count();
    let picture = |sync: &DavSync, name: &str| sync.cards.iter().find(|k| k.card.display() == name).and_then(|k| mailcraft_mime::card_photo(&k.card));

    // Read: the one with a picture has it, the other none, and only the first was asked.
    let mut new = Card { uid: "new".into(), name: "Cy Moss".into(), ..Default::default() };
    new.set_photo(Some(("png", &mine)));
    let pim = Pim { cards: vec![StoredCard { book: LOCAL.into(), card: new, dirty: true, ..Default::default() }], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000, Zone::UTC).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(picture(&sync, "Ana Silva"), Some(theirs));
    assert_eq!(picture(&sync, "Bo Lind"), None);
    // Made here with one: sent after its fields, as a PNG, and back with it unread.
    assert_eq!(picture(&sync, "Cy Moss"), Some(mine.clone()));
    {
        let d = server.data.lock().unwrap();
        let id = d.contacts.iter().find(|c| c["displayName"] == "Cy Moss").unwrap()["id"].as_str().unwrap().to_string();
        assert!(d.contact_photos.contains(&(id.clone(), mine.clone())));
        assert!(d.calls.contains(&format!("PUT /me/contacts/{id}/photo/$value")));
    }
    assert_eq!(photo_reads(), 1, "only Ana's read");

    // Nothing changed since: the pictures kept, none read.
    let pim = Pim { cards: sync.cards.clone(), ..Default::default() };
    let again = crate::graph_pim::sync(&c, &pim, 1_792_000_000, Zone::UTC).unwrap();
    assert_eq!(photo_reads(), 1);
    assert_eq!(picture(&again, "Ana Silva"), picture(&sync, "Ana Silva"));
    assert_eq!(picture(&again, "Cy Moss"), Some(mine));

    // Changed there: read again. Changed here: sent.
    {
        let mut d = server.data.lock().unwrap();
        d.contact_photos.retain(|(c, _)| c != "ANA");
        d.contact_photos.push(("ANA".into(), changed.clone()));
        d.contacts[0]["changeKey"] = json!("ck2");
    }
    let mut cards = again.cards.clone();
    let cy = cards.iter_mut().find(|k| k.card.display() == "Cy Moss").unwrap();
    cy.card.set_photo(Some(("jpeg", &changed)));
    cy.dirty = true;
    let pim = Pim { cards, ..Default::default() };
    let third = crate::graph_pim::sync(&c, &pim, 1_792_000_000, Zone::UTC).unwrap();
    assert!(third.errors.is_empty(), "{:?}", third.errors);
    assert_eq!(picture(&third, "Ana Silva"), Some(changed.clone()));
    assert_eq!(picture(&third, "Cy Moss"), Some(changed.clone()));
    assert_eq!(photo_reads(), 2, "Ana's read again, Cy's not");
    assert_eq!(server.data.lock().unwrap().contact_photos.iter().filter(|(_, p)| *p == changed).count(), 2);
}
