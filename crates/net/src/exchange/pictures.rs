//! Contacts' pictures in an Exchange account's own contacts (gap 12). Exchange keeps a contact's
//! picture apart from its fields (Graph's contact `photo`, EWS's file attachment marked
//! `IsContactPhoto`), so a card's `PHOTO` is sent after its fields, and read back apart.
//!
//! Each contact says whether it has a picture (`PidLidHasPicture`, EWS's `HasPicture`), but not
//! the picture itself: reading every one at every sync would be a request a contact. So a
//! contact keeps the picture it had here while the server's version of it is the one read
//! before, and the one just sent; a contact new or changed there has its picture read, a few
//! each sync ([`MAX_READ`]), the rest at the next.

use std::collections::HashMap;

use mailcraft_model::pim::{Pim, StoredCard};
use mailcraft_model::vcard::Card;

use crate::{NetError, Result};

/// The most contacts' pictures read in one sync.
pub(crate) const MAX_READ: usize = 25;

/// What's known here of the account's contacts' pictures, as a sync reads them back.
pub(crate) struct Pictures {
    /// The pictures of the contacts here, by their item (`href`): their version, and the picture.
    here: HashMap<String, (String, Option<Vec<u8>>)>,
    /// The contacts sent this sync, by their item: the picture each was sent with.
    sent: HashMap<String, Option<Vec<u8>>>,
    read: usize,
}

impl Pictures {
    /// What `pim` has of its contacts' pictures, and of those `pushed` this sync.
    pub(crate) fn new(pim: &Pim, pushed: &[StoredCard]) -> Pictures {
        let here = pim
            .cards
            .iter()
            .filter(|k| !k.href.is_empty() && !k.etag.is_empty())
            .map(|k| (k.href.clone(), (k.etag.clone(), mailcraft_mime::card_photo(&k.card))))
            .collect();
        let sent = pushed.iter().map(|k| (k.href.clone(), mailcraft_mime::card_photo(&k.card))).collect();
        Pictures { here, sent, read: 0 }
    }

    /// Give `card`, the contact at `href` read at version `etag`, its picture: none when the
    /// server says it has none (`has`); else the one sent this sync, or the one here while the
    /// version is the same; else (a contact sent without one, or kept here from before pictures
    /// were read) the one `read` gets, while this sync may still read one. One that couldn't be
    /// read is none, and read at the next sync. A server that can't be reached, or that refuses
    /// the sign-in, is an error: it stops the sync, as the contacts' listing failing would,
    /// rather than each picture left waiting for it in turn.
    pub(crate) fn give(&mut self, card: &mut Card, href: &str, etag: &str, has: bool, read: impl FnOnce() -> Result<Option<Vec<u8>>>) -> Result<()> {
        if !has {
            return Ok(());
        }
        let sent = self.sent.get(href).cloned().flatten();
        let here = self.here.get(href).filter(|(was, _)| was == etag).and_then(|(_, picture)| picture.clone());
        let kept = match sent.or(here) {
            Some(p) => Some(p),
            None if self.read < MAX_READ => {
                self.read += 1;
                match read() {
                    Ok(p) => p,
                    Err(e) if of_the_picture(&e) => {
                        log::info!("a contact's picture: {e}");
                        None
                    }
                    Err(e) => return Err(e),
                }
            }
            None => None,
        };
        if let Some(p) = kept.filter(|p| !p.is_empty() && p.len() <= crate::ews::MAX_PHOTO) {
            card.set_photo(Some((mailcraft_mime::picture_kind(&p), &p)));
        }
        Ok(())
    }
}

/// Whether reading a picture failed for that picture alone (the server refused it, or what came
/// back isn't one, or is too big), the server still there for the others: not when it couldn't
/// be reached or the sign-in was refused, which every request after would meet too.
fn of_the_picture(e: &NetError) -> bool {
    matches!(e, NetError::Protocol(_) | NetError::No(_) | NetError::NoFolder(_) | NetError::Bad(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card_with(picture: Option<&[u8]>) -> Card {
        let mut c = Card { uid: "u".into(), name: "Ana".into(), ..Default::default() };
        c.set_photo(picture.map(|p| ("jpeg", p)));
        c
    }

    /// A few read each sync, the rest at the next; one sent without a picture, though the
    /// server has one, is read; one with none there has none, whatever is here.
    #[test]
    fn pictures_are_kept_or_read_a_few_at_a_time() {
        let pic: &[u8] = b"\xff\xd8\xff\xe0pic";
        let here = StoredCard { book: "b".into(), href: "contact:1".into(), etag: "v1".into(), card: card_with(Some(pic)), dirty: false };
        let sent = StoredCard { href: "contact:2".into(), card: card_with(None), ..here.clone() };
        let mut p = Pictures::new(&Pim { cards: vec![here], ..Default::default() }, &[sent]);
        let read = |n: &std::cell::Cell<usize>| {
            n.set(n.get() + 1);
            Ok(Some(pic.to_vec()))
        };
        let n = std::cell::Cell::new(0);
        let given = |p: &mut Pictures, href: &str, etag: &str, has: bool| {
            let mut c = card_with(None);
            p.give(&mut c, href, etag, has, || read(&n)).unwrap();
            mailcraft_mime::card_photo(&c)
        };
        assert_eq!(given(&mut p, "contact:1", "v1", true).as_deref(), Some(pic), "kept");
        assert_eq!(n.get(), 0);
        assert_eq!(given(&mut p, "contact:1", "v1", false), None, "none there");
        assert_eq!(given(&mut p, "contact:2", "v9", true).as_deref(), Some(pic), "sent without one: read");
        assert_eq!(n.get(), 1);
        for i in 0..MAX_READ + 5 {
            given(&mut p, &format!("contact:new{i}"), "v1", true);
        }
        assert_eq!(n.get(), MAX_READ, "the rest at the next sync");
    }

    /// A server that can't be reached stops the sync at the first picture, rather than each of
    /// the others waiting out its own timeout; a picture the server refuses, or that isn't one,
    /// is that contact's alone, and the others are still read.
    #[test]
    fn a_server_gone_stops_the_sync_a_bad_picture_doesnt() {
        let mut p = Pictures::new(&Pim::default(), &[]);
        let mut c = card_with(None);
        let gone = p.give(&mut c, "contact:1", "v1", true, || Err(NetError::Io(std::io::Error::from(std::io::ErrorKind::TimedOut))));
        assert!(matches!(gone, Err(NetError::Io(_))), "{gone:?}");
        let closed = p.give(&mut c, "contact:2", "v1", true, || Err(NetError::Closed("HTTP 503".into())));
        assert!(matches!(closed, Err(NetError::Closed(_))), "{closed:?}");
        let bad = p.give(&mut c, "contact:3", "v1", true, || Err(NetError::Protocol("the photo isn't a picture".into())));
        assert!(bad.is_ok() && mailcraft_mime::card_photo(&c).is_none(), "{bad:?}");
    }
}
