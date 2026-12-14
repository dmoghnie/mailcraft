//! A contact's details (issue #324) and picture (gap 12) to Exchange and back through EWS.

use super::*;
use crate::exchange::details::{assert_details, detailed_card};

/// A contact made here with a middle name, title, suffix, nickname, department, profession, web
/// page, IM addresses and anniversary is made on the server with them, in the schema's order
/// (the fake refuses one out of it), and read back with them.
#[test]
fn a_contacts_details_go_to_exchange_and_come_back() {
    use mailcraft_model::pim::{LOCAL, Pim, StoredCard};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let mut pim = Pim::default();
    pim.cards.push(StoredCard { book: LOCAL.into(), card: detailed_card("p1"), dirty: true, ..Default::default() });
    let sync = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let back = sync.cards.iter().find(|k| k.card.given == "Zoë").map(|k| &k.card).unwrap();
    assert_details(back, true);
    // The title went as the property Exchange keeps it in, and came back as the server makes it.
    let kept = server.data.lock().unwrap().pim.iter().find(|p| p.el.name == "Contact").map(|p| p.el.clone()).unwrap();
    assert_eq!(kept.find("CompleteName").and_then(|n| n.text_of("Title")), Some("Dr."));
}

/// The fake refuses a contact out of the schema's order, or with a field Exchange makes, as
/// Exchange does: what the test above sends is checked.
#[test]
fn the_fake_refuses_a_contact_out_of_order() {
    let contact = |inner: &str| parse(&format!("<t:Contact>{inner}</t:Contact>")).kids.remove(0);
    assert_eq!(super::super::contacts::refused(&contact("<t:Surname>Park</t:Surname><t:GivenName>Zoë</t:GivenName>")), Some("ErrorSchemaValidation"));
    assert_eq!(super::super::contacts::refused(&contact("<t:CompleteName><t:Title>Dr.</t:Title></t:CompleteName>")), Some("ErrorSchemaValidation"));
    assert_eq!(
        super::super::contacts::refused(&contact("<t:ImAddresses><t:Entry Key=\"ImAddress4\">x</t:Entry></t:ImAddresses>")),
        Some("ErrorSchemaValidation")
    );
    assert_eq!(super::super::contacts::refused(&contact("<t:Anniversary>2010-06-05</t:Anniversary>")), Some("ErrorSchemaValidation"));
    assert_eq!(super::super::contacts::refused(&contact("<t:GivenName>Zoë</t:GivenName><t:Surname>Park</t:Surname>")), None);
}

/// Gap 12: a contact's picture on Exchange is an attachment of its own, marked as the contact's
/// photo. One there is read (only for a contact that has one); one made here goes after the
/// contact is made, in the schema's order (the fake refuses one out of it), and comes back
/// unread; a contact not changed since keeps its picture unread; one taken away here is gone
/// there (the contact is made again without it).
#[test]
fn a_contacts_picture_goes_to_exchange_and_comes_back() {
    use mailcraft_model::pim::{DavSync, LOCAL, Pim, StoredCard};
    use mailcraft_model::vcard::Card;
    let (theirs, mine) = (b"\xff\xd8\xff\xe0theirs".to_vec(), b"\x89PNG\r\n\x1a\nmine".to_vec());
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    let contacts = d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    for (id, name) in [("K1", "Ana Silva"), ("K2", "Bo Lind")] {
        let el = parse(&format!("<t:Contact><t:DisplayName>{name}</t:DisplayName></t:Contact>")).kids.remove(0);
        d.pim.push(PimItem::new(id, contacts.clone(), el));
    }
    d.contact_pictures.push(("K1".into(), theirs.clone()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let calls = |op: &str| server.data.lock().unwrap().calls.iter().filter(|c| *c == op).count();
    let picture = |sync: &DavSync, name: &str| sync.cards.iter().find(|k| k.card.display() == name).and_then(|k| mailcraft_mime::card_photo(&k.card));

    let mut new = Card { uid: "new".into(), name: "Cy Moss".into(), ..Default::default() };
    new.set_photo(Some(("png", &mine)));
    let pim = Pim { cards: vec![StoredCard { book: LOCAL.into(), card: new, dirty: true, ..Default::default() }], ..Default::default() };
    let sync = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(picture(&sync, "Ana Silva"), Some(theirs.clone()));
    assert_eq!(picture(&sync, "Bo Lind"), None);
    assert_eq!(picture(&sync, "Cy Moss"), Some(mine.clone()));
    assert!(server.data.lock().unwrap().contact_pictures.iter().any(|(_, p)| *p == mine), "sent");
    assert_eq!((calls("CreateAttachment"), calls("GetAttachment")), (1, 1), "only Ana's read");

    // Nothing changed since: kept, none read.
    let pim = Pim { cards: sync.cards.clone(), ..Default::default() };
    let again = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert_eq!((picture(&again, "Ana Silva"), picture(&again, "Cy Moss")), (Some(theirs), Some(mine)));
    assert_eq!(calls("GetAttachment"), 1);

    // Taken away here: the contact made again without one.
    let mut cards = again.cards.clone();
    let cy = cards.iter_mut().find(|k| k.card.display() == "Cy Moss").unwrap();
    cy.card.set_photo(None);
    cy.dirty = true;
    let third = crate::ews_pim::sync(&c, &Pim { cards, ..Default::default() }, 1_792_000_000).unwrap();
    assert!(third.errors.is_empty(), "{:?}", third.errors);
    assert_eq!(picture(&third, "Cy Moss"), None);
    assert_eq!(server.data.lock().unwrap().contact_pictures.len(), 1, "Ana's alone");
}

/// The fake refuses a picture's fields out of the schema's order, as Exchange does: what the
/// test above sends is checked.
#[test]
fn the_fake_refuses_a_picture_out_of_order() {
    let mut d = Data::default();
    d.pim.push(PimItem::new("K1", "contacts", parse("<t:Contact><t:DisplayName>Ana</t:DisplayName></t:Contact>").kids.remove(0)));
    let op = |inner: &str| {
        parse(&format!("<m:CreateAttachment><m:ParentItemId Id=\"K1\"/><m:Attachments><t:FileAttachment>{inner}</t:FileAttachment></m:Attachments></m:CreateAttachment>"))
            .kids
            .remove(0)
    };
    let out = d.create_attachment(&op("<t:Content>aGk=</t:Content><t:IsContactPhoto>true</t:IsContactPhoto>"));
    assert!(out[0].contains("ErrorSchemaValidation") && d.contact_pictures.is_empty(), "{out:?}");
    let out = d.create_attachment(&op("<t:Name>p.jpg</t:Name><t:IsContactPhoto>true</t:IsContactPhoto><t:Content>aGk=</t:Content>"));
    assert!(out[0].contains("NoError") && d.contact_pictures.len() == 1, "{out:?}");
}
