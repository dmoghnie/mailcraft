//! The memory book's shape: each fact, what it's about, what it links, who wrote it and whether
//! the person has kept it, and the book that holds the facts with a journal of their changes.
//! Pure values: the writes in `writing.rs` and `merging.rs` return new books, and `reading.rs`
//! reads one from a file as hostile input.

use std::collections::{BTreeMap, VecDeque};

use mailcraft_model::MessageKey;
use serde::{Deserialize, Serialize};

/// The version of the book's file this MailCraft writes; a newer one is read, never written.
pub const VERSION: u32 = 1;
/// The most facts kept.
pub const FACTS_MOST: usize = 2_000;
/// The longest fact, in characters.
pub const TEXT_MOST: usize = 500;
/// The most items a fact links, and the most accounts it comes from.
pub const LINKS_MOST: usize = 16;
pub const SOURCES_MOST: usize = 8;
/// The longest project label, in characters (folded).
pub const PROJECT_MOST: usize = 60;
/// The most changes the journal keeps, and for how many days.
pub const CHANGES_MOST: usize = 200;
pub const CHANGES_DAYS: i64 = 30;
/// How many days a deleted fact's id is kept, so another copy of the book doesn't bring it back.
pub const GONE_DAYS: i64 = 30;
/// How many days a count of decisions is kept after it was last added to.
pub const TALLY_DAYS: i64 = 90;
/// The most counts of decisions kept.
pub const TALLIES_MOST: usize = 2_000;
/// The longest account id, uid, chat id, call id or automation name, in bytes.
pub(super) const ID_MOST: usize = 256;
/// The longest message id (it holds its folder's name), and the longest address, in bytes.
pub(super) const MESSAGE_ID_MOST: usize = 1_000;
pub(super) const ADDRESS_MOST: usize = 320;
/// The furthest a due day may be from 1970, in days (past the year 9999).
pub(super) const DUE_MOST: i64 = 3_000_000;
/// The highest change number a book's file may give: far past any a book reaches, so a number a
/// file gives can't leave the next changes none of their own.
pub(super) const SEQ_MOST: u64 = 1 << 53;
/// A day in seconds.
pub(super) const DAY: i64 = 86_400;
/// The most accounts the writing style comes from: every account whose sent mail it was
/// learned from, never cut short (which would widen who may read it).
pub const STYLE_SOURCES_MOST: usize = 64;

