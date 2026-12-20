//! Everything exchanged with one person (issue #178): the mail between the user and them in
//! every account (by conversation), the files of it, the links in it, the meetings with them,
//! the people on that mail with them, and the details their signature gives. Gathered from what
//! is on this computer (the folders' lists, the bodies downloaded, the calendars), nothing asked
//! of a server; narrowed by a search in each part.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use mailcraft_model::FolderRole;
use mailcraft_model::pim::signature::{FoundDetails, signature_details};
use mailcraft_model::search::{Doc, IndexDoc, Query, SummaryText, Tri};
use mailcraft_model::summary::{MessageKey, SharedSummary};

use super::*;

mod text;

pub use text::PersonSearch;

/// The most messages gathered (the newest).
const MESSAGES_MAX: usize = 5_000;
/// The newest messages whose bodies are read for files, links and the signature. More would cost
/// the window when it opens: each is read and parsed then (the search through the rest of their
/// text is [`PersonSearch`]'s, stepped between frames).
const BODIES_MAX: usize = 300;
/// The most files, links, meetings and people kept.
const FILES_MAX: usize = 1_000;
const LINKS_MAX: usize = 1_000;
const MEETINGS_MAX: usize = 500;
const PEOPLE_MAX: usize = 200;
/// The newest messages of theirs looked at for a signature, and the most of those with one read
/// for its details.
const SIGNATURES_LOOKED: usize = 20;
const SIGNATURES_READ: usize = 5;
/// The most characters of each message's text kept for the search within it.
const TEXT_KEPT: usize = 32_000;

/// A conversation with them: its messages, the newest first.
#[derive(Clone, Debug)]
pub struct PersonThread {
    pub subject: String,
    pub latest: i64,
    pub messages: Vec<SharedSummary>,
}

/// A file of a message between the user and them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonFile {
    pub name: String,
    pub size: usize,
    pub key: MessageKey,
    /// Its place among the message's attachments.
    pub index: usize,
    pub date: i64,
    /// They sent it (else the user, or someone else on the mail).
    pub from_them: bool,
}

/// A web address in a message between the user and them (the newest it's in).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonLink {
    pub url: String,
    pub key: MessageKey,
    pub date: i64,
}

/// A meeting they organise or are a guest of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonMeeting {
    pub account: String,
    pub uid: String,
    pub summary: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// They organise it.
    pub theirs: bool,
}

/// Someone else on the mail between the user and them: how often.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonPeer {
    pub name: String,
    pub email: String,
    pub count: usize,
}

/// Everything exchanged with one person ([`Session::person_activity`]).
#[derive(Clone, Debug, Default)]
pub struct PersonActivity {
    /// The address asked about, lower-case.
    pub email: String,
    /// Their name: their contact's, else the newest one their mail gives.
    pub name: String,
    /// Their addresses: their contact's, else the one asked about.
    pub addresses: Vec<String>,
    /// Their contact (account, uid), when they have one.
    pub contact: Option<(String, String)>,
    /// With no contact of their own, the one contact (account, uid) named as their mail names
    /// them: maybe them, writing from an address it doesn't have. Offered to add the address to,
    /// never joined by itself (anyone can write under a name). Never for a sender the reading
    /// pane warns of ([`Session::sender_warning`]): their name on a mail service's address, or
    /// another organisation's, is how a contact is impersonated.
    pub same_name: Option<(String, String)>,
    pub threads: Vec<PersonThread>,
    pub files: Vec<PersonFile>,
    pub links: Vec<PersonLink>,
    pub meetings: Vec<PersonMeeting>,
    pub people: Vec<PersonPeer>,
    /// What their signatures give that their contact doesn't have: those of the newest few of
    /// their messages with one, each kind from the newest that has it.
    pub found: FoundDetails,
    /// Messages whose bodies aren't on this computer, among those read for files and links.
    pub not_downloaded: usize,
    /// More messages than are gathered: the oldest left out.
    pub cut_short: bool,
    /// The text of the messages read and their files' names, for the search within them.
    pub texts: Arc<HashMap<MessageKey, IndexDoc>>,
    /// Those of [`PersonActivity::texts`] cut short (at [`TEXT_KEPT`] characters): the rest of
    /// their text is searched by [`PersonSearch`], as the older messages' is.
    pub cut: Arc<HashSet<MessageKey>>,
}

