//! Gap 25: contact groups on a CardDAV server, end to end against the in-memory server. A group
//! is a card of its own (vCard 4's `KIND:group`, or Apple's form as iCloud keeps them): made or
//! changed here it's stored there whole, and read back a group with the same members; one made
//! there comes in as one.

use mailcraft_model::pim::{Pim, StoredCard};
use mailcraft_model::vcard::{self, Card, Member, Typed};
use mailcraft_model::zone::Zone;

use super::*;
use crate::dav::{Dav, Kind, Where, sync};

const AT: Where<'static> =
    Where { email: USER, username: "", others: &[], imap_host: "127.0.0.1", caldav: None, carddav: None, mails: true, own_sign_in: false };

fn person(uid: &str, name: &str, email: &str) -> Card {
    Card { uid: uid.into(), name: name.into(), emails: vec![Typed { value: email.into(), kind: String::new() }], ..Default::default() }
}

#[test]
fn a_group_made_here_is_stored_on_the_server_and_one_made_there_comes_in() {
    let server = serve();
    let theirs = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:team-1\r\nFN:Team\r\nX-ADDRESSBOOKSERVER-KIND:group\r\n\
                  X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:ana\r\nEND:VCARD\r\n";
    {
        let mut d = server.data.lock().unwrap();
        d.put(&format!("{BOOK}ana.vcf"), &vcard::write(&person("ana", "Ana Lima", "ana@studio.example")));
        d.put(&format!("{BOOK}team-1.vcf"), theirs);
    }
    let dav = Dav::new(USER, PASSWORD);
    let home = dav.home_from(Kind::Contacts, &format!("{}/.well-known/carddav", server.base)).unwrap().unwrap();
    let mut pim = Pim { carddav_home: Some(home), ..Default::default() };
    pim.ensure_defaults();
    let first = sync(&dav, &AT, &pim, 100, Zone::UTC).unwrap();
    let team = first.cards.iter().find(|c| c.card.uid == "team-1").expect("their group");
    assert!(team.card.is_group());
    assert_eq!(team.card.members(), [Member::Card("urn:uuid:ana".into())]);

    // Made here, in the server's address book (as the engine puts it), and their group changed.
    pim.books = first.books.clone().unwrap();
    pim.cards = first.cards.clone();
    let book = pim.books.iter().find(|b| !b.read_only).map(|b| b.id.clone()).unwrap();
    let mut crew = Card::new_group("crew-1", "Crew", false);
    crew.set_members(&[Member::Card("ana".into()), Member::Address("dee@studio.example".into())], &[]);
    pim.cards.push(StoredCard { book: book.clone(), card: crew, dirty: true, ..Default::default() });
    if let Some(t) = pim.cards.iter_mut().find(|c| c.card.uid == "team-1") {
        t.card.set_members(&[Member::Card("urn:uuid:ana".into()), Member::Address("eve@studio.example".into())], &[]);
        t.dirty = true;
    }
    let second = sync(&dav, &AT, &pim, 200, Zone::UTC).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    assert_eq!(second.pushed_cards.len(), 2);
    {
        let d = server.data.lock().unwrap();
        let stored = |name: &str| d.items.get(&format!("{BOOK}{name}")).map(|(_, v)| v.clone()).unwrap_or_default();
        let crew = stored("crew-1.vcf");
        assert!(crew.contains("KIND:group") && crew.contains("MEMBER:urn:uuid:ana") && crew.contains("MEMBER:mailto:dee@studio.example"), "{crew}");
        let team = stored("team-1.vcf");
        assert!(
            team.contains("VERSION:3.0") && team.contains("X-ADDRESSBOOKSERVER-MEMBER:mailto:eve@studio.example"),
            "kept in Apple's form: {team}"
        );
    }
    // Read back by another computer: both groups, with their members.
    let fresh = sync(&dav, &AT, &Pim { carddav_home: pim.carddav_home.clone(), ..Default::default() }, 300, Zone::UTC).unwrap();
    let crew = fresh.cards.iter().find(|c| c.card.uid == "crew-1").expect("ours");
    assert!(crew.card.is_group());
    assert_eq!(crew.card.members(), [Member::Card("urn:uuid:ana".into()), Member::Address("dee@studio.example".into())]);
    let team = fresh.cards.iter().find(|c| c.card.uid == "team-1").expect("theirs");
    assert_eq!(team.card.members(), [Member::Card("urn:uuid:ana".into()), Member::Address("eve@studio.example".into())]);
}
