//! A contact's details (issue #324) to Exchange Online and back through Graph.

use super::*;
use crate::exchange::details::{assert_details, detailed_card};
use crate::graph_pim::CONTACTS;
use mailcraft_model::pim::{LOCAL, Pim, StoredCard};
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
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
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
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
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
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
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