/// What a fact is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// About the person's business: what it sells, its hours, its prices.
    #[default]
    Business,
    /// About someone the person deals with.
    Person,
    /// How the person likes things done.
    Preference,
    /// Something the person promised, or was promised, often by a day.
    Commitment,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Business, Kind::Person, Kind::Preference, Kind::Commitment];

    /// Its name, as tools and commands write it.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Business => "business",
            Kind::Person => "person",
            Kind::Preference => "preference",
            Kind::Commitment => "commitment",
        }
    }

    /// The kind named `name`.
    pub fn named(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// What a fact is about.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "camelCase")]
pub enum Scope {
    /// Everything.
    #[default]
    Global,
    /// One account's mail.
    Account { id: String },
    /// Someone, by their address (lower case).
    Contact { address: String },
    /// A deal, by its uid.
    Deal { uid: String },
    /// A project, by its label (folded).
    Project { label: String },
}

impl Scope {
    /// The scope as it's kept: an address in lower case, a label folded; none when it can't be
    /// one (empty, too long, an address without `@`, control characters).
    pub fn normalized(&self) -> Option<Scope> {
        Some(match self {
            Scope::Global => Scope::Global,
            Scope::Account { id } => Scope::Account { id: plain_id(id, ID_MOST)? },
            Scope::Contact { address } => {
                let address = plain_id(&address.trim().to_lowercase(), ADDRESS_MOST)?;
                if !address.contains('@') || address.contains(char::is_whitespace) {
                    return None;
                }
                Scope::Contact { address }
            }
            Scope::Deal { uid } => Scope::Deal { uid: plain_id(uid, ID_MOST)? },
            Scope::Project { label } => {
                let label = mailcraft_model::search::fold_all(label);
                if label.is_empty() || label.chars().count() > PROJECT_MOST {
                    return None;
                }
                Scope::Project { label }
            }
        })
    }

    /// The words it's found by besides the fact's text.
    pub fn label(&self) -> String {
        match self {
            Scope::Global => String::new(),
            Scope::Account { id } => id.clone(),
            Scope::Contact { address } => address.clone(),
            Scope::Deal { uid } => uid.clone(),
            Scope::Project { label } => label.clone(),
        }
    }
}

/// An item a fact links: a commitment links the task, message or deal there is, never a copy.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "camelCase")]
pub enum Link {
    /// A message, by its id (`account:validity:uid:folder`).
    Message {
        id: String,
    },
    Task {
        account: String,
        uid: String,
    },
    Event {
        account: String,
        uid: String,
    },
    Person {
        account: String,
        uid: String,
    },
    Deal {
        uid: String,
    },
}

impl Link {
    /// The account it's in, where the link says: a deal's are the hub's to say.
    pub fn account(&self) -> Option<String> {
        match self {
            Link::Message { id } => MessageKey::from_id(id).map(|k| k.account),
            Link::Task { account, .. } | Link::Event { account, .. } | Link::Person { account, .. } => Some(account.clone()),
            Link::Deal { .. } => None,
        }
    }

    /// Whether it reads as a link: ids that fit, a message id that is one.
    pub fn is_sound(&self) -> bool {
        match self {
            Link::Message { id } => plain_id(id, MESSAGE_ID_MOST).is_some() && MessageKey::from_id(id).is_some_and(|k| !k.account.is_empty()),
            Link::Task { account, uid } | Link::Event { account, uid } | Link::Person { account, uid } => {
                plain_id(account, ID_MOST).is_some() && plain_id(uid, ID_MOST).is_some()
            }
            Link::Deal { uid } => plain_id(uid, ID_MOST).is_some(),
        }
    }
}

/// Who wrote a fact, or last changed it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "who", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum By {
    /// The person, on the Memory page or with a command.
    #[default]
    Person,
    /// The assistant, in chat `chat`.
    Assistant { chat: String },
    /// Automation `name`; `by_mail`: started by a message arriving.
    Automation { name: String, by_mail: bool },
    /// Learned from the person's approvals and declines.
    Learned,
}

/// Whether the person has kept a fact.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Review {
    /// Kept: given to the model, in the summary when pinned.
    #[default]
    Kept,
    /// Written during a run an arriving message started: unconfirmed, never in the summary,
    /// till the person keeps it.
    ToReview,
    /// Learned from decisions: never given to the model till the person keeps it.
    Suggested,
}

/// A fact kept for the person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    /// `k` and ten digits.
    pub id: String,
    pub kind: Kind,
    pub scope: Scope,
    /// One paragraph, at most [`TEXT_MOST`] characters, no control characters.
    pub text: String,
    /// The accounts whose mail it may hold, sorted: a model is given it only where it may be
    /// given mail of each. None: the person's own words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// The local day it's due (days since 1970), for a commitment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<i64>,
    /// In the summary every chat is given.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    pub by: By,
    pub review: Review,
    /// When it was written and last changed (Unix seconds), and last recalled.
    pub created: i64,
    pub updated: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<i64>,
    /// How many times it was written: the higher wins when two copies of the book meet.
    pub rev: u32,
}

impl Fact {
    /// Whether it's in the summary every chat is given: pinned and kept.
    pub fn in_summary(&self) -> bool {
        self.pinned && self.review == Review::Kept
    }

    /// Whether a model may be given it at all: a suggestion isn't, till the person keeps it.
    pub fn for_model(&self) -> bool {
        self.review != Review::Suggested
    }

    /// The same fact, whatever its revision and when it was last changed or recalled: what it
    /// says, is about, links and comes from, who wrote it and whether it's kept, all the same.
    pub fn same_as(&self, other: &Fact) -> bool {
        let bare = |f: &Fact| Fact { used: None, updated: 0, rev: 0, ..f.clone() };
        bare(self) == bare(other)
    }
}

