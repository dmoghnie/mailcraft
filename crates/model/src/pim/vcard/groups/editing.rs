//! Contact groups made and changed here (gap 25): a new group's card, and a group's members
//! written back in the form its card already has them (vCard 4's `MEMBER`, or Apple's
//! `X-ADDRESSBOOKSERVER-MEMBER` beside its `X-ADDRESSBOOKSERVER-KIND`), so a server's group
//! stays one its own apps read. A group imported from an Outlook data file starts its note with
//! the list of its members that are addresses, with their names (Outlook keeps a name with each);
//! changed here, the list is kept to the members it has.

use super::super::Card;
use super::{Member, PEOPLE_MAX, property, same_uid};

/// The most members a group made or changed here holds.
pub const MEMBERS_MAX: usize = PEOPLE_MAX;

/// What a member's line holds: `mailto:` and the address (its few characters a URI can't hold
/// escaped), or the card's UID as a URN (as written, when it's a URI already).
fn member_value(m: &Member) -> Option<String> {
    match m {
        Member::Address(a) => {
            let a = a.trim();
            if !crate::addr::is_valid_email(a) {
                return None;
            }
            let mut out = String::from("mailto:");
            for c in a.chars() {
                match c {
                    '%' | '?' | '#' | '"' => out.push_str(&format!("%{:02X}", u32::from(c))),
                    c if c.is_control() => return None,
                    c => out.push(c),
                }
            }
            Some(out)
        }
        Member::Card(uid) => {
            let uid = uid.trim();
            if uid.is_empty() || uid.chars().any(char::is_control) {
                return None;
            }
            Some(if uid.contains(':') { uid.to_string() } else { format!("urn:uuid:{uid}") })
        }
    }
}

/// Whether two members are the same one: one address in any case, or one card.
fn same_member(a: &Member, b: &Member) -> bool {
    match (a, b) {
        (Member::Address(x), Member::Address(y)) => x.trim().eq_ignore_ascii_case(y.trim()),
        (Member::Card(x), Member::Card(y)) => same_uid(x, y),
        _ => false,
    }
}

/// The addresses among `members`, in order.
fn addresses(members: &[Member]) -> Vec<String> {
    members
        .iter()
        .filter_map(|m| match m {
            Member::Address(a) => Some(a.trim().to_string()),
            Member::Card(_) => None,
        })
        .collect()
}

/// The names of `addresses` from a note that starts with their list, as an import writes it (a
/// line each, `Name <address>` or the address alone, then an empty line), and the note after it:
/// `None` when it doesn't start so.
pub fn listed_names(note: &str, addresses: &[String]) -> Option<(Vec<String>, String)> {
    if addresses.is_empty() {
        return None;
    }
    let note = note.replace("\r\n", "\n");
    let (head, tail) = note.split_once("\n\n").unwrap_or((&note, ""));
    let lines: Vec<&str> = head.lines().collect();
    if lines.len() != addresses.len() {
        return None;
    }
    let names = lines
        .iter()
        .zip(addresses)
        .map(|(l, a)| match l.strip_suffix(&format!("<{a}>")) {
            _ if *l == a => Some(String::new()),
            Some(n) if !n.trim().is_empty() => Some(n.trim_end().to_string()),
            _ => None,
        })
        .collect::<Option<Vec<String>>>()?;
    Some((names, tail.trim().to_string()))
}

