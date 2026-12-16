//! Contact groups made and changed in the address book (gap 25): a group is made with a name,
//! renamed, given members (contacts of its address book, or addresses typed) and has them taken
//! out, and deleted, each with Undo. A group goes where the account's new contacts go when its
//! address book is a CardDAV server's (a vCard of its own there, in the form the book's cards
//! have: vCard 4's `KIND:group`, or Apple's in a book of vCard 3.0 cards), and stays on this
//! computer for an Exchange account, whose contact groups MailCraft doesn't sync.

use mailcraft_model::pim::{BookInfo, LOCAL, StoredCard};
use mailcraft_model::vcard::{Card, MEMBERS_MAX, Member};

use super::contacts::all_entries;
use super::*;
use crate::session::Undo;

/// A group's name is cut to this many characters.
const NAME_MAX: usize = 1000;

/// One of a contact group's members, as the address book shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContactGroupMember {
    /// The contact's UID, as the group names it (a member that's a contact or a group); empty for
    /// an address.
    pub contact: String,
    /// Its name: the contact's, or the one the group, the address book or the mail seen has for
    /// an address (empty when none has one).
    pub name: String,
    /// Its address: the one typed, or the contact's first; empty for a contact with none.
    pub email: String,
    /// A contact group, inside this one.
    pub group: bool,
    /// A contact no longer in the address book.
    pub missing: bool,
}

/// What's to go into a group: its members, and the names typed with the addresses.
struct Adding {
    members: Vec<Member>,
    names: Vec<(String, String)>,
}

/// A group's name as given: trimmed, on one line, and cut to [`NAME_MAX`].
fn group_name(name: &str) -> Result<String, CmdError> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect();
    if name.is_empty() {
        return Err(CmdError::Params("give the contact group a name".into()));
    }
    Ok(name)
}

impl Session {
    /// The contact group `uid` (its card's UID as written), to change: its account and card.
    /// Refused for one in a shared address book.
    fn editable_group(&self, uid: &str) -> Result<(String, StoredCard), CmdError> {
        let p = self.find_person(uid).filter(|p| p.card.is_group()).ok_or_else(|| CmdError::Params(format!("no contact group `{uid}`")))?;
        let account = p.account.to_string();
        if self.person_read_only_in(Some(&account), uid) {
            return Err(CmdError::Disabled("this contact group is in a shared address book that can't be changed here".into()));
        }
        let card =
            self.pim.get(&account).and_then(|x| x.cards.get(p.at)).cloned().ok_or_else(|| CmdError::Params(format!("no contact group `{uid}`")))?;
        Ok((account, card))
    }

    /// The address book a new group in `account` goes to, and whether it's written in Apple's
    /// form: the one its new contacts go to, unless that's an Exchange account's (its groups
    /// aren't synced) or there's none to write to, when it's the one on this computer.
    fn group_book(&self, account: &str) -> (String, bool) {
        let exchange = self.account(account).is_some_and(|a| a.config.ews.is_some() || a.config.graph.is_some());
        let Some(p) = self.pim.get(account) else { return (LOCAL.into(), false) };
        let book = match p.default_book() {
            Some(b) if !exchange && p.carddav_home.as_deref() != Some("graph") => b.id.clone(),
            _ => LOCAL.into(),
        };
        let apple = book != LOCAL && p.cards.iter().any(|c| c.book == book && c.card.version == "3.0");
        (book, apple)
    }

    /// What `contacts` (UIDs) and `addresses` (as typed in a recipient box; a contact group's
    /// entry among them names that group) add to the group `own` in `book` of `account`. It
    /// names cards of its own address book (any of its account's, for a group on this
    /// computer): a server and its other apps follow no other. A contact of another goes in by
    /// its address; a group of another isn't put in it.
    fn adding(&self, account: &str, book: &str, own: &str, contacts: &[String], addresses: &str) -> Result<Adding, CmdError> {
        let named = |b: &str| book == LOCAL || b == book;
        let elsewhere = |name: &str| CmdError::Params(format!("{name} isn't a contact group of this address book"));
        let mut out = Adding { members: Vec::new(), names: Vec::new() };
        for uid in contacts.iter().map(|u| u.trim()).filter(|u| !u.is_empty()) {
            if out.members.len() >= MEMBERS_MAX {
                break;
            }
            if mailcraft_model::vcard::same_uid(uid, own) {
                return Err(CmdError::Params("a contact group can't be in itself".into()));
            }
            let mine = self.find_person_in(Some(account), uid);
            if let Some(p) = mine.as_ref().filter(|p| named(p.book)) {
                out.members.push(Member::Card(p.card.uid.clone()));
                continue;
            }
            let p = mine.or_else(|| self.find_person(uid)).ok_or_else(|| CmdError::Params(format!("no contact `{uid}`")))?;
            if p.card.is_group() {
                return Err(elsewhere(&p.card.display()));
            }
            let email = p.card.emails.iter().map(|e| e.value.trim()).find(|e| addr::is_valid_email(e));
            let email = email.ok_or_else(|| CmdError::Params(format!("{} is in another address book and has no email address", p.card.display())))?;
            out.names.push((email.to_string(), p.card.display()));
            out.members.push(Member::Address(email.to_string()));
        }
        for entry in all_entries(addresses).iter().take(MEMBERS_MAX) {
            if let Some(g) = addr::parse_group(entry) {
                let uid = addr::group_uid(&g.email).unwrap_or_default();
                let found = self.contact_group(&uid).filter(|(a, c)| *a == account && named(&c.book)).map(|(_, c)| c.card.uid.clone());
                let uid = found.ok_or_else(|| elsewhere(g.display()))?;
                if mailcraft_model::vcard::same_uid(&uid, own) {
                    return Err(CmdError::Params("a contact group can't be in itself".into()));
                }
                out.members.push(Member::Card(uid));
                continue;
            }
            let list = addr::parse_list(entry).map_err(|bad| CmdError::Params(format!("not an email address: {bad}")))?;
            for a in list {
                let email = a.email.trim().to_string();
                if !addr::is_valid_email(&email) {
                    return Err(CmdError::Params(format!("not an email address: {email}")));
                }
                out.names.push((email.clone(), a.name.chars().take(NAME_MAX).collect()));
                out.members.push(Member::Address(email));
            }
        }
        Ok(out)
    }