/// A deleted fact's id, kept for [`GONE_DAYS`] so a copy of the book written elsewhere doesn't
/// bring it back: the revision it had, and when it went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gone {
    pub rev: u32,
    pub at: i64,
}

/// A write, in the journal: what the fact was before and after, so it can be undone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub seq: u64,
    pub at: i64,
    pub by: By,
    /// The chat, and the tool call in it, that wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    pub fact: String,
    /// None before: it was added; none after: it was deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Fact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Fact>,
}

/// The person's approvals and declines of one shape of proposal: counts alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tally {
    pub approvals: u32,
    pub declines: u32,
    /// When one was last counted (Unix seconds).
    pub last: i64,
    /// The accounts the proposals' messages were in, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    /// The person dismissed what it suggested: it's never suggested again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dismissed: bool,
    /// The fact it suggested (`learning.rs`): it suggests no other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested: Option<String>,
}

/// The person's writing style (`style.rs`), kept with what's remembered: sealed as the facts
/// are, and given a model only where it may be given mail of each account it was learned from.
/// No text: there's none (deleted, and kept so, so another copy of the book doesn't bring it
/// back).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Style {
    /// At most [`STYLE_MOST`](super::style::STYLE_MOST) characters: lines, no other control
    /// characters.
    pub text: String,
    /// The accounts whose sent mail it was learned from, sorted; none: the person's own words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    /// When it was last changed (Unix seconds), and how many times: the higher wins when two
    /// copies of the book meet.
    pub updated: i64,
    pub rev: u32,
}

/// Everything remembered, and the journal of its changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    pub version: u32,
    pub facts: BTreeMap<String, Fact>,
    pub gone: BTreeMap<String, Gone>,
    /// The newest last.
    pub changes: VecDeque<Change>,
    pub tallies: BTreeMap<String, Tally>,
    /// Raised by what must change a chat's summary of memory: the person's edits and deletes, a
    /// change to what models may read, deleting all.
    pub epoch: u64,
    /// The last change's number.
    pub seq: u64,
    /// The person's writing style.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    /// Written by a newer MailCraft: read as far as this one understands, and never written.
    #[serde(skip)]
    pub newer: bool,
}

impl Default for Book {
    fn default() -> Self {
        Book {
            version: VERSION,
            facts: BTreeMap::new(),
            gone: BTreeMap::new(),
            changes: VecDeque::new(),
            tallies: BTreeMap::new(),
            epoch: 0,
            seq: 0,
            style: None,
            newer: false,
        }
    }
}

impl Book {
    /// The journal's change number `seq`.
    pub fn change(&self, seq: u64) -> Option<&Change> {
        self.changes.iter().find(|c| c.seq == seq)
    }

    /// The change tool call `call` of chat `chat` made: the one its card undoes.
    pub fn change_for(&self, chat: &str, call: &str) -> Option<&Change> {
        self.changes.iter().rev().find(|c| c.chat.as_deref() == Some(chat) && c.call.as_deref() == Some(call))
    }
}

/// Whether `id` is a fact's: `k` and ten digits.
pub fn is_fact_id(id: &str) -> bool {
    id.len() == 11 && id.starts_with('k') && id.bytes().skip(1).all(|b| b.is_ascii_digit())
}

/// `text` as an id is kept: trimmed, not empty, at most `most` bytes, no control characters.
pub(super) fn plain_id(text: &str, most: usize) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text.len() <= most && !text.chars().any(char::is_control)).then(|| text.to_string())
}

/// `accounts`, each an id that fits, sorted, once each; none when one doesn't fit.
pub(super) fn sorted_ids(accounts: &[String]) -> Option<Vec<String>> {
    let mut out = accounts.iter().map(|a| plain_id(a, ID_MOST)).collect::<Option<Vec<_>>>()?;
    out.sort();
    out.dedup();
    Some(out)
}
