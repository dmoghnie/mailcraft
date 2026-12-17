//! The book read from its file as hostile input: whatever it says, it's read without a crash,
//! nothing in it sizes an allocation, and an entry that doesn't read as one (an unknown kind or
//! scope, a field too long, a bad id) is dropped alone. A file that isn't a book at all is
//! damaged (the caller sets it aside); one a newer MailCraft wrote is read as far as this one
//! understands and marked so it's never written over.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::de::{Deserialize, Deserializer, Error as _};
use serde_json::{Map, Value};

use super::book::{
    Book, By, CHANGES_MOST, Change, FACTS_MOST, Fact, Gone, ID_MOST, LINKS_MOST, Link, SEQ_MOST, SOURCES_MOST, STYLE_SOURCES_MOST, Style,
    TALLIES_MOST, TEXT_MOST, Tally, VERSION, is_fact_id, plain_id, sorted_ids,
};
use super::style::style_text;
use super::writing::tidy;

/// The book in `bytes` (a file's, opened): none when they aren't one at all.
pub fn book_from_bytes(bytes: &[u8]) -> Option<Book> {
    serde_json::from_slice::<Value>(bytes).ok().as_ref().and_then(book_from_value)
}

/// The book `value` holds: none when it isn't an object.
pub fn book_from_value(value: &Value) -> Option<Book> {
    let v = value.as_object()?;
    let version = v.get("version").and_then(Value::as_u64).unwrap_or(u64::from(VERSION));
    let facts: BTreeMap<String, Fact> =
        object(v, "facts").filter_map(|(id, f)| fact_of(f).filter(|f| f.id == *id)).take(FACTS_MOST).map(|f| (f.id.clone(), f)).collect();
    let gone = object(v, "gone")
        .filter(|(id, _)| is_fact_id(id) && !facts.contains_key(*id))
        .filter_map(|(id, g)| Some((id.clone(), serde_json::from_value::<Gone>(g.clone()).ok()?)))
        .take(FACTS_MOST)
        .collect();
    // Each change number once, as undo finds a change by it.
    let mut seqs = BTreeSet::new();
    let changes: VecDeque<Change> =
        array(v, "changes").filter_map(change_of).filter(|c| c.seq <= SEQ_MOST && seqs.insert(c.seq)).take(CHANGES_MOST).collect();
    let tallies = object(v, "tallies")
        .filter(|(shape, _)| plain_id(shape, ID_MOST).is_some_and(|s| s == **shape))
        .filter_map(|(shape, t)| Some((shape.clone(), tally_of(t)?)))
        .take(TALLIES_MOST)
        .collect();
    let number = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let last = changes.iter().map(|c| c.seq).max().unwrap_or(0);
    Some(Book {
        version: VERSION,
        facts,
        gone,
        changes,
        tallies,
        epoch: number("epoch"),
        seq: number("seq").min(SEQ_MOST).max(last),
        style: v.get("style").and_then(style_of),
        newer: version > u64::from(VERSION),
    })
}

impl<'de> Deserialize<'de> for Book {
    /// Read as [`book_from_value`] does: only a file that isn't a JSON object is an error.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        book_from_value(&value).ok_or_else(|| D::Error::custom("not a memory book"))
    }
}

fn object<'a>(v: &'a Map<String, Value>, key: &str) -> impl Iterator<Item = (&'a String, &'a Value)> {
    v.get(key).and_then(Value::as_object).into_iter().flatten()
}

fn array<'a>(v: &'a Map<String, Value>, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key).and_then(Value::as_array).into_iter().flatten()
}

/// The fact `value` holds, if it reads as one: an id, text a fact may hold as it is, what it's
/// about as it's kept, its links and sources within their limits.
pub(super) fn fact_of(value: &Value) -> Option<Fact> {
    let fact = serde_json::from_value::<Fact>(value.clone()).ok()?;
    let sound = is_fact_id(&fact.id)
        && !fact.text.is_empty()
        && fact.text.chars().count() <= TEXT_MOST
        && tidy(&fact.text) == fact.text
        && fact.scope.normalized().is_some_and(|s| s == fact.scope)
        && fact.links.len() <= LINKS_MOST
        && fact.links.iter().all(Link::is_sound)
        && fact.sources.len() <= SOURCES_MOST
        && sorted_ids(&fact.sources).is_some_and(|s| s == fact.sources)
        && by_sound(&fact.by)
        && fact.due.is_none_or(|d| d.unsigned_abs() <= super::book::DUE_MOST.unsigned_abs());
    sound.then_some(fact)
}

fn by_sound(by: &By) -> bool {
    match by {
        By::Person | By::Learned => true,
        By::Assistant { chat } => plain_id(chat, ID_MOST).is_some(),
        By::Automation { name, .. } => plain_id(name, ID_MOST).is_some(),
    }
}

fn change_of(value: &Value) -> Option<Change> {
    let v = value.as_object()?;
    // Read without the facts first, then each fact as any other.
    let mut bare = v.clone();
    let before = bare.remove("before");
    let after = bare.remove("after");
    let change = serde_json::from_value::<Change>(Value::Object(bare)).ok()?;
    let side = |f: Option<Value>| -> Option<Option<Fact>> {
        match f {
            None | Some(Value::Null) => Some(None),
            Some(f) => fact_of(&f).filter(|f| f.id == change.fact).map(Some),
        }
    };
    let (before, after) = (side(before)?, side(after)?);
    let sound = is_fact_id(&change.fact)
        && (before.is_some() || after.is_some())
        && by_sound(&change.by)
        && change.chat.as_ref().is_none_or(|c| plain_id(c, ID_MOST).is_some())
        && change.call.as_ref().is_none_or(|c| plain_id(c, ID_MOST).is_some());
    sound.then_some(Change { before, after, ..change })
}

fn tally_of(value: &Value) -> Option<Tally> {
    let tally = serde_json::from_value::<Tally>(value.clone()).ok()?;
    let sound = tally.sources.len() <= SOURCES_MOST
        && sorted_ids(&tally.sources).is_some_and(|s| s == tally.sources)
        && tally.suggested.as_deref().is_none_or(is_fact_id);
    sound.then_some(tally)
}

/// The writing style `value` holds, if it reads as one: text as it's kept, its accounts within
/// their limit.
fn style_of(value: &Value) -> Option<Style> {
    let style = serde_json::from_value::<Style>(value.clone()).ok()?;
    let sound = style_text(&style.text).is_some_and(|t| t == style.text)
        && style.sources.len() <= STYLE_SOURCES_MOST
        && sorted_ids(&style.sources).is_some_and(|s| s == style.sources)
        && (!style.text.is_empty() || style.sources.is_empty());
    sound.then_some(style)
}