impl PersonActivity {
    /// How many messages it holds.
    pub fn message_count(&self) -> usize {
        self.threads.iter().map(|t| t.messages.len()).sum()
    }

    /// What a search narrows it to (issue #178: refined within the results): the mail by the
    /// search's own terms (`subject:`, `from:`, `received:`, words), a word its summary doesn't
    /// settle looked for in its text where that was read; the files by `attachment:` when it's
    /// asked; the rest by words in their names, addresses or titles. The rest of their text is
    /// searched by [`PersonSearch`] ([`PersonActivity::refined_with`]).
    pub fn refined(&self, query: &str) -> PersonActivity {
        self.refined_with(query, None)
    }

    /// [`PersonActivity::refined`], a message whose text wasn't read found where `search` (of the
    /// same query, done) found it.
    pub fn refined_with(&self, query: &str, search: Option<&PersonSearch>) -> PersonActivity {
        let query = query.trim();
        let search = search.filter(|s| s.done() && s.query() == query);
        if query.is_empty() {
            return self.clone();
        }
        let q = Query::parse(query);
        let words: Vec<String> =
            mailcraft_model::search::fold_all(query).split(' ').filter(|w| !w.is_empty() && !w.contains(':')).map(str::to_string).collect();
        let has = |text: &str| {
            let t = mailcraft_model::search::fold_all(text);
            words.iter().all(|w| t.contains(w.as_str()))
        };
        let mail = |m: &SharedSummary| {
            let st = SummaryText::of(m);
            match q.eval(&Doc { summary: m, summary_text: &st, awaiting: false, files: None, text: &matching::Unindexed }) {
                Tri::Unknown => match self.texts.get(&m.key) {
                    // Cut short: the search through its whole text settles it, once done.
                    Some(text) => match search.filter(|_| self.cut.contains(&m.key)) {
                        Some(s) => s.found(&m.key),
                        None => q.matches(&Doc { summary: m, summary_text: &st, awaiting: false, files: None, text: &text.read() }),
                    },
                    None => search.is_some_and(|s| s.found(&m.key)),
                },
                found => found == Tri::Yes,
            }
        };
        let mut out = PersonActivity { threads: Vec::new(), ..self.clone() };
        for t in &self.threads {
            let messages: Vec<SharedSummary> = t.messages.iter().filter(|m| mail(m)).cloned().collect();
            if !messages.is_empty() {
                out.threads.push(PersonThread { subject: t.subject.clone(), latest: t.latest, messages });
            }
        }
        let by_name = Query { clauses: q.clauses.iter().filter(|c| c.term.asks_names()).cloned().collect(), ..Default::default() };
        if by_name.is_empty() {
            out.files.retain(|f| has(&f.name));
        } else {
            let mail: HashMap<&MessageKey, &SharedSummary> = self.threads.iter().flat_map(|t| &t.messages).map(|m| (&m.key, m)).collect();
            out.files.retain(|f| mail.get(&f.key).is_some_and(|m| is_named(&by_name, &f.name, m)));
        }
        out.links.retain(|l| has(&l.url));
        out.meetings.retain(|m| has(&m.summary));
        out.people.retain(|p| has(&format!("{} {}", p.name, p.email)));
        out
    }
}

/// Whether a file of this name, in the message `m`, is one `q` (its `attachment:` terms) asks for.
fn is_named(q: &Query, name: &str, m: &SharedSummary) -> bool {
    let text = IndexDoc { names: vec![name.to_string()], ..Default::default() };
    q.matches(&Doc { summary: m, summary_text: &SummaryText::for_query(m, q), awaiting: false, files: None, text: &text })
}

impl Session {
    /// Everything exchanged with the person at `email` (issue #178): the mail between the user
    /// and them in every account (sent or received, in any folder but Junk and Deleted Items,
    /// once each), by conversation, the newest first; the files and links of the newest of it
    /// that are on this computer; the meetings they organise or are asked to; the others on
    /// that mail; and what their signature gives.
    pub fn person_activity(&mut self, email: &str) -> PersonActivity {
        self.person_activity_in(email, &|_| true)
    }

