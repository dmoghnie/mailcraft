//! Contact groups in a recipient box (gap 25): a group in the address book has no address of its
//! own, so it's put in To, Cc or Bcc as its name and a stand-in that is no address,
//! `Family <group:urn:uuid:…>` (the card's UID, what isn't plain in it written `%XX`). The
//! stand-in is never sent to: the group's people go in its place
//! ([`crate::vcard::everyone`]). It has no `@`, so it never reads as an address
//! ([`super::parse_list`] refuses it), and an address never reads as one.

use std::fmt::Write as _;

use super::{EmailAddress, parse_loose, split_outside_quotes};

/// What a group's stand-in starts with.
const PREFIX: &str = "group:";

/// The longest UID a stand-in holds, in bytes (a card's is a UUID, or a server's short name).
const UID_MAX: usize = 512;

/// A byte written as it is in a stand-in: what can't end an entry, nor make it read as an address.
fn plain(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b':')
}

/// The stand-in for the contact group whose card's UID is `uid`.
pub fn group_address(uid: &str) -> String {
    let mut out = String::with_capacity(PREFIX.len() + uid.len());
    out.push_str(PREFIX);
    for b in uid.trim().bytes() {
        if plain(b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// The UID of the contact group `email` stands in for: `None` when it isn't a group's stand-in.
pub fn group_uid(email: &str) -> Option<String> {
    let e = email.trim();
    let rest = e.get(PREFIX.len()..).filter(|_| e.get(..PREFIX.len()).is_some_and(|p| p.eq_ignore_ascii_case(PREFIX)))?;
    if rest.is_empty() || rest.len() > UID_MAX * 3 {
        return None;
    }
    let b = rest.as_bytes();
    let mut bytes = Vec::with_capacity(b.len());
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        let hex = |j: usize| b.get(j).and_then(|h| char::from(*h).to_digit(16));
        match (c, hex(i + 1), hex(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                bytes.push(u8::try_from(hi * 16 + lo).ok()?);
                i += 3;
            }
            (c, _, _) if plain(c) => {
                bytes.push(c);
                i += 1;
            }
            _ => return None,
        }
    }
    String::from_utf8(bytes).ok().filter(|u| !u.trim().is_empty() && u.len() <= UID_MAX && !u.chars().any(char::is_control))
}

/// A contact group as it's put in a recipient box: its name, and its stand-in.
pub fn group_entry(name: &str, uid: &str) -> EmailAddress {
    EmailAddress::new(name.trim(), group_address(uid))
}

/// An entry of a recipient box that's a contact group's (`Family <group:…>`): its name, and
/// its stand-in as the address. `None` for anything else, an address among them.
pub fn parse_group(entry: &str) -> Option<EmailAddress> {
    let a = parse_loose(entry.trim())?;
    group_uid(&a.email)?;
    Some(a)
}

/// [`super::parse_list`], a contact group's entry read too (its stand-in as its address): what
/// a box holds that's neither, as the error.
pub fn parse_with_groups(input: &str) -> Result<Vec<EmailAddress>, String> {
    let mut out = Vec::new();
    let mut bad = Vec::new();
    for part in split_outside_quotes(input) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        match super::parse_one(part).or_else(|| parse_group(part)) {
            Some(a) => out.push(a),
            None => bad.push(part.to_string()),
        }
    }
    if bad.is_empty() { Ok(out) } else { Err(bad.join(", ")) }
}

#[cfg(test)]
mod tests {
    use super::super::{is_valid_email, parse_list, parse_valid};
    use super::*;

    #[test]
    fn a_uid_comes_back_from_its_stand_in_and_the_stand_in_is_no_address() {
        for uid in ["urn:uuid:4fbe8971-0bc3-424c-9c26-36c3e1eff6b1", "a b;c,d<e>\"f\"", "ann@x.example", "Ünïcödé 名前", "50%"] {
            let s = group_address(uid);
            assert_eq!(group_uid(&s).as_deref(), Some(uid), "{s}");
            assert!(!s.contains(['@', ';', ',', '<', '>', '"', ' ']), "{s}");
            assert!(!is_valid_email(&s), "{s}");
        }
        assert_eq!(group_address("urn:uuid:ab-12"), "group:urn:uuid:ab-12");
        // Not a stand-in: an address, another scheme, nothing, a broken escape, too long.
        for not in ["group:x@y.example", "ann@x.example", "group:", "groups:x", "group:%zz", "group:%", "group:a b", "group:%00%20"] {
            assert!(group_uid(not).is_none(), "{not}");
        }
        assert!(group_uid(&format!("group:{}", "a".repeat(UID_MAX + 1))).is_none());
        assert_eq!(group_uid("GROUP:abc").as_deref(), Some("abc"));
    }

    #[test]
    fn a_groups_entry_reads_as_one_but_never_as_an_address() {
        let entry = group_entry("Family, close", "urn:uuid:f1").to_string();
        assert_eq!(entry, "\"Family, close\" <group:urn:uuid:f1>");
        let g = parse_group(&entry).expect("a group's entry");
        assert_eq!((g.name.as_str(), group_uid(&g.email).as_deref()), ("Family, close", Some("urn:uuid:f1")));
        assert!(parse_group("Zoe <zoe@x.example>").is_none());
        assert!(parse_group("Family").is_none());
        // Sent, it's refused; kept, left out: never an address that goes out.
        let field = format!("zoe@x.example; {entry}; ");
        assert_eq!(parse_list(&field).unwrap_err(), entry);
        assert_eq!(parse_valid(&field), [EmailAddress::new("", "zoe@x.example")]);
        let both = parse_with_groups(&field).unwrap();
        assert_eq!(both.len(), 2);
        assert_eq!(parse_with_groups("zoe@x.example; nobody").unwrap_err(), "nobody");
    }
}
