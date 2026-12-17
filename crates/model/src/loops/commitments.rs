//! Commitments: who promised what to whom, and by when, as the model for quick decisions finds
//! them in mail (the ledger the open loops view shows beside the loops). Each is the person's to
//! confirm, mark done or dismiss; the model may mark one done when later mail in its
//! conversation fulfils it, which the person can undo.
//!
//! The model fills [`Found`] through the JSON Schema [`found_schema`] gives (structured output,
//! never prose JSON), and its answer is read straight into that struct ([`found_from`]), as
//! hostile as anything from the network: at most [`FOUND_A_MESSAGE`] kept, each text cut to its
//! cap, a due day only when it's a real one. A commitment read back from its file is made sound
//! the same way ([`Commitment::sound`]).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ID_MOST, address, addresses, cut, cut_bytes, message_id};
use crate::dates;

/// The document the ledger is kept in, sealed as the chats are.
pub const COMMITMENTS_DOC: &str = "ai-commitments.json";
/// Commitments kept at most: the newest found.
pub const COMMITMENTS_KEPT: usize = 2_000;
/// Commitments taken from one message at most.
pub const FOUND_A_MESSAGE: usize = 5;
/// What one is, at most, in characters.
pub const WHAT_MOST: usize = 200;
/// Days one done or dismissed is kept after it was.
pub const COMMITMENT_CLOSED_DAYS: i64 = 30;
/// The longest answer read, in bytes: five short items are far less.
pub const ANSWER_BYTES_MOST: usize = 32 << 10;
/// The other side's addresses kept of one, at most.
const COMMITMENT_PEOPLE_MOST: usize = 10;
/// A person as the model names them, and a subject, at most, in characters.
const PERSON_MOST: usize = 200;
const SUBJECT_MOST: usize = 200;
/// A message's key as kept, at most, in bytes.
const KEY_MOST: usize = 1_000;
/// The digits after the `k` of a commitment's id.
const ID_DIGITS: usize = 10;

/// Who owes it: the person whose mail it is, or the other side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Owes {
    #[default]
    Me,
    Them,
}

/// Whether it was promised, or asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommitmentKind {
    #[default]
    Promise,
    Request,
}

/// Where it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CommitmentState {
    #[default]
    Open,
    /// Done: by the person, or, as the model read it, by message `by_mail` (a Message-ID).
    #[serde(rename_all = "camelCase")]
    Done { at: i64, by_mail: Option<String> },
    /// The person said it isn't one, or isn't theirs to keep.
    Dismissed { at: i64 },
}

impl CommitmentState {
    /// Done or dismissed.
    pub fn closed(&self) -> bool {
        !matches!(self, CommitmentState::Open)
    }

    /// Its name, as lists give it: `open`, `done` or `dismissed`.
    pub fn name(&self) -> &'static str {
        match self {
            CommitmentState::Open => "open",
            CommitmentState::Done { .. } => "done",
            CommitmentState::Dismissed { .. } => "dismissed",
        }
    }
}

/// A commitment in the ledger, linked to the message it was found in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Commitment {
    /// `k` and ten hex digits.
    pub id: String,
    /// The account whose mail it was found in: its mail's privacy is its own.
    pub account: String,
    pub who: Owes,
    pub kind: CommitmentKind,
    /// What's owed, in the model's words.
    pub what: String,
    /// The day it's due, `YYYY-MM-DD`.
    pub due: Option<String>,
    /// Who the other side is, as the model named them.
    pub person: Option<String>,
    /// The other side's addresses, in lower case: the sender of mail received, the recipients of
    /// mail sent.
    pub people: Vec<String>,
    /// The Message-ID of the message it was found in, and of the conversation's first.
    pub message_id: String,
    pub root_id: String,
    /// That message's key when it was found (`MessageKey::to_id`).
    pub key: String,
    pub subject: String,
    /// When it was found, and last changed (Unix seconds).
    pub found: i64,
    pub changed: i64,
    /// The person said it's right.
    pub confirmed: bool,
    pub state: CommitmentState,
    /// The open loop made to chase it.
    pub loop_id: Option<String>,
}

