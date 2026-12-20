//! People's photos (issue #223), shown where their initials were: a contact's own, as its card
//! has it (vCard's `PHOTO`, inline), else the one the organisation has, asked of an Exchange
//! account's own server (on premises, or online through Graph: gap 12) as the person is shown
//! ([`Job::FetchPhoto`]). An account's own photo is asked of that account, so it shows wherever
//! its address has an avatar. A photo at a web address isn't fetched: only the user's own
//! servers are asked anything.

use std::collections::HashMap;
use std::sync::Arc;

use super::*;

/// The most people whose photo, or that they have none, is kept.
const MAX_KNOWN: usize = 2_000;
/// The most asked of servers at once.
const MAX_ASKING: usize = 8;
/// How long a server's "none", or a failure to ask, stands before it's asked again.
const NONE_FOR: i64 = 6 * 3600;
/// How long a question unanswered stands (a worker gone) before it's asked again.
const ASKING_FOR: i64 = 120;
/// The largest photo kept.
const MAX_BYTES: usize = 512 * 1024;

/// What's known of each person's photo, by address in lower case.
#[derive(Debug, Default)]
pub struct Photos {
    known: HashMap<String, Known>,
    /// The contacts' photos, by address, as read at `cards_at` ([`Session::pim_revision`]).
    cards: HashMap<String, Arc<[u8]>>,
    /// The same photos by contact (its uid): one with no address has only this (issue #421).
    people: HashMap<String, Arc<[u8]>>,
    cards_at: Option<u64>,
    /// Bumped whenever a photo comes or goes: what the window drew from may have changed.
    pub rev: u64,
}

#[derive(Debug)]
enum Known {
    Asking { since: i64 },
    Have(Arc<[u8]>),
    None { at: i64 },
}

/// Lower case, trimmed: how photos are kept.
fn key(email: &str) -> String {
    email.trim().to_lowercase()
}

pub use mailcraft_mime::card_photo;

/// Whether the organisation's photos are asked of `a`'s server: Exchange's, on premises (EWS)
/// or online (Graph).
fn asks_photos(a: &AccountState) -> bool {
    (a.config.ews.is_some() || a.config.graph.is_some()) && !a.is_local()
}

impl Session {
    /// The photo of the person at `email`, when one's known: their contact's, else their
    /// organisation's.
    pub fn photo(&self, email: &str) -> Option<Arc<[u8]>> {
        let k = key(email);
        if let Some(p) = self.photos.cards.get(&k) {
            return Some(p.clone());
        }
        match self.photos.known.get(&k) {
            Some(Known::Have(p)) => Some(p.clone()),
            _ => None,
        }
    }

    /// The contact `uid`'s own photo, whether it has an address or not.
    pub fn contact_photo(&self, uid: &str) -> Option<Arc<[u8]>> {
        self.photos.people.get(uid).cloned()
    }

    /// The people shown now: their contacts' photos read (when the address books changed), and
    /// the organisation's server asked for those it hasn't been yet.
    pub fn want_photos(&mut self, emails: &[String]) {
        if self.photos.cards_at != Some(self.pim_revision) {
            self.read_card_photos();
        }
        if !self.accounts.iter().any(asks_photos) {
            return;
        }
        let now = self.clock.now;
        let mut asking = self.photos.known.values().filter(|k| matches!(k, Known::Asking { since } if now - since < ASKING_FOR)).count();
        for email in emails {
            let k = key(email);
            if asking >= MAX_ASKING || !k.contains('@') || k.len() > 320 || self.photos.cards.contains_key(&k) {
                continue;
            }
            let stale = match self.photos.known.get(&k) {
                None => true,
                Some(Known::Have(_)) => false,
                Some(Known::Asking { since }) => now - since >= ASKING_FOR,
                Some(Known::None { at }) => now - at >= NONE_FOR,
            };
            let Some(account) = self.photo_account(&k) else { continue };
            if !stale {
                continue;
            }
            if self.photos.known.len() >= MAX_KNOWN && !self.photos.known.contains_key(&k) {
                // The answers with no photo go first; those with one if that's not enough.
                self.photos.known.retain(|_, v| !matches!(v, Known::None { .. }));
                if self.photos.known.len() >= MAX_KNOWN {
                    self.photos.known.clear();
                    self.photos.rev = self.photos.rev.wrapping_add(1);
                }
            }
            self.photos.known.insert(k.clone(), Known::Asking { since: now });
            self.jobs.push(Job::FetchPhoto { account, email: k });
            asking += 1;
        }
    }

    /// What a server said of someone's photo.
    pub(crate) fn photo_came(&mut self, email: &str, photo: Option<Vec<u8>>, error: Option<String>) {
        let k = key(email);
        // Only an answer asked for is kept (a server can't put photos here unasked).
        if !matches!(self.photos.known.get(&k), Some(Known::Asking { .. })) {
            return;
        }
        if let Some(e) = &error {
            log::info!("photo: {e}");
        }
        let now = self.clock.now;
        let known = match photo.filter(|p| !p.is_empty() && p.len() <= MAX_BYTES) {
            Some(p) => Known::Have(p.into()),
            None => Known::None { at: now },
        };
        self.photos.known.insert(k, known);
        self.photos.rev = self.photos.rev.wrapping_add(1);
    }

    /// The account `email`'s photo is asked of: the account it's the address of, when that's an
    /// Exchange one (its own photo); else an Exchange account of the same domain (its
    /// organisation's), else the first.
    fn photo_account(&self, email: &str) -> Option<String> {
        let exchange = || self.accounts.iter().filter(|a| asks_photos(a));
        let domain = |a: &str| a.rsplit_once('@').map(|(_, d)| d.trim().to_ascii_lowercase()).unwrap_or_default();
        exchange()
            .find(|a| a.config.email.trim().eq_ignore_ascii_case(email))
            .or_else(|| exchange().find(|a| domain(&a.config.email) == domain(email)))
            .or_else(|| exchange().next())
            .map(|a| a.config.id.clone())
    }

    /// Every contact's photo, by the contact and by each of its addresses (the first card with
    /// one wins).
    fn read_card_photos(&mut self) {
        let mut cards: HashMap<String, Arc<[u8]>> = HashMap::new();
        let mut people: HashMap<String, Arc<[u8]>> = HashMap::new();
        for p in self.pim.values() {
            for c in &p.cards {
                let emails: Vec<String> = c.card.emails.iter().map(|e| key(&e.value)).filter(|e| !cards.contains_key(e)).collect();
                let Some(photo) = card_photo(&c.card) else { continue };
                let photo: Arc<[u8]> = photo.into();
                if people.len() < MAX_KNOWN {
                    people.entry(c.card.uid.clone()).or_insert_with(|| photo.clone());
                }
                for e in emails {
                    if cards.len() < MAX_KNOWN {
                        cards.insert(e, photo.clone());
                    }
                }
            }
        }
        self.photos.rev = self.photos.rev.wrapping_add(1);
        self.photos.cards = cards;
        self.photos.people = people;
        self.photos.cards_at = Some(self.pim_revision);
    }
}
