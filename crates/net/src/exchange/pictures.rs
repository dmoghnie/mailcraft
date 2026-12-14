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

use crate::Result;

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
    /// version is the same; else the one `read` gets, while this sync may still read one. One
    /// that couldn't be read is none, and read at the next sync.
    pub(crate) fn give(&mut self, card: &mut Card, href: &str, etag: &str, has: bool, read: impl FnOnce() -> Result<Option<Vec<u8>>>) {
        if !has {
            return;
        }
        let kept = match (self.sent.get(href), self.here.get(href)) {
            (Some(sent), _) => sent.clone(),
            (None, Some((was, picture))) if was == etag && picture.is_some() => picture.clone(),
            _ if self.read < MAX_READ => {
                self.read += 1;
                read().unwrap_or_else(|e| {
                    log::info!("a contact's picture: {e}");
                    None
                })
            }
            _ => None,
        };
        if let Some(p) = kept.filter(|p| !p.is_empty() && p.len() <= crate::ews::MAX_PHOTO) {
            card.set_photo(Some((mailcraft_mime::picture_kind(&p), &p)));
        }
    }
}