impl Commitment {
    /// Made sound, as read back from its file: each text within its cap, its addresses and
    /// Message-IDs as loops keep them; none when it can't be one (no id, account, what or
    /// message).
    pub fn sound(self) -> Option<Commitment> {
        if !id_ok(&self.id) || self.account.trim().is_empty() || self.account.len() > ID_MOST {
            return None;
        }
        let what = clean(&self.what, WHAT_MOST)?;
        let message = message_id(&self.message_id)?;
        let state = match self.state {
            CommitmentState::Done { at, by_mail } => CommitmentState::Done { at, by_mail: by_mail.and_then(|m| message_id(&m)) },
            other => other,
        };
        Some(Commitment {
            what,
            due: self.due.as_deref().and_then(due_day),
            person: self.person.as_deref().and_then(|p| clean(p, PERSON_MOST)),
            people: addresses(self.people.iter().map(String::as_str), COMMITMENT_PEOPLE_MOST),
            root_id: message_id(&self.root_id).unwrap_or_else(|| message.clone()),
            message_id: message,
            key: cut_bytes(&self.key, KEY_MOST),
            subject: cut(&self.subject, SUBJECT_MOST),
            state,
            loop_id: self.loop_id.filter(|l| super::id_ok(l)),
            ..self
        })
    }

    /// Whether a message answering `in_reply_to` with `references` is in its conversation.
    pub fn in_thread(&self, in_reply_to: &str, references: &[String]) -> bool {
        let ours = |id: &str| {
            let id = id.trim();
            !id.is_empty() && (id == self.message_id || id == self.root_id)
        };
        ours(in_reply_to) || references.iter().any(|r| ours(r))
    }
}

/// Whether `id` is a commitment's: `k` and ten lower-case hex digits.
pub fn commitment_id_ok(id: &str) -> bool {
    id_ok(id)
}

fn id_ok(id: &str) -> bool {
    id.len() == 1 + ID_DIGITS && id.starts_with('k') && id.bytes().skip(1).all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A commitment's id from random bits.
pub fn commitment_id_from(bits: u64) -> String {
    format!("k{:010x}", bits & 0xff_ffff_ffff)
}

/// The other side's addresses as a commitment keeps them.
pub fn commitment_people<'a>(list: impl Iterator<Item = &'a str>) -> Vec<String> {
    addresses(list, COMMITMENT_PEOPLE_MOST)
}

/// Whether `a` is one of `people` (as kept, in lower case).
pub fn among(people: &[String], a: &str) -> bool {
    address(a).is_some_and(|a| people.contains(&a))
}

/// One commitment as the model gives it: what [`found_schema`] describes, read straight into
/// it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub who: Owes,
    pub kind: CommitmentKind,
    pub what: String,
    pub due: Option<String>,
    pub person: Option<String>,
}

/// The model's answer as the schema has it.
#[derive(Deserialize)]
struct FoundAnswer {
    items: Vec<Value>,
}

/// The JSON Schema of the model's answer: at most [`FOUND_A_MESSAGE`] [`Found`], every object
/// closed and each of its properties required (`null` where there's none), as every server's
/// structured output takes one.
pub fn found_schema() -> Value {
    let maybe = |what: &str| json!({"anyOf": [{"type": "string"}, {"type": "null"}], "description": what});
    json!({
        "type": "object",
        "description": "The commitments and requests in the message; an empty list when there are none.",
        "properties": {
            "items": {
                "type": "array",
                "maxItems": FOUND_A_MESSAGE,
                "items": {
                    "type": "object",
                    "properties": {
                        "who": {"type": "string", "enum": ["me", "them"], "description": "me: the person whose mail it is owes it; them: the other side does."},
                        "kind": {"type": "string", "enum": ["promise", "request"], "description": "promise: someone said they would do it; request: someone was asked to."},
                        "what": {"type": "string", "maxLength": WHAT_MOST, "description": "What is owed, in a short phrase."},
                        "due": maybe("The day it is due, as YYYY-MM-DD, when the message gives one; else null."),
                        "person": maybe("Who the other side is, by name, when the message says; else null."),
                    },
                    "required": ["who", "kind", "what", "due", "person"],
                    "additionalProperties": false,
                },
            },
        },
        "required": ["items"],
        "additionalProperties": false,
    })
}

