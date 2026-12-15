//! Contact groups (gap 25): a card that's a group (vCard 4's `KIND:group`, or Apple's
//! `X-ADDRESSBOOKSERVER-KIND:group`), as one imported from an Outlook data file or synced from
//! a server is kept. Its members are its `MEMBER` lines (Apple's `X-ADDRESSBOOKSERVER-MEMBER`):
//! an address (`mailto:`), or another card by its UID (`urn:uuid:…`), which may be a group
//! itself. Everyone in it is its people's addresses, the groups in it counted in: a group met
//! again (one inside itself) isn't followed again, and how deep and how many are capped.

use super::Card;
use crate::addr::{EmailAddress, is_valid_email};

mod editing;

pub use editing::{MEMBERS_MAX, listed_names, with_listed};

/// The most people a group is expanded into (a message to more is refused, not cut short).
pub const PEOPLE_MAX: usize = 500;

/// How many groups deep inside a group its people are looked for.
pub const DEPTH_MAX: usize = 8;

/// The most members looked at in all, people without an address and groups among them: what a
/// group of members that are no one's can't make long.
const LOOKED_MAX: usize = 4 * PEOPLE_MAX;

/// One of a group's members, as its card says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Member {
    /// An address.
    Address(String),
    /// Another card, by its UID (as written: `urn:uuid:…`, or the UID alone).
    Card(String),
}

impl Member {
    /// What a member's line's value says (`mailto:` and an address, or a card's UID): `None`
    /// when it says neither.
    pub fn of_value(value: &str) -> Option<Member> {
        member_of(value)
    }
}

/// Why a group's people weren't all found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// More than [`PEOPLE_MAX`].
    TooMany,
    /// A group more than [`DEPTH_MAX`] deep inside it.
    TooDeep,
}

/// Everyone in a group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Everyone {
    /// Each once (by address), in the group's order, a group inside it in its place.
    pub people: Vec<EmailAddress>,
    /// Members with no address: a card with none, or one no longer in the address book.
    pub without_address: usize,
    /// Not all of them: why. `people` holds those found before.
    pub cut: Option<Cut>,
}

/// A card's extra line as its property's name (upper case, a group prefix like `item1.` gone)
/// and its value.
fn property(line: &str) -> Option<(String, &str)> {
    let (head, value) = super::reading::split_line(line)?;
    let name = head.split(';').next().unwrap_or_default().rsplit('.').next().unwrap_or_default().trim().to_ascii_uppercase();
    Some((name, value))
}

/// What a member's line says: an address, or a card.
fn member_of(value: &str) -> Option<Member> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    let mailto = v.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).and_then(|_| v.get(7..));
    match mailto {
        Some(rest) => {
            let address = decode(rest.split('?').next().unwrap_or_default());
            is_valid_email(&address).then(|| Member::Address(address.trim().to_string()))
        }
        None => Some(Member::Card(v.to_string())),
    }
}