/// A group's note that starts with the list of `people` (their names and addresses), as
/// [`listed_names`] reads it, `rest` after it. A name is written on one line: on more, the list
/// would no longer be read as one.
pub fn with_listed(people: &[(String, String)], rest: &str) -> String {
    let one_line = |n: &str| n.split_whitespace().collect::<Vec<_>>().join(" ");
    let list: Vec<String> = people.iter().map(|(n, a)| if n.trim().is_empty() { a.clone() } else { format!("{} <{a}>", one_line(n)) }).collect();
    [list.join("\n"), rest.trim().to_string()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
}

impl Card {
    /// A new contact group's card, by its UID and name, with no members yet: vCard 4's
    /// `KIND:group`, or (`apple`) a vCard 3.0 card with Apple's kind, as the address books of
    /// Apple's servers keep their groups.
    pub fn new_group(uid: &str, name: &str, apple: bool) -> Card {
        let (version, kind) = if apple { ("3.0", "X-ADDRESSBOOKSERVER-KIND:group") } else { ("", "KIND:group") };
        Card { uid: uid.into(), name: name.trim().into(), extra: vec![kind.into()], version: version.into(), ..Default::default() }
    }

    /// Whether a group has more member lines than a group changed here holds ([`MEMBERS_MAX`]):
    /// one read from a card was cut to one more than that, and one imported keeps them all.
    /// Writing its members again, or a cut one at all, would take the rest away.
    pub fn members_over(&self) -> bool {
        let lines =
            self.extra.iter().filter_map(|l| property(l)).filter(|(name, _)| matches!(name.as_str(), "MEMBER" | "X-ADDRESSBOOKSERVER-MEMBER"));
        self.is_group() && lines.count() > MEMBERS_MAX
    }

    /// Whether its card is a group's in Apple's form (its kind `X-ADDRESSBOOKSERVER-KIND`).
    fn apple_group(&self) -> bool {
        self.extra.iter().filter_map(|l| property(l)).any(|(name, _)| name == "X-ADDRESSBOOKSERVER-KIND")
    }

    /// A group's members made `members` (each once, at most [`MEMBERS_MAX`]; one that can't be
    /// written left out), its other lines as they were: in the form its kind has. The list of
    /// members its note starts with, when it has one, is kept to its addresses, the names it had
    /// for them kept and those in `names` (address, name) given to new ones. Nothing for a card
    /// that isn't a group's.
    pub fn set_members(&mut self, members: &[Member], names: &[(String, String)]) {
        if !self.is_group() {
            return;
        }
        let mut kept: Vec<Member> = Vec::new();
        for m in members {
            if kept.len() < MEMBERS_MAX && member_value(m).is_some() && !kept.iter().any(|k| same_member(k, m)) {
                kept.push(m.clone());
            }
        }
        let before = addresses(&self.members());
        if let Some((old, rest)) = listed_names(&self.note, &before) {
            let name_of = |a: &str| {
                let given = names.iter().find(|(x, _)| x.trim().eq_ignore_ascii_case(a)).map(|(_, n)| n.clone());
                let had = before.iter().zip(&old).find(|(x, _)| x.eq_ignore_ascii_case(a)).map(|(_, n)| n.clone());
                given.filter(|n| !n.trim().is_empty()).or(had).unwrap_or_default()
            };
            let people: Vec<(String, String)> = addresses(&kept).into_iter().map(|a| (name_of(&a), a)).collect();
            self.note = with_listed(&people, &rest);
        }
        let prop = if self.apple_group() { "X-ADDRESSBOOKSERVER-MEMBER" } else { "MEMBER" };
        self.extra.retain(|l| !property(l).is_some_and(|(name, _)| matches!(name.as_str(), "MEMBER" | "X-ADDRESSBOOKSERVER-MEMBER")));
        self.extra.extend(kept.iter().filter_map(member_value).map(|v| format!("{prop}:{v}")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(a: &str) -> Member {
        Member::Address(a.into())
    }

    fn card(uid: &str) -> Member {
        Member::Card(uid.into())
    }

    #[test]
    fn a_new_group_is_written_and_read_back_in_either_form() {
        for apple in [false, true] {
            let mut g = Card::new_group("g1", " Crew ", apple);
            g.set_members(&[addr("ana@x.example"), card("p1"), card("urn:uuid:p2"), addr("Ana@X.example"), addr("not one"), card("")], &[]);
            let text = super::super::super::write(&g);
            let back = super::super::super::parse(&text);
            let [back] = back.as_slice() else { panic!("one card: {text}") };
            assert!(back.is_group(), "{text}");
            assert_eq!(back.name, "Crew");
            assert_eq!(back.members(), [addr("ana@x.example"), card("urn:uuid:p1"), card("urn:uuid:p2")], "each once, the bad ones left out");
            let (version, member) =
                if apple { ("VERSION:3.0", "X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:p1") } else { ("VERSION:4.0", "MEMBER:urn:uuid:p1") };
            assert!(text.contains(version) && text.contains(member), "{text}");
        }
    }

    #[test]
    fn members_change_in_the_form_the_card_has_them_and_its_other_lines_stay() {
        let mut g = Card {
            uid: "g".into(),
            name: "Team".into(),
            extra: vec!["X-ADDRESSBOOKSERVER-KIND:group".into(), "item1.X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:a".into(), "X-OTHER:kept".into()],
            version: "3.0".into(),
            ..Default::default()
        };
        g.set_members(&[card("urn:uuid:b"), addr("c%d?@x.example")], &[]);
        assert_eq!(
            g.extra,
            [
                "X-ADDRESSBOOKSERVER-KIND:group",
                "X-OTHER:kept",
                "X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:b",
                "X-ADDRESSBOOKSERVER-MEMBER:mailto:c%25d%3F@x.example"
            ]
        );
        assert_eq!(g.members(), [card("urn:uuid:b"), addr("c%d?@x.example")], "an address read back as it was");
        // A person's card is left alone.
        let mut p = Card { uid: "p".into(), extra: vec!["MEMBER:mailto:z@x.example".into()], ..Default::default() };
        p.set_members(&[addr("y@x.example")], &[]);
        assert_eq!(p.extra, ["MEMBER:mailto:z@x.example"]);
    }

    #[test]
    fn the_list_an_import_put_in_the_note_is_kept_to_the_members() {
        let mut g = Card::new_group("g", "Crew", false);
        g.set_members(&[addr("ana@x.example"), addr("ben@x.example")], &[]);
        g.note = with_listed(&[("Ana Lima".into(), "ana@x.example".into()), (String::new(), "ben@x.example".into())], "Bring snacks.");
        assert_eq!(g.note, "Ana Lima <ana@x.example>\nben@x.example\n\nBring snacks.");
        g.set_members(&[addr("ana@x.example"), card("cy"), addr("dee@x.example")], &[("dee@x.example".into(), "Dee Ruiz".into())]);
        assert_eq!(g.note, "Ana Lima <ana@x.example>\nDee Ruiz <dee@x.example>\n\nBring snacks.");
        g.set_members(&[card("cy")], &[]);
        assert_eq!(g.note, "Bring snacks.", "no addresses, no list");
        // A note that isn't such a list is left as it is.
        g.note = "Just a note".into();
        g.set_members(&[addr("eve@x.example")], &[]);
        assert_eq!(g.note, "Just a note");
        assert_eq!(listed_names("Ana <ana@x.example>", &["ana@x.example".into()]), Some((vec!["Ana".into()], String::new())));
        assert_eq!(listed_names("Someone else", &["ana@x.example".into()]), None);
    }

    /// A name given on more than one line is written on one: the list stays one the next change
    /// reads (it was taken for the note's own text, and kept the people taken out).
    #[test]
    fn a_name_on_several_lines_keeps_the_list_readable() {
        let mut g = Card::new_group("g", "Crew", false);
        g.set_members(&[addr("ana@x.example")], &[]);
        g.note = with_listed(&[(String::new(), "ana@x.example".into())], "Sundays.");
        g.set_members(&[addr("ana@x.example"), addr("ben@x.example")], &[("ben@x.example".into(), "Ben\n\nOde".into())]);
        assert_eq!(g.note, "ana@x.example\nBen Ode <ben@x.example>\n\nSundays.");
        g.set_members(&[addr("ben@x.example")], &[]);
        assert_eq!(g.note, "Ben Ode <ben@x.example>\n\nSundays.");
    }

    #[test]
    fn a_group_holds_at_most_so_many_members() {
        let many: Vec<Member> = (0..=MEMBERS_MAX).map(|i| addr(&format!("p{i}@x.example"))).collect();
        let mut g = Card::new_group("g", "Big", false);
        g.set_members(&many, &[]);
        assert_eq!(g.members().len(), MEMBERS_MAX);
        assert!(!g.members_over(), "as many as it holds isn't more");
    }
}