    /// The group `uid`'s card changed by `change`, with Undo: refused (and nothing changed) when
    /// `change` refuses; a change that changes nothing isn't one. `members`: whether it changes
    /// the group's members. A group of more than it holds ([`Card::members_over`]) isn't cut to
    /// that by a change: its members aren't changed, and one cut as it was read (in an address
    /// book of a server) isn't changed at all.
    fn change_group(&mut self, uid: &str, members: bool, change: impl FnOnce(&Session, &str, &str, &mut Card) -> Result<(), CmdError>) -> CmdResult {
        let (account, was) = self.editable_group(uid)?;
        // Said, not a command turned off (the window says nothing of those): its People pane
        // offers the change as for any group.
        if was.card.members_over() && (members || was.book != LOCAL) {
            return Err(CmdError::Params(format!(
                "this contact group has more than {MEMBERS_MAX} members, more than MailCraft changes: change it where it was made"
            )));
        }
        let mut card = was.card.clone();
        change(self, &account, &was.book, &mut card)?;
        if card == was.card {
            return Ok(serde_json::json!({"uid": uid, "changed": false}));
        }
        self.update_card(Some(&account), uid, |c| *c = card)?;
        self.remember(Undo::ContactGroup { account, uid: uid.to_string(), was: Some(Box::new(was)) });
        Ok(serde_json::json!({"uid": uid}))
    }

    /// Make a contact group named `name` in `account`'s address book (the account shown when
    /// none is named), with `contacts` and `addresses` in it ([`Session::add_to_contact_group`]):
    /// its UID and account.
    pub fn create_contact_group(&mut self, account: Option<&str>, name: &str, contacts: &[String], addresses: &str) -> CmdResult {
        let name = group_name(name)?;
        let account = self.account_or_shown(account)?;
        let (book, apple) = self.group_book(&account);
        let uid = self.new_uid();
        let adding = self.adding(&account, &book, &uid, contacts, addresses)?;
        let mut card = Card::new_group(&uid, &name, apple);
        card.set_members(&adding.members, &adding.names);
        let remote = book != LOCAL;
        let p = self.pim_mut(&account);
        if !remote && !p.books.iter().any(|b| b.id == LOCAL) {
            p.books.push(BookInfo::local());
        }
        p.cards.push(StoredCard { book, href: String::new(), etag: String::new(), card, dirty: remote });
        self.after_pim_change(&account, remote);
        self.remember(Undo::ContactGroup { account: account.clone(), uid: uid.clone(), was: None });
        Ok(serde_json::json!({"uid": uid, "account": account}))
    }

    /// Rename the contact group `uid`.
    pub fn rename_contact_group(&mut self, uid: &str, name: &str) -> CmdResult {
        let name = group_name(name)?;
        self.change_group(uid, false, |_, _, _, c| {
            c.name = name;
            Ok(())
        })
    }

    /// Put `contacts` (their UIDs: people or groups of the group's address book; one of another
    /// account's goes in by its address) and `addresses` (as typed in a recipient box) in the
    /// contact group `uid`, after those in it, each once.
    pub fn add_to_contact_group(&mut self, uid: &str, contacts: &[String], addresses: &str) -> CmdResult {
        if contacts.iter().all(|c| c.trim().is_empty()) && addresses.trim().is_empty() {
            return Err(CmdError::Params("name the contacts or type the addresses to add".into()));
        }
        self.change_group(uid, true, |s, account, book, c| {
            let adding = s.adding(account, book, uid, contacts, addresses)?;
            let mut members = c.members();
            if members.len().saturating_add(adding.members.len()) > MEMBERS_MAX {
                return Err(CmdError::Params(format!("a contact group holds at most {MEMBERS_MAX} members")));
            }
            members.extend(adding.members);
            c.set_members(&members, &adding.names);
            Ok(())
        })
    }