    /// [`Session::person_activity`] from the accounts `keep` says alone: their mail and meetings,
    /// the rest as if there were no others (AI agents', with accounts kept from them).
    pub(crate) fn person_activity_in(&mut self, email: &str, keep: &dyn Fn(&str) -> bool) -> PersonActivity {
        let email = email.trim().to_lowercase();
        let mut out = PersonActivity { email: email.clone(), ..Default::default() };
        if !email.contains('@') {
            return out;
        }
        // Their contact: their name and their other addresses, from the accounts kept alone (one
        // whose mail may not be read has its address book kept as close).
        let contact = self.contact_by_address_in(&email, keep).cloned();
        let mut theirs: Vec<String> =
            contact.iter().flat_map(|c| c.emails.iter().map(|e| e.value.trim().to_lowercase())).filter(|e| e.contains('@')).collect();
        if !theirs.contains(&email) {
            theirs.insert(0, email.clone());
        }
        out.contact = contact.as_ref().and_then(|c| {
            self.pim
                .iter()
                .filter(|(a, _)| keep(a))
                .find(|(_, p)| p.cards.iter().any(|x| x.card.uid == c.uid))
                .map(|(a, _)| (a.clone(), c.uid.clone()))
        });
        let theirs_set: HashSet<&str> = theirs.iter().map(String::as_str).collect();
        let mine: HashSet<String> = self
            .accounts
            .iter()
            .flat_map(|a| a.config.addresses().chain([a.config.username.as_str()]))
            .map(|e| e.trim().to_lowercase())
            .filter(|e| e.contains('@'))
            .collect();
        let is_them = |e: &str| theirs_set.contains(e.trim().to_lowercase().as_str());

        // Their mail: Inbox and Sent first, so a message in several folders (Gmail's labels) is
        // kept where it's met in them.
        let mut folders: Vec<(String, String, u8)> = self
            .accounts
            .iter()
            .filter(|a| keep(&a.config.id))
            .flat_map(|a| {
                a.folders.iter().filter(|f| f.selectable && !matches!(f.role, FolderRole::Junk | FolderRole::Trash)).map(|f| {
                    let rank = match f.role {
                        FolderRole::Inbox => 0,
                        FolderRole::Sent => 1,
                        _ => 2,
                    };
                    (a.config.id.clone(), f.path.clone(), rank)
                })
            })
            .collect();
        folders.sort_by_key(|f| f.2);
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut mail: Vec<SharedSummary> = Vec::new();
        for (account, folder, _) in folders {
            let list: Vec<SharedSummary> = self
                .folder_state(&account, &folder)
                .messages
                .iter()
                .filter(|m| is_them(&m.from.email) || m.to.iter().chain(&m.cc).any(|r| is_them(&r.email)))
                .cloned()
                .collect();
            for m in list {
                if m.message_id.is_empty() || seen_ids.insert(m.message_id.clone()) {
                    mail.push(m);
                }
            }
        }
        mail.sort_by_key(|m| std::cmp::Reverse(m.when()));
        if mail.len() > MESSAGES_MAX {
            mail.truncate(MESSAGES_MAX);
            out.cut_short = true;
        }

        // Their name: their contact's, else the newest their mail gives.
        out.name = contact.as_ref().map(|c| c.display()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
            mail.iter()
                .flat_map(|m| std::iter::once(&m.from).chain(&m.to).chain(&m.cc))
                .find(|a| is_them(&a.email) && !a.name.trim().is_empty())
                .map(|a| a.name.trim().to_string())
                .unwrap_or_else(|| email.clone())
        });
        out.addresses = theirs.clone();
        if contact.is_none() {
            // Not for a sender the reading pane warns of (issue #29): a contact's name on an
            // address at a mail service or another organisation is how they're impersonated,
            // and that address added to their contact would make the impersonator's mail trusted.
            let named = self.contact_named(&out.name, keep);
            out.same_name = named.filter(|_| self.sender_warning(&EmailAddress::new(out.name.clone(), email.clone())).is_none());
        }

        // By conversation, the newest first.
        for t in mailcraft_model::thread::threads(&mail) {
            let mut messages: Vec<SharedSummary> = t.messages.iter().filter_map(|i| mail.get(*i)).cloned().collect();
            messages.sort_by_key(|m| std::cmp::Reverse(m.when()));
            let subject = messages.first().map(|m| mailcraft_model::thread::base_subject(&m.subject).to_string()).unwrap_or_default();
            out.threads.push(PersonThread { subject, latest: messages.first().map_or(t.latest, |m| m.when()), messages });
        }
        out.threads.sort_by_key(|t| std::cmp::Reverse(t.latest));

