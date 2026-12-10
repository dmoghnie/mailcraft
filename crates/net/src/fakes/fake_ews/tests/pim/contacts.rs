//! A contact's details (issue #324) to Exchange and back through EWS.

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
