//! Contact groups in a message's To, Cc and Bcc (gap 25): a group in an address book (a card
//! with members, as one imported from an Outlook data file or synced from a server is kept) is
//! suggested as its name is typed and listed in the address book; put in a box, it's its name
//! and a stand-in that is no address ([`addr::group_address`]). Expand puts its people in its
//! place; sent without, its people go, each at their address, never the stand-in. The groups
//! inside it are expanded too ([`vcard::everyone`]: once each, capped in depth and count).

use mailcraft_model::addr::groups::may_hold_group;
use mailcraft_model::pim::StoredCard;
use mailcraft_model::vcard::{self, Card, Cut, Everyone};

use super::*;

/// The most contact groups suggested at once, before the people.
const SUGGESTED_MAX: usize = 3;

/// A box's entries, what's still being typed after them as one too (a message is sent with it).
pub(super) fn all_entries(text: &str) -> Vec<String> {
    let (ranges, at) = addr::split_entries(text);
    let mut v: Vec<String> = ranges.into_iter().filter_map(|r| text.get(r)).map(str::to_string).collect();
    let rest = text.get(at..).unwrap_or_default().trim();
    if !rest.is_empty() {
        v.push(rest.to_string());
    }
    v
}

/// What's said of a group whose people weren't all found.
fn cut_text(name: &str, cut: Cut) -> String {
    match cut {
        Cut::TooMany => format!("{name} has more than {} people in it, with the groups inside it", vcard::PEOPLE_MAX),
        Cut::TooDeep => format!("{name} has groups more than {} deep inside it", vcard::DEPTH_MAX),
    }
}