        // The others on it.
        let mut peers: HashMap<String, PersonPeer> = HashMap::new();
        for m in &mail {
            for a in std::iter::once(&m.from).chain(&m.to).chain(&m.cc) {
                let e = a.email.trim().to_lowercase();
                if !e.contains('@') || is_them(&e) || mine.contains(&e) {
                    continue;
                }
                let p = peers.entry(e.clone()).or_insert_with(|| PersonPeer { name: String::new(), email: e, count: 0 });
                p.count += 1;
                if p.name.is_empty() && !a.name.trim().is_empty() {
                    p.name = a.name.trim().to_string();
                }
            }
        }
        out.people = peers.into_values().collect();
        out.people.sort_by(|a, b| {
            b.count.cmp(&a.count).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())).then_with(|| a.email.cmp(&b.email))
        });
        out.people.truncate(PEOPLE_MAX);

        // The files and links of the newest messages on this computer, their text, and their
        // signature.
        let mut texts: HashMap<MessageKey, IndexDoc> = HashMap::new();
        let mut cut: HashSet<MessageKey> = HashSet::new();
        let mut links: HashSet<String> = HashSet::new();
        let (mut looked, mut signatures) = (0, 0);
        for m in mail.iter().take(BODIES_MAX) {
            let Some(raw) = self.store.as_ref().and_then(|s| s.read_body(&m.key)) else {
                out.not_downloaded += 1;
                continue;
            };
            let Some(parsed) = mailcraft_mime::parse(&raw) else { continue };
            let from_them = is_them(&m.from.email);
            for a in parsed.attachments.iter().filter(|a| !a.inline) {
                if out.files.len() < FILES_MAX {
                    out.files.push(PersonFile { name: a.name.clone(), size: a.size, key: m.key.clone(), index: a.index, date: m.when(), from_them });
                }
            }
            for url in mailcraft_model::pim::ical::links_in(&parsed.text) {
                if out.links.len() < LINKS_MAX && links.insert(url.to_lowercase()) {
                    out.links.push(PersonLink { url, key: m.key.clone(), date: m.when() });
                }
            }
            let both = !out.found.phones.is_empty() && !out.found.websites.is_empty();
            if from_them && !both && looked < SIGNATURES_LOOKED && signatures < SIGNATURES_READ {
                looked += 1;
                let got = signature_details(&parsed.text, &out.name);
                if !got.is_empty() {
                    signatures += 1;
                    take_newest(&mut out.found, got);
                }
            }
            let text: String = match parsed.text.char_indices().nth(TEXT_KEPT) {
                Some((i, _)) => {
                    cut.insert(m.key.clone());
                    parsed.text.get(..i).unwrap_or_default().to_string()
                }
                None => parsed.text.clone(),
            };
            // Its files by the names they're listed by, and those the search box knows: a forwarded
            // message's files too. Not a picture the text shows.
            let mut names = mailcraft_mime::index_doc(&raw).names;
            names.extend(parsed.attachments.iter().filter(|a| !a.inline).map(|a| a.name.clone()));
            texts.insert(m.key.clone(), IndexDoc { text, names, ..Default::default() });
        }
        out.texts = Arc::new(texts);
        out.cut = Arc::new(cut);
        // What the contact has already isn't offered again.
        if let Some(c) = &contact {
            let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
            let known: HashSet<String> = c.phones.iter().map(|p| digits(&p.value)).collect();
            out.found.phones.retain(|p| !known.contains(&digits(p)));
            // Its web addresses are among the lines kept as written (`URL;TYPE=work:https://…`).
            let urls: Vec<String> = c
                .extra
                .iter()
                .filter(|l| l.get(..3).is_some_and(|n| n.eq_ignore_ascii_case("url")))
                .map(|l| l.split_once(':').map_or("", |(_, v)| v).trim().to_lowercase())
                .filter(|u| !u.is_empty())
                .collect();
            out.found.websites.retain(|w| !urls.iter().any(|u| u.contains(&w.to_lowercase()) || w.to_lowercase().contains(u.as_str())));
        }

        // Meetings they organise or are asked to, in every account, once each.
        let mut uids: HashSet<String> = HashSet::new();
        for (account, p) in self.pim.iter().filter(|(a, _)| keep(a)) {
            for e in &p.events {
                let ev = &e.event;
                let organises = ev.organizer.as_ref().is_some_and(|o| is_them(&o.email));
                if !organises && !ev.attendees.iter().any(|a| is_them(&a.email)) {
                    continue;
                }
                if ev.recurrence_id.is_none() && uids.insert(ev.uid.clone()) {
                    out.meetings.push(PersonMeeting {
                        account: account.clone(),
                        uid: ev.uid.clone(),
                        summary: ev.summary.clone(),
                        start: ev.start,
                        end: ev.end,
                        all_day: ev.all_day,
                        theirs: organises,
                    });
                }
            }
        }
        out.meetings.sort_by_key(|m| std::cmp::Reverse(m.start));
        out.meetings.truncate(MEETINGS_MAX);
        out
    }
}