/// What the model found, from its answer: the JSON alone from a server that kept to the schema,
/// else what's between its braces (one that wrapped it in a Markdown fence). Each item read on
/// its own, so one that isn't one leaves the rest; at most [`FOUND_A_MESSAGE`] looked at, their
/// texts cleaned and cut, a due day kept only when it's a real one, a second of the same left
/// out. Nothing from an answer longer than [`ANSWER_BYTES_MOST`].
pub fn found_from(answer: &str) -> Vec<Found> {
    let Some(read) = json_of::<FoundAnswer>(answer) else { return Vec::new() };
    let mut out: Vec<Found> = Vec::new();
    for item in read.items.into_iter().take(FOUND_A_MESSAGE) {
        let Ok(f) = serde_json::from_value::<Found>(item) else { continue };
        let Some(what) = clean(&f.what, WHAT_MOST) else { continue };
        if out.iter().any(|o| o.who == f.who && o.what.to_lowercase() == what.to_lowercase()) {
            continue;
        }
        out.push(Found { what, due: f.due.as_deref().and_then(due_day), person: f.person.as_deref().and_then(|p| clean(p, PERSON_MOST)), ..f });
    }
    out
}

/// Whether later mail fulfils a commitment, as the model answers it.
#[derive(Deserialize)]
struct FulfilledAnswer {
    fulfilled: bool,
}

/// The JSON Schema of the model's answer to whether a message fulfils a commitment.
pub fn fulfilled_schema() -> Value {
    json!({
        "type": "object",
        "description": "Whether the message does what was owed.",
        "properties": {"fulfilled": {"type": "boolean", "description": "true: the message does or delivers what was owed; false: it doesn't, or only says it will."}},
        "required": ["fulfilled"],
        "additionalProperties": false,
    })
}

/// Yes or no, as the model's answer says it; none when it can't be read.
pub fn fulfilled_from(answer: &str) -> Option<bool> {
    json_of::<FulfilledAnswer>(answer).map(|a| a.fulfilled)
}

/// `answer` read as `T`: the whole of it, else what's between its first `{` and last `}`; none
/// when it's longer than [`ANSWER_BYTES_MOST`] or neither reads.
fn json_of<T: serde::de::DeserializeOwned>(answer: &str) -> Option<T> {
    if answer.len() > ANSWER_BYTES_MOST {
        return None;
    }
    let t = answer.trim();
    serde_json::from_str(t).ok().or_else(|| {
        let braces = t.find('{').zip(t.rfind('}')).and_then(|(a, b)| t.get(a..=b))?;
        serde_json::from_str(braces).ok()
    })
}

/// `text` on one line, trimmed and cut to `most` characters; none when nothing's left.
fn clean(text: &str, most: usize) -> Option<String> {
    let one: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let t = cut(one.trim(), most);
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// A due day as kept, `YYYY-MM-DD`, when `text` is a real one.
fn due_day(text: &str) -> Option<String> {
    due_days(text).map(dates::day_string)
}

/// A due day, `YYYY-MM-DD`, as days since the epoch, when it's a real one between 1900 and 9999.
pub fn due_days(text: &str) -> Option<i64> {
    let mut parts = text.trim().splitn(3, '-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    let real = (1900..=9999).contains(&y) && (1..=12).contains(&m) && d >= 1 && i64::from(d) <= dates::month_len(y, m);
    real.then(|| dates::days_from_civil(y, m, d))
}