impl Session {
    /// The address books' contact groups, each once (the first card with its UID), with the
    /// account whose book it's in.
    fn contact_group_cards(&self) -> impl Iterator<Item = (&str, &StoredCard)> + '_ {
        let mut seen: Vec<&str> = Vec::new();
        self.accounts
            .iter()
            .filter_map(|a| self.pim.get(&a.config.id).map(|p| (a.config.id.as_str(), p)))
            .flat_map(|(account, p)| p.cards.iter().map(move |c| (account, c)))
            .filter(|(_, c)| !c.card.uid.trim().is_empty() && c.card.is_group())
            .filter(move |(_, c)| {
                let fresh = !seen.contains(&c.card.uid.as_str());
                if fresh {
                    seen.push(c.card.uid.as_str());
                }
                fresh
            })
    }

    /// The contact group whose card's UID is `uid` (as written, else alike: [`vcard::same_uid`]),
    /// and the account whose address book it's in.
    pub(super) fn contact_group(&self, uid: &str) -> Option<(&str, &StoredCard)> {
        let all = || {
            self.accounts
                .iter()
                .filter_map(|a| self.pim.get(&a.config.id).map(|p| (a.config.id.as_str(), p)))
                .flat_map(|(account, p)| p.cards.iter().map(move |c| (account, c)))
        };
        // The UID compared first: whether a card is a group's is read from its lines.
        all()
            .find(|(_, c)| c.card.uid == uid && c.card.is_group())
            .or_else(|| all().find(|(_, c)| vcard::same_uid(&c.card.uid, uid) && c.card.is_group()))
    }

    /// Everyone in the contact group `uid`, as its address book has them: `None` when there's no
    /// such group. With `named`, a person put in by address alone is given the name the address
    /// book or the mail seen has for them.
    pub fn contact_group_people(&self, uid: &str, named: bool) -> Option<Everyone> {
        let (account, group) = self.contact_group(uid)?;
        let own = self.pim.get(account);
        let find = |member: &str| -> Option<&Card> {
            let alike = |c: &&Card| vcard::same_uid(&c.uid, member);
            own.and_then(|p| p.cards.iter().map(|c| &c.card).find(alike))
                .or_else(|| self.pim.values().flat_map(|p| p.cards.iter().map(|c| &c.card)).find(alike))
        };
        let mut e = vcard::everyone(&group.card, &find);
        if named && e.people.iter().any(|p| p.name.trim().is_empty()) {
            let mut names: HashMap<String, String> = HashMap::new();
            for c in self.pim.values().flat_map(|p| &p.cards).filter(|c| !c.card.is_group()) {
                for m in &c.card.emails {
                    names.entry(m.value.trim().to_ascii_lowercase()).or_insert_with(|| c.card.display());
                }
            }
            for p in e.people.iter_mut().filter(|p| p.name.trim().is_empty()) {
                let known = names.get(&p.email.to_ascii_lowercase()).cloned();
                let seen = || self.contacts.as_ref().and_then(|b| b.get(&p.email)).map(|c| c.address.name.clone());
                p.name = known.or_else(seen).unwrap_or_default();
            }
        }
        Some(e)
    }

    /// The contact groups whose name matches `query` (its start, or a word's), in the address
    /// books' order: as their entries would be put in a box, with how many people are in each.
    pub fn contact_groups_named(&self, query: &str, limit: usize) -> Vec<(EmailAddress, usize)> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        self.contact_group_cards()
            .filter(|(_, c)| {
                let name = c.card.display().to_lowercase();
                name.starts_with(&q) || name.split(|ch: char| ch.is_whitespace() || ch == '-' || ch == '.').any(|w| w.starts_with(&q))
            })
            .take(limit)
            .map(|(_, c)| (addr::groups::group_entry(&c.card.display(), &c.card.uid), self.group_size(&c.card.uid)))
            .collect()
    }

    /// The contact groups an address book lists (`people`, `all`, or `book:<account>:<id>`), those
    /// whose name contains `query` (all for none), by name.
    pub fn contact_groups_listed(&self, source: &str, query: &str) -> Vec<(EmailAddress, usize)> {
        let book = source.strip_prefix("book:").and_then(|b| b.split_once(':'));
        if !(source == "all" || source == "people" || book.is_some()) {
            return Vec::new();
        }
        let q = query.trim().to_lowercase();
        let mut v: Vec<(EmailAddress, usize)> = self
            .contact_group_cards()
            .filter(|(account, c)| book.is_none_or(|(a, b)| *account == a && c.book == b))
            .filter(|(_, c)| q.is_empty() || c.card.display().to_lowercase().contains(&q))
            .map(|(_, c)| (addr::groups::group_entry(&c.card.display(), &c.card.uid), self.group_size(&c.card.uid)))
            .collect();
        v.sort_by_cached_key(|(a, _)| a.name.to_lowercase());
        v
    }

    /// How many people are in the contact group `uid` (0 for none by that UID).
    fn group_size(&self, uid: &str) -> usize {
        self.contact_group_people(uid, false).map_or(0, |e| e.people.len())
    }

    /// The people to suggest for a message's box (To, Cc, Bcc): the contact groups named so
    /// first, a few, then [`Session::suggest_contacts`]'s. A group's address is its stand-in.
    pub fn suggest_recipients(&mut self, query: &str, limit: usize) -> Vec<Contact> {
        let mut out: Vec<Contact> = self
            .contact_groups_named(query, SUGGESTED_MAX.min(limit))
            .into_iter()
            .map(|(address, _)| Contact { address, sent: 0, received: 0, last: 0 })
            .collect();
        let people = self.suggest_contacts(query, limit.saturating_sub(out.len()));
        out.extend(people);
        out
    }

    /// The contact groups in the message's boxes, and how many people are in each, by their
    /// stand-in (lower case): what their chips show, as a distribution group's. Asked for on
    /// every frame, so worked out again only when the boxes or the address books change: each
    /// group is walked through its address book, every member looked for among the cards.
    pub(super) fn contact_group_sizes(&mut self) -> HashMap<String, usize> {
        let Some(c) = self.compose.as_ref() else { return HashMap::new() };
        if ![&c.to, &c.cc, &c.bcc].into_iter().any(|t| may_hold_group(t)) {
            return HashMap::new();
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&c.to, &c.cc, &c.bcc, self.pim_revision).hash(&mut h);
        let at = h.finish();
        if let Some((was, sizes)) = &self.recipient_groups.contact_sizes
            && *was == at
        {
            return sizes.clone();
        }
        let mut out = HashMap::new();
        for text in [&c.to, &c.cc, &c.bcc].into_iter().filter(|t| may_hold_group(t)) {
            for g in all_entries(text).iter().filter_map(|e| addr::parse_group(e)) {
                if let Some(uid) = addr::group_uid(&g.email)
                    && let Some(e) = self.contact_group_people(&uid, false)
                {
                    out.insert(g.email.to_ascii_lowercase(), e.people.len());
                }
            }
        }
        self.recipient_groups.contact_sizes = Some((at, out.clone()));
        out
    }

    /// `text` (a box's) with each contact group in it replaced by its people, those already in
    /// it left out: as it's sent (`strict`: a group no longer in the address book, with no one
    /// with an address in it, or with too many, is refused, saying which), or as a draft is
    /// kept (those are left out; one with too many keeps those found), its boxes kept as written
    /// beside it, so that opened again it has its groups and Send says that again
    /// ([`Session::keep_draft_groups`]).
    pub(crate) fn with_groups_expanded(&self, text: &str, strict: bool) -> Result<String, CmdError> {
        if !may_hold_group(text) {
            return Ok(text.to_string());
        }
        let entries = all_entries(text);
        let mut present: Vec<String> =
            entries.iter().filter_map(|e| addr::parse_list(e).ok()?.into_iter().next()).map(|a| a.email.to_ascii_lowercase()).collect();
        let mut out: Vec<String> = Vec::new();
        for e in entries {
            let Some(g) = addr::parse_group(&e) else {
                out.push(e);
                continue;
            };
            let name = g.display().to_string();
            let found = addr::group_uid(&g.email).and_then(|uid| self.contact_group_people(&uid, true));
            let people = match found {
                None if strict => return Err(CmdError::Params(format!("{name} isn't a contact group in the address book any more: take it out"))),
                Some(Everyone { cut: Some(cut), .. }) if strict => return Err(CmdError::Params(cut_text(&name, cut))),
                Some(Everyone { people, .. }) if people.is_empty() && strict => {
                    return Err(CmdError::Params(format!("no one in the contact group {name} has an email address")));
                }
                None => Vec::new(),
                Some(e) => e.people,
            };
            for p in people {
                let email = p.email.to_ascii_lowercase();
                if !present.contains(&email) {
                    present.push(email);
                    out.push(p.to_string());
                }
            }
        }
        Ok(out.join("; "))
    }

    /// Expand the contact group whose stand-in is `address` in the message's box `field`: its
    /// people in its place (the groups inside it too), those already in the box left out.
    pub(super) fn expand_contact_group(&mut self, field: &str, address: &str) -> CmdResult {
        let (text, n, without_address) = self.contact_group_expanded(field, address)?;
        *self.compose_field(field)? = text;
        Ok(serde_json::json!({"expanded": address.trim(), "people": n, "withoutAddress": without_address}))
    }

    /// The box `field` with the contact group whose stand-in is `address` expanded in it, how
    /// many people that puts in, and how many of the group's have no address.
    pub(super) fn contact_group_expanded(&self, field: &str, address: &str) -> Result<(String, usize, usize), CmdError> {
        let uid = addr::group_uid(address).ok_or_else(|| CmdError::Params(format!("{address} isn't a contact group's")))?;
        let e =
            self.contact_group_people(&uid, true).ok_or_else(|| CmdError::Params("that contact group isn't in the address book any more".into()))?;
        let is_it = |entry: &str| addr::parse_group(entry).is_some_and(|g| g.email.eq_ignore_ascii_case(address.trim()));
        let name = self.compose_entry(field, &is_it).and_then(|e| addr::parse_group(&e)).map(|g| g.display().to_string()).unwrap_or_default();
        if let Some(cut) = e.cut {
            return Err(CmdError::Failed(cut_text(&name, cut)));
        }
        if e.people.is_empty() {
            return Err(CmdError::Failed(format!("no one in the contact group {name} has an email address")));
        }
        let (text, n) = self.placed_in(field, address.trim(), &is_it, &e.people)?;
        Ok((text, n, e.without_address))
    }
}