/// A `mailto:` address with its `%XX` escapes read (one that isn't text is left as written).
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        let hex = |j: usize| b.get(j).and_then(|h| char::from(*h).to_digit(16));
        match (c, hex(i + 1), hex(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push(u8::try_from(hi * 16 + lo).unwrap_or(b'?'));
                i += 3;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Whether two UIDs name the same card: alike once `urn:uuid:` is gone, in any case (a UUID's
/// hex is either).
pub fn same_uid(a: &str, b: &str) -> bool {
    fn bare(u: &str) -> &str {
        let u = u.trim();
        u.get(..9).filter(|p| p.eq_ignore_ascii_case("urn:uuid:")).and_then(|_| u.get(9..)).unwrap_or(u)
    }
    let (a, b) = (bare(a), bare(b));
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

impl Card {
    /// Whether it's a contact group's card.
    pub fn is_group(&self) -> bool {
        self.extra
            .iter()
            .filter_map(|l| property(l))
            .any(|(name, value)| matches!(name.as_str(), "KIND" | "X-ADDRESSBOOKSERVER-KIND") && value.trim().eq_ignore_ascii_case("group"))
    }

    /// A group's members, as its card lists them (none for a card that isn't a group's).
    pub fn members(&self) -> Vec<Member> {
        if !self.is_group() {
            return Vec::new();
        }
        self.extra
            .iter()
            .filter_map(|l| property(l))
            .filter(|(name, _)| matches!(name.as_str(), "MEMBER" | "X-ADDRESSBOOKSERVER-MEMBER"))
            .filter_map(|(_, value)| member_of(value))
            .collect()
    }
}

/// Everyone in the group `group`, `find` giving the card a member names by its UID (one in the
/// group's address book first).
pub fn everyone<'a>(group: &'a Card, find: &dyn Fn(&str) -> Option<&'a Card>) -> Everyone {
    let mut walk = Walk { find, out: Everyone::default(), seen: vec![group.uid.clone()], looked: 0 };
    walk.group(group, 0);
    walk.out
}

/// A walk through a group and those inside it.
struct Walk<'a, 'f> {
    find: &'f dyn Fn(&str) -> Option<&'a Card>,
    out: Everyone,
    /// The groups already gone through, by UID.
    seen: Vec<String>,
    looked: usize,
}

impl<'a> Walk<'a, '_> {
    fn group(&mut self, card: &'a Card, depth: usize) {
        for m in card.members() {
            if self.out.cut.is_some() {
                return;
            }
            self.looked += 1;
            if self.looked > LOOKED_MAX {
                self.out.cut = Some(Cut::TooMany);
                return;
            }
            match m {
                Member::Address(a) => self.person(EmailAddress::new("", a)),
                Member::Card(uid) => match (self.find)(&uid) {
                    Some(c) if c.is_group() => {
                        if self.seen.iter().any(|s| same_uid(s, &c.uid)) {
                            continue;
                        }
                        if depth + 1 > DEPTH_MAX {
                            self.out.cut = Some(Cut::TooDeep);
                            return;
                        }
                        self.seen.push(c.uid.clone());
                        self.group(c, depth + 1);
                    }
                    Some(c) => match c.emails.iter().map(|e| e.value.trim()).find(|e| is_valid_email(e)) {
                        Some(e) => self.person(EmailAddress::new(c.display(), e)),
                        None => self.out.without_address += 1,
                    },
                    None => self.out.without_address += 1,
                },
            }
        }
    }

    fn person(&mut self, a: EmailAddress) {
        if self.out.people.iter().any(|p| p.email.eq_ignore_ascii_case(&a.email)) {
            return;
        }
        if self.out.people.len() >= PEOPLE_MAX {
            self.out.cut = Some(Cut::TooMany);
            return;
        }
        self.out.people.push(a);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Typed;
    use super::*;

    fn person(uid: &str, name: &str, email: &str) -> Card {
        let emails = if email.is_empty() { Vec::new() } else { vec![Typed { value: email.into(), kind: String::new() }] };
        Card { uid: uid.into(), name: name.into(), emails, ..Default::default() }
    }

    fn group(uid: &str, name: &str, members: &[&str]) -> Card {
        let mut extra = vec!["KIND:group".to_string()];
        extra.extend(members.iter().map(|m| format!("MEMBER:{m}")));
        Card { uid: uid.into(), name: name.into(), extra, ..Default::default() }
    }

    fn of(book: &[Card], uid: &str) -> Everyone {
        let find = |u: &str| book.iter().find(|c| same_uid(&c.uid, u));
        let g = book.iter().find(|c| c.uid == uid).expect("the group");
        everyone(g, &find)
    }

    fn emails(e: &Everyone) -> Vec<&str> {
        e.people.iter().map(|p| p.email.as_str()).collect()
    }

    #[test]
    fn a_group_and_its_members_are_read_from_its_card() {
        let text = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:urn:uuid:g1\r\nKIND:group\r\nFN:Family\r\n\
            MEMBER:mailto:ana%40x.example\r\nMEMBER;PREF=1:MAILTO:ben@x.example?subject=hi\r\nMEMBER:urn:uuid:p1\r\nMEMBER:mailto:not an address\r\nEND:VCARD\r\n\
            BEGIN:VCARD\r\nVERSION:3.0\r\nUID:a2\r\nFN:Team\r\nX-ADDRESSBOOKSERVER-KIND:group\r\nitem1.X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:p1\r\nEND:VCARD\r\n\
            BEGIN:VCARD\r\nVERSION:4.0\r\nUID:p1\r\nFN:Cy\r\nEMAIL:cy@x.example\r\nMEMBER:mailto:z@x.example\r\nEND:VCARD\r\n";
        let cards = super::super::parse(text);
        let [family, team, cy] = cards.as_slice() else { panic!("three cards: {cards:?}") };
        assert!(family.is_group() && team.is_group() && !cy.is_group());
        assert_eq!(
            family.members(),
            [Member::Address("ana@x.example".into()), Member::Address("ben@x.example".into()), Member::Card("urn:uuid:p1".into())]
        );
        assert_eq!(team.members(), [Member::Card("urn:uuid:p1".into())]);
        assert!(cy.members().is_empty(), "a person's card has no members, whatever it says");
        let e = of(&cards, "urn:uuid:g1");
        assert_eq!(emails(&e), ["ana@x.example", "ben@x.example", "cy@x.example"]);
        assert_eq!(e.people.get(2).map(|p| p.name.as_str()), Some("Cy"));
        assert_eq!((e.without_address, e.cut), (0, None));
    }

    #[test]
    fn groups_inside_are_expanded_once_and_a_loop_is_not_followed() {
        let book = [
            group("all", "All", &["urn:uuid:team", "mailto:ana@x.example", "urn:uuid:all", "urn:uuid:gone", "urn:uuid:nomail"]),
            group("team", "Team", &["mailto:Ana@x.example", "mailto:ben@x.example", "urn:uuid:all", "urn:uuid:sub"]),
            group("sub", "Sub", &["urn:uuid:team", "mailto:cy@x.example"]),
            person("nomail", "No Mail", ""),
        ];
        let e = of(&book, "all");
        assert_eq!(emails(&e), ["Ana@x.example", "ben@x.example", "cy@x.example"]);
        assert_eq!((e.without_address, e.cut), (2, None), "one gone, one without an address");
    }

    #[test]
    fn too_deep_or_too_many_is_said() {
        // A chain of groups one inside the next, deeper than the cap.
        let mut book: Vec<Card> = (0..=DEPTH_MAX + 1).map(|i| group(&format!("g{i}"), "G", &[&format!("urn:uuid:g{}", i + 1)])).collect();
        book.push(group(&format!("g{}", DEPTH_MAX + 2), "Last", &["mailto:end@x.example"]));
        assert_eq!(of(&book, "g0").cut, Some(Cut::TooDeep));
        assert_eq!(of(&book, "g2").cut, None, "as deep as the cap is fine");
        // More people than the cap: those found, and why not all.
        let many: Vec<String> = (0..=PEOPLE_MAX).map(|i| format!("mailto:p{i}@x.example")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let e = of(&[group("big", "Big", &refs)], "big");
        assert_eq!((e.people.len(), e.cut), (PEOPLE_MAX, Some(Cut::TooMany)));
        // Members that are no one: looked at up to a limit.
        let nobody: Vec<String> = (0..=LOOKED_MAX).map(|i| format!("urn:uuid:none{i}")).collect();
        let refs: Vec<&str> = nobody.iter().map(String::as_str).collect();
        assert_eq!(of(&[group("empty", "Empty", &refs)], "empty").cut, Some(Cut::TooMany));
    }

    #[test]
    fn uids_match_with_or_without_their_urn() {
        assert!(same_uid("urn:uuid:ABC", "abc"));
        assert!(same_uid("abc", "URN:UUID:abc"));
        assert!(!same_uid("", "urn:uuid:"));
        assert!(!same_uid("abc", "abd"));
    }

    /// A server's group of more than 200 people comes back whole (up to what a group holds),
    /// with what comes after its members: it was cut to about 200, and saving it took the rest
    /// off the server.
    #[test]
    fn a_large_groups_members_are_all_read() {
        let mut text = String::from("BEGIN:VCARD\r\nVERSION:4.0\r\nUID:big\r\nFN:Everyone\r\n");
        for i in 0..MEMBERS_MAX + 20 {
            text.push_str(&format!("MEMBER:mailto:p{i}@studio.example\r\n"));
        }
        text.push_str("KIND:group\r\n");
        for i in 0..250 {
            text.push_str(&format!("X-OTHER-{i}:x\r\n"));
        }
        text.push_str("END:VCARD\r\n");
        let cards = super::super::parse(&text);
        let [big] = cards.as_slice() else { panic!("one card: {cards:?}") };
        assert!(big.is_group(), "its kind, after its members, is read");
        assert_eq!(big.members().len(), MEMBERS_MAX);
        assert_eq!(big.extra.len(), MEMBERS_MAX + 200, "the other lines keep their own cap");
    }
}