impl Session {
    /// The contact at `email` in the accounts `keep` keeps, as [`Session::contact_by_address`]
    /// finds one in them all.
    fn contact_by_address_in(&self, email: &str, keep: &dyn Fn(&str) -> bool) -> Option<&mailcraft_model::vcard::Card> {
        let email = email.trim();
        if email.is_empty() {
            return None;
        }
        let has = |c: &&mailcraft_model::vcard::Card| c.emails.iter().any(|e| e.value.eq_ignore_ascii_case(email));
        let mut found = self.pim.iter().filter(|(a, _)| keep(a)).flat_map(|(_, p)| p.cards.iter().map(|c| &c.card)).filter(has);
        let first = found.next()?;
        Some(found.fold(first, |best, c| if c.display().to_lowercase() < best.display().to_lowercase() { c } else { best }))
    }

    /// The one contact named `name`, as people's names are compared (its words in any order, any
    /// case or accents), in an account `keep` keeps, when it's in an address book it can be
    /// changed in: (account, uid). None when no one is, or several are (in any book: one that
    /// can't be changed, an organisation's, still leaves it unknown which they are), or the name
    /// doesn't say who someone is (one word, an address).
    fn contact_named(&self, name: &str, keep: &dyn Fn(&str) -> bool) -> Option<(String, String)> {
        let key = same_name_key(name)?;
        // The contact's uid, and where it can be changed.
        let mut found: Option<(String, Option<String>)> = None;
        for (account, p) in self.pim.iter().filter(|(a, _)| keep(a)) {
            for c in &p.cards {
                if same_name_key(&c.card.display()).as_deref() != Some(key.as_str()) {
                    continue;
                }
                let read_only = p.books.iter().any(|b| b.id == c.book && b.read_only);
                let here = (!read_only).then(|| account.clone());
                match &mut found {
                    // The same contact in another account's list.
                    Some((uid, at)) if *uid == c.card.uid => {
                        if at.is_none() {
                            *at = here;
                        }
                    }
                    Some(_) => return None,
                    None => found = Some((c.card.uid.clone(), here)),
                }
            }
        }
        let (uid, account) = found?;
        Some((account?, uid))
    }
}

/// A name as [`Session::contact_named`] compares it: its words folded as search folds them (case
/// and accents don't count), initials left out, in alphabetical order. `None` for a name that
/// doesn't say who someone is ([`lookalike::name_key`]'s). Unlike that key, letters drawn like
/// others (a Cyrillic `о`, a `0`) aren't read as them: a name made to look like a contact's, which
/// the impersonation check warns of, is never taken for that contact's.
///
/// [`lookalike::name_key`]: mailcraft_model::lookalike::name_key
fn same_name_key(name: &str) -> Option<String> {
    mailcraft_model::lookalike::name_key(name)?;
    let folded = mailcraft_model::search::fold_all(name);
    let mut words: Vec<&str> = folded.split(' ').filter(|w| w.chars().count() > 1).collect();
    words.sort_unstable();
    Some(words.join(" "))
}

/// What an older signature (`got`) adds to what newer ones gave (`found`): each kind from the
/// newest signature that has any of it. Where they disagree the newest wins, so a number they've
/// since changed isn't offered beside the new one; an older one gives only a kind the newer ones
/// lack (a web address their phone's shorter signature leaves out).
fn take_newest(found: &mut FoundDetails, got: FoundDetails) {
    if found.phones.is_empty() {
        found.phones = got.phones;
    }
    if found.websites.is_empty() {
        found.websites = got.websites;
    }
}