    /// Take `contacts` (by UID) and `addresses` out of the contact group `uid`.
    pub fn remove_from_contact_group(&mut self, uid: &str, contacts: &[String], addresses: &[String]) -> CmdResult {
        self.change_group(uid, true, |_, _, _, c| {
            let before = c.members();
            let gone = |m: &Member| match m {
                Member::Card(u) => contacts.iter().any(|x| mailcraft_model::vcard::same_uid(x, u)),
                Member::Address(a) => addresses.iter().any(|x| x.trim().eq_ignore_ascii_case(a.trim())),
            };
            let kept: Vec<Member> = before.iter().filter(|m| !gone(m)).cloned().collect();
            if kept.len() == before.len() {
                return Err(CmdError::Params("none of those is in the contact group".into()));
            }
            c.set_members(&kept, &[]);
            Ok(())
        })
    }

    /// Delete the contact group `uid` (its people stay), with Undo: its UID and name, to say so.
    pub fn delete_contact_group(&mut self, uid: &str) -> CmdResult {
        let (account, was) = self.editable_group(uid)?;
        self.delete_card(Some(&account), uid)?;
        let name = was.card.display();
        self.remember(Undo::ContactGroup { account, uid: uid.to_string(), was: Some(Box::new(was)) });
        Ok(serde_json::json!({"deleted": uid, "name": name}))
    }

    /// Undo of a contact group's change: `was`, its card as it was, put back (made again when it
    /// was deleted: as it was, while its deletion hasn't reached the server); none, it was made,
    /// and goes again.
    pub(crate) fn contact_group_back(&mut self, account: &str, uid: &str, was: Option<Box<StoredCard>>) -> CmdResult {
        let here = self.find_person_in(Some(account), uid).is_some();
        match was {
            None if here => {
                self.delete_card(Some(account), uid)?;
            }
            None => {}
            Some(was) if here => {
                self.update_card(Some(account), uid, |c| *c = was.card)?;
            }
            Some(was) => {
                let p = self.pim_mut(account);
                let pending = p.deleted.iter().position(|t| !was.href.is_empty() && t.href == was.href);
                let mut card = *was;
                match pending {
                    Some(i) => {
                        p.deleted.remove(i);
                    }
                    None => {
                        card.href.clear();
                        card.etag.clear();
                    }
                }
                if card.book != LOCAL && !p.books.iter().any(|b| b.id == card.book) {
                    // Its address book is gone from the account: back on this computer.
                    card.book = LOCAL.into();
                    card.href.clear();
                    card.etag.clear();
                }
                if card.book == LOCAL && !p.books.iter().any(|b| b.id == LOCAL) {
                    p.books.push(BookInfo::local());
                }
                card.dirty = card.book != LOCAL;
                let remote = card.dirty;
                p.cards.push(card);
                self.after_pim_change(account, remote);
            }
        }
        Ok(serde_json::json!({"undone": "contactGroup", "uid": uid}))
    }

    /// The members of the contact group `uid`, in its order: `None` when there's no such group.
    pub fn contact_group_members(&self, uid: &str) -> Option<Vec<ContactGroupMember>> {
        let p = self.find_person(uid).filter(|p| p.card.is_group())?;
        let own = self.pim.get(p.account);
        let find = |member: &str| -> Option<&Card> {
            let alike = |c: &&Card| mailcraft_model::vcard::same_uid(&c.uid, member);
            own.and_then(|x| x.cards.iter().map(|c| &c.card).find(alike))
                .or_else(|| self.pim.values().flat_map(|x| x.cards.iter().map(|c| &c.card)).find(alike))
        };
        let members = p.card.members();
        let addresses: Vec<String> = members
            .iter()
            .filter_map(|m| match m {
                Member::Address(a) => Some(a.clone()),
                Member::Card(_) => None,
            })
            .collect();
        let listed = mailcraft_model::vcard::listed_names(&p.card.note, &addresses).map(|(n, _)| n).unwrap_or_default();
        let named = |email: &str| -> String {
            let given = addresses.iter().zip(&listed).find(|(a, _)| a.eq_ignore_ascii_case(email)).map(|(_, n)| n.clone()).filter(|n| !n.is_empty());
            given
                .or_else(|| self.contact_by_address(email).map(Card::display))
                .or_else(|| self.contacts.as_ref().and_then(|b| b.get(email)).map(|c| c.address.name.clone()))
                .unwrap_or_default()
        };
        Some(
            members
                .iter()
                .map(|m| match m {
                    Member::Address(a) => ContactGroupMember { name: named(a), email: a.clone(), ..Default::default() },
                    Member::Card(u) => match find(u) {
                        Some(c) => ContactGroupMember {
                            contact: c.uid.clone(),
                            name: c.display(),
                            email: c.emails.iter().map(|e| e.value.trim()).find(|e| addr::is_valid_email(e)).unwrap_or_default().to_string(),
                            group: c.is_group(),
                            missing: false,
                        },
                        None => ContactGroupMember { contact: u.clone(), missing: true, ..Default::default() },
                    },
                })
                .collect(),
        )
    }
}
