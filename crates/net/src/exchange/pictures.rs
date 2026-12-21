//! Contacts' pictures in a Microsoft 365 (Graph) account's own contacts (gap 12). Exchange keeps a
//! contact's picture apart from its fields (Graph's contact `photo`), so a card's `PHOTO` is sent
//! after its fields, and read back apart. On-premises Exchange (EWS) reads and keeps them its own
//! way (`ews_pim/photo.rs`, issue #533).
//!
//! Each contact says whether it has a picture (`PidLidHasPicture`), but not
//! the picture itself: reading every one at every sync would be a request a contact. So a
//! contact keeps the picture it had here while the server's version of it is the one read
//! before, and the one just sent; a contact new or changed there has its picture read, a few
//! each sync ([`MAX_READ`]), the rest at the next.

use std::collections::HashMap;

use mailcraft_model::pim::{Pim, StoredCard};
use mailcraft_model::vcard::{Card, PictureThere};

use crate::{NetError, Result};

/// The most contacts' pictures read in one sync.
pub(crate) const MAX_READ: usize = 25;

/// What's known here of the account's contacts' pictures, as a sync reads them back.
pub(crate) struct Pictures {
    /// The pictures of the contacts here, by their item (`href`): their version, and the picture.
    here: HashMap<String, (String, Known)>,
    /// The contacts sent this sync, by their item: the picture each was sent with.
    sent: HashMap<String, Known>,
    read: usize,
}

/// What a card here knows of its contact's picture there.
#[derive(Clone)]
enum Known {
    Picture(Vec<u8>),
    /// One that couldn't be read ([`PictureThere::Unreadable`]): not asked for again while the
    /// contact there is as it was.
    Unreadable,
    /// Nothing, or one not read yet ([`PictureThere::Later`]): to be read.
    Nothing,
}

impl Known {
    fn of(card: &Card) -> Known {
        match (mailcraft_mime::card_photo(card), card.picture_there()) {
            (Some(p), _) => Known::Picture(p),
            (None, Some(PictureThere::Unreadable)) => Known::Unreadable,
            (None, Some(PictureThere::Later) | None) => Known::Nothing,
        }
    }
}

impl Pictures {
    /// What `pim` has of its contacts' pictures, and of those `pushed` this sync.
    pub(crate) fn new(pim: &Pim, pushed: &[StoredCard]) -> Pictures {
        let here = pim
            .cards
            .iter()
            .filter(|k| !k.href.is_empty() && !k.etag.is_empty())
            .map(|k| (k.href.clone(), (k.etag.clone(), Known::of(&k.card))))
            .collect();
        let sent = pushed.iter().map(|k| (k.href.clone(), Known::of(&k.card))).collect();
        Pictures { here, sent, read: 0 }
    }

    /// Give `card`, the contact at `href` read at version `etag`, its picture: none when the
    /// server says it has none (`has`); else the one sent this sync, or the one here while the
    /// version is the same; else (a contact sent without one, or kept here from before pictures
    /// were read) the one `read` gets, while this sync may still read one; past those, it's
    /// noted as one to read later ([`PictureThere::Later`]). One that couldn't be
    /// read (refused, not a picture, too big, or none given after all) is noted on the card as
    /// that ([`PictureThere::Unreadable`]), and isn't asked for again while the contact there is
    /// as it was: asked at every sync, the same few would take every sync's reads, and the
    /// contacts after them would never have theirs read. A server that can't be reached, or
    /// that refuses the sign-in, is an error: it stops the sync, as the contacts' listing failing
    /// would, rather than each picture left waiting for it in turn.
    pub(crate) fn give(&mut self, card: &mut Card, href: &str, etag: &str, has: bool, read: impl FnOnce() -> Result<Option<Vec<u8>>>) -> Result<()> {
        if !has {
            return Ok(());
        }
        let sent = self.sent.get(href).filter(|k| !matches!(k, Known::Nothing));
        let here = self.here.get(href).filter(|(was, _)| was == etag).map(|(_, known)| known);
        let picture = match sent.or(here).cloned().unwrap_or(Known::Nothing) {
            Known::Picture(p) => Some(p),
            Known::Unreadable => None,
            Known::Nothing if self.read < MAX_READ => {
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
            // Read at a later sync; noted meanwhile, so a change here keeps it there.
            Known::Nothing => {
                card.set_picture_there(Some(PictureThere::Later));
                return Ok(());
            }
        };
        match picture.filter(|p| !p.is_empty() && p.len() <= crate::ews::MAX_PHOTO) {
            Some(p) => card.set_photo(Some((mailcraft_mime::picture_kind(&p), &p))),
            None => card.set_picture_there(Some(PictureThere::Unreadable)),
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

    /// A picture that couldn't be read is noted as that, and not read again while the contact
    /// there is as it was: read again at every sync, the same few took every sync's reads, and
    /// the contacts after them never had theirs. Changed there, it's read again.
    #[test]
    fn a_picture_that_couldnt_be_read_isnt_read_again() {
        let n = std::cell::Cell::new(0);
        let failing = || {
            n.set(n.get() + 1);
            Err(NetError::Protocol("the response is larger than 512 KB".into()))
        };
        let mut p = Pictures::new(&Pim::default(), &[]);
        let (mut big, mut none) = (card_with(None), card_with(None));
        p.give(&mut big, "contact:1", "v1", true, failing).unwrap();
        p.give(&mut none, "contact:2", "v1", true, || Ok(None)).unwrap();
        assert_eq!(n.get(), 1);
        let stored = |href: &str, card: Card| StoredCard { book: "b".into(), href: href.into(), etag: "v1".into(), card, dirty: false };
        let pim = Pim { cards: vec![stored("contact:1", big), stored("contact:2", none)], ..Default::default() };
        let mut p = Pictures::new(&pim, &[]);
        for href in ["contact:1", "contact:2"] {
            let mut c = card_with(None);
            p.give(&mut c, href, "v1", true, failing).unwrap();
            assert_eq!(c.picture_there(), Some(PictureThere::Unreadable), "{href} still noted");
        }
        assert_eq!(n.get(), 1, "not read again");
        let mut c = card_with(None);
        p.give(&mut c, "contact:1", "v2", true, failing).unwrap();
        assert_eq!(n.get(), 2, "changed there: read again");
    }
}
