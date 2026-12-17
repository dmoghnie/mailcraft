//! Recall by meaning: each remembered fact embedded by the model the person chose for search by
//! meaning, a few at a time as the book changes, and kept in `memory-vectors.json` (sealed as
//! memory is), as one model made them: another chosen, they're made again. A fact goes to that
//! model only where mail of every account it came from may ([`AiPrefs::allows_all`]): a
//! local-only account's facts are embedded by a model on this computer or its network alone, and
//! those the model may not have get no vector and are recalled by their words alone. Each batch
//! has a line in the record of what went where (purpose "memory", its size, never its text).
//! Recall asks the same model for its question's vector (kept a while, as a search's is) and
//! ranks the facts by how alike they are, beside what their words find (`recall.rs`).
//!
//! [`AiPrefs::allows_all`]: crate::session::AiPrefs::allows_all

use std::collections::{BTreeMap, BTreeSet, HashMap};

use mailcraft_model::hash::fnv1a;
use mailcraft_model::search::meaning::{MEANING_DIMS_MOST, could_be_quantized, likeness, prefixes};
use mailcraft_model::{AiAnswer, AiWork, Job};
use serde::de::{Deserialize, Deserializer, Error as _};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value, json};

use super::super::meaning::{LEAST, QueryVector, model_name};
use super::super::{AiLogEntry, AiProfile, AiTask, ai_server};
use super::book::{Book, FACTS_MOST, Fact, is_fact_id};
use crate::Session;
pub(in crate::session::ai) use crate::session::ai::assistant::MEMORY_VECTORS_DOC;

/// The version of the vectors' file this MailCraft writes.
pub const VECTORS_VERSION: u32 = 1;
/// The most facts embedded in one batch.
pub const EMBED_BATCH_MOST: usize = 16;
/// How long after a batch failed the next is asked.
const RETRY_AFTER: i64 = 30 * 60;
/// What the record of what went where says a batch, or a recall's question, was for.
pub(super) const PURPOSE: &str = "memory";
/// The longest model name read from the file.
const MODEL_MOST: usize = 1_000;
/// A text's mark: 16 hex digits.
const MARK_LEN: usize = 16;

/// A fact's vector: the mark of the text it was made of ([`mark_of`]), and its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactVector {
    pub mark: String,
    pub parts: Vec<i8>,
}

/// The facts' vectors, by fact id, as model `model` ([`model_name`]) made them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vectors {
    pub model: String,
    pub by_id: BTreeMap<String, FactVector>,
}

/// What of a fact is embedded: what it says.
fn embedded_text(fact: &Fact) -> &str {
    &fact.text
}

/// The mark of `text`, which tells whether a vector was made of the text a fact says now.
pub fn mark_of(text: &str) -> String {
    format!("{:016x}", fnv1a(text.as_bytes()))
}

/// Whether `fact`'s vector `v` was made of what it says now.
fn current(fact: &Fact, v: &FactVector) -> bool {
    v.mark == mark_of(embedded_text(fact))
}

fn hex(parts: &[i8]) -> String {
    parts.iter().map(|p| format!("{:02x}", p.to_ne_bytes()[0])).collect()
}

/// The parts written in hex, two digits each: none when they aren't, or are too many.
fn unhex(text: &str) -> Option<Vec<i8>> {
    if text.is_empty() || !text.len().is_multiple_of(2) || text.len() > MEANING_DIMS_MOST.saturating_mul(2) {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            let digit = |b: u8| char::from(b).to_digit(16).and_then(|d| u8::try_from(d).ok());
            match pair {
                [hi, lo] => Some(i8::from_ne_bytes([digit(*hi)?.saturating_mul(16).saturating_add(digit(*lo)?)])),
                _ => None,
            }
        })
        .collect()
}

impl Serialize for Vectors {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let by_id: Map<String, Value> = self.by_id.iter().map(|(id, v)| (id.clone(), json!({"mark": v.mark, "parts": hex(&v.parts)}))).collect();
        json!({"version": VECTORS_VERSION, "model": self.model, "byId": by_id}).serialize(s)
    }
}

impl<'de> Deserialize<'de> for Vectors {
    /// Read as [`vectors_from_value`] does: only a file that isn't a JSON object is an error.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        vectors_from_value(&Value::deserialize(d)?).ok_or_else(|| D::Error::custom("not a memory's vectors"))
    }
}

/// The vectors in `bytes` (the file's, opened): none when they aren't a JSON object.
pub fn vectors_from_bytes(bytes: &[u8]) -> Option<Vectors> {
    serde_json::from_slice::<Value>(bytes).ok().as_ref().and_then(vectors_from_value)
}

/// The vectors `value` holds, read as hostile input: an entry that isn't a fact's id with its
/// mark and a vector a model could have made, all of one length, is dropped alone; at most
/// [`FACTS_MOST`]. A model name that can't be one reads as none, which no model has: the vectors
/// are made again. None when it isn't an object.
pub fn vectors_from_value(value: &Value) -> Option<Vectors> {
    let v = value.as_object()?;
    let model = v.get("model").and_then(Value::as_str).filter(|m| m.len() <= MODEL_MOST && !m.contains(char::is_control)).unwrap_or_default();
    let mut dims = None;
    let by_id = v
        .get("byId")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(id, _)| is_fact_id(id))
        .filter_map(|(id, e)| {
            let mark = e.get("mark").and_then(Value::as_str).filter(|m| m.len() == MARK_LEN && m.bytes().all(|b| b.is_ascii_hexdigit()))?;
            let parts = e.get("parts").and_then(Value::as_str).and_then(unhex).filter(|p| could_be_quantized(p))?;
            (*dims.get_or_insert(parts.len()) == parts.len()).then(|| (id.clone(), FactVector { mark: mark.to_ascii_lowercase(), parts }))
        })
        .take(FACTS_MOST)
        .collect();
    Some(Vectors { model: model.to_string(), by_id })
}

impl Vectors {
    /// How alike to `query` each fact of `book` with a vector of what it says now is, by id:
    /// those at least as alike as [`LEAST`].
    pub fn likest(&self, book: &Book, query: &[i8]) -> HashMap<String, i32> {
        self.by_id
            .iter()
            .filter(|(id, v)| book.facts.get(*id).is_some_and(|f| current(f, v)))
            .filter_map(|(id, v)| likeness(query, &v.parts).filter(|l| *l >= LEAST).map(|l| (id.clone(), l)))
            .collect()
    }

    /// These vectors as model `model` keeps them for `book`: only the facts `may` lets go to it,
    /// of what they say now; none at all where another model made them. None when nothing
    /// changes.
    pub fn tidied(&self, book: &Book, model: &str, may: impl Fn(&Fact) -> bool) -> Option<Vectors> {
        if self.model != model {
            return Some(Vectors { model: model.to_string(), by_id: BTreeMap::new() });
        }
        let keeps = |id: &String, v: &FactVector| book.facts.get(id).is_some_and(|f| may(f) && current(f, v));
        if self.by_id.iter().all(|(id, v)| keeps(id, v)) {
            return None;
        }
        let by_id = self.by_id.iter().filter(|(id, v)| keeps(id, v)).map(|(id, v)| (id.clone(), v.clone())).collect();
        Some(Vectors { model: self.model.clone(), by_id })
    }

    /// The facts of `book` `may` lets go to the model that have no vector of what they say
    /// now, at most `most`, by id.
    pub fn wanting<'a>(&self, book: &'a Book, may: impl Fn(&Fact) -> bool, most: usize) -> Vec<&'a Fact> {
        book.facts.values().filter(|f| may(f) && self.by_id.get(&f.id).is_none_or(|v| !current(f, v))).take(most).collect()
    }
}

/// How alike to a recall's question the facts are, as far as it's known.
pub(super) enum ByMeaning {
    /// Not recalled by meaning: no model is chosen for it, none of the facts has a vector, or
    /// the chat's mail may not go to it.
    Off,
    /// Its question's vector is asked for: search by meaning's question `id` brings it.
    Asked(u64),
    /// How alike each fact alike enough is, by id.
    Likeness(HashMap<String, i32>),
    /// The model couldn't make its vector: why.
    Failed(String),
}

/// A batch of facts asked to be embedded.
#[derive(Debug)]
struct Embedding {
    id: u64,
    model: String,
    profile: String,
    line: u64,
    sent: usize,
    /// Each fact's id and the mark of the text sent.
    facts: Vec<(String, String)>,
}

/// The vectors as this run has them, and the batch on its way.
#[derive(Debug, Default)]
pub(crate) struct VectorState {
    /// As read from their file: none before it's read.
    kept: Option<Vectors>,
    /// Sealed with a key this keychain hasn't: neither used nor written over.
    locked: bool,
    asking: Option<Embedding>,
    /// When the facts were last looked at (once a second at most).
    checked: i64,
    /// When the last batch, or reading the file, failed.
    failed: Option<i64>,
}

impl Session {
    /// The profile whose model embeds memory: search by meaning's, where it may be asked
    /// without any account's mail (not past the local-only switch, nor a plugin's, nor once its
    /// budget is used).
    fn memory_embedder(&self) -> Option<AiProfile> {
        self.ai_route(AiTask::Meaning, None).ok().filter(|p| !p.agent).cloned()
    }

    /// The vectors, read from their file the first time: none while it's locked, or couldn't
    /// be read (tried again a while after).
    fn memory_vectors(&mut self) -> Option<&Vectors> {
        let state = &self.ai.memory.vectors;
        if state.locked || (state.kept.is_none() && state.failed.is_some_and(|f| self.clock.now < f.saturating_add(RETRY_AFTER))) {
            return None;
        }
        if self.ai.memory.vectors.kept.is_none() {
            match self.sealed_doc::<Vectors>(MEMORY_VECTORS_DOC) {
                Ok(Some(read)) => self.ai.memory.vectors.kept = Some(read),
                Ok(None) => {
                    self.ai.memory.vectors.locked = true;
                    return None;
                }
                Err(e) => {
                    log::warn!("the vectors memory is recalled by couldn't be read: {e}");
                    self.ai.memory.vectors.failed = Some(self.clock.now);
                    return None;
                }
            }
        }
        self.ai.memory.vectors.kept.as_ref()
    }

    /// `vectors` kept, in this run and in their file.
    fn memory_vectors_keep(&mut self, vectors: Vectors) {
        if let Err(e) = self.keep_sealed_doc(MEMORY_VECTORS_DOC, &vectors) {
            log::warn!("the vectors memory is recalled by couldn't be kept: {e}");
        }
        self.ai.memory.vectors.kept = Some(vectors);
    }

    /// Embed the facts that have no vector, a batch at a time, and let go of the vectors of
    /// facts deleted, changed or no longer allowed to the model, or another model's; with
    /// nothing to embed with, still those of facts deleted. Each frame: cheap when nothing's to
    /// do.
    pub(crate) fn memory_vectors_due(&mut self) {
        let now = self.clock.now;
        let state = &self.ai.memory.vectors;
        if now == state.checked || state.asking.is_some() || !self.ai.memory.readable() {
            return;
        }
        let failed = state.failed.is_some_and(|f| now < f.saturating_add(RETRY_AFTER));
        self.ai.memory.vectors.checked = now;
        let embeds = !failed && !self.prefs.ai.memory_off && self.prefs.ai.uses.contains_key(&AiTask::Meaning);
        let Some(p) = embeds.then(|| self.memory_embedder()).flatten() else {
            // Nothing is embedded now (memory off, no model chosen, its budget used, a batch
            // that just failed), but a deleted fact's vector still goes: none outlives its fact.
            self.memory_vectors_forget();
            return;
        };
        let model = model_name(&p);
        if self.memory_vectors().is_none() {
            return;
        }
        let (book, prefs) = (self.ai.memory.book(), &self.prefs.ai);
        let may = |f: &Fact| f.for_model() && prefs.allows_all(&p, &f.sources);
        let Some(kept) = self.ai.memory.vectors.kept.as_ref() else { return };
        let tidied = kept.tidied(book, &model, may);
        let now_kept = tidied.as_ref().unwrap_or(kept);
        let before = prefixes(&p.endpoint.model).1;
        let wanting: Vec<(String, String, String, Vec<String>)> = now_kept
            .wanting(book, may, EMBED_BATCH_MOST)
            .into_iter()
            .map(|f| (f.id.clone(), mark_of(embedded_text(f)), format!("{before}{}", embedded_text(f)), f.sources.clone()))
            .collect();
        if let Some(t) = tidied {
            self.memory_vectors_keep(t);
        }
        if !wanting.is_empty() {
            self.memory_embed(&p, model, wanting);
        }
    }

    /// The facts `wanting` (each one's id, mark, text and accounts) asked to be embedded by
    /// `p`'s model, recorded as sent.
    fn memory_embed(&mut self, p: &AiProfile, model: String, wanting: Vec<(String, String, String, Vec<String>)>) {
        let accounts: BTreeSet<&String> = wanting.iter().flat_map(|(_, _, _, s)| s).collect();
        let account = (!accounts.is_empty()).then(|| accounts.iter().map(|a| a.as_str()).collect::<Vec<_>>().join(", "));
        let sent: usize = wanting.iter().map(|(_, _, t, _)| t.len()).sum();
        let line = self.ai_record(AiLogEntry {
            at: self.clock.now,
            purpose: PURPOSE.into(),
            profile: p.name.clone(),
            server: ai_server(&p.endpoint.url),
            model: p.endpoint.model.clone(),
            account,
            sent: u64::try_from(sent).unwrap_or(u64::MAX),
            received: 0,
            outcome: "waiting".into(),
        });
        let id = self.ai.next_id();
        let (facts, texts): (Vec<(String, String)>, Vec<String>) = wanting.into_iter().map(|(id, mark, text, _)| ((id, mark), text)).unzip();
        self.ai.memory.vectors.asking = Some(Embedding { id, model, profile: p.id.clone(), line, sent, facts });
        self.jobs.push(Job::Ai { work: AiWork::Embed { id, endpoint: p.endpoint.clone(), key: p.has_key.then(|| p.id.clone()), texts } });
    }

    /// Question `id`'s vectors came, or why they didn't, if it was a batch of facts: kept for
    /// those still saying what was sent. Whether it was.
    pub(in crate::session::ai) fn memory_embedded(&mut self, id: u64, vectors: &[Vec<i8>], error: Option<&str>) -> bool {
        let Some(a) = self.ai.memory.vectors.asking.take_if(|a| a.id == id) else { return false };
        let dims = vectors.first().map(Vec::len);
        let good = error.is_none() && vectors.len() == a.facts.len() && vectors.iter().all(|v| Some(v.len()) == dims && could_be_quantized(v));
        self.ai_settle(a.line, if good { "answered" } else { "failed" }, 0);
        if !good {
            log::info!("memory's facts couldn't be embedded: {}", error.unwrap_or("the model's vectors weren't one for each"));
            self.ai.memory.vectors.failed = Some(self.clock.now);
            return true;
        }
        self.ai_count(&a.profile, PURPOSE, a.sent, &AiAnswer::default());
        if self.memory_vectors().is_none() {
            return true;
        }
        let (book, Some(kept)) = (self.ai.memory.book(), self.ai.memory.vectors.kept.as_ref()) else { return true };
        // Another model's now: these are let go (the next look makes them again).
        if kept.model != a.model {
            return true;
        }
        // Vectors of another length than those kept: the model behind the name changed (a server
        // that answers with whatever model it has loaded). Those kept are no use with its
        // questions, so they go and these are kept: were these let go instead, the same facts
        // would be asked for again each second, for ever.
        let other_length = kept.by_id.values().next().is_some_and(|v| Some(v.parts.len()) != dims);
        let mut next = if other_length { Vectors { model: kept.model.clone(), by_id: BTreeMap::new() } } else { kept.clone() };
        for ((id, mark), parts) in a.facts.into_iter().zip(vectors) {
            // Deleted or changed meanwhile: the vector is of what it no longer says.
            if book.facts.get(&id).is_some_and(|f| mark_of(embedded_text(f)) == mark) {
                next.by_id.insert(id, FactVector { mark, parts: parts.clone() });
            }
        }
        if next != *kept {
            self.memory_vectors_keep(next);
        }
        true
    }

    /// The vectors of facts no longer in the book let go of at once (everything deleted, a
    /// removed account's facts): no vector outlives its fact.
    pub(in crate::session::ai) fn memory_vectors_forget(&mut self) {
        if self.memory_vectors().is_none() {
            return;
        }
        let (book, Some(kept)) = (self.ai.memory.book(), self.ai.memory.vectors.kept.as_ref()) else { return };
        if kept.by_id.keys().all(|id| book.facts.contains_key(id)) {
            return;
        }
        let by_id = kept.by_id.iter().filter(|(id, _)| book.facts.contains_key(*id)).map(|(id, v)| (id.clone(), v.clone())).collect();
        let next = Vectors { model: kept.model.clone(), by_id };
        self.memory_vectors_keep(next);
    }

    /// How alike to `query` the facts with vectors are, for a chat holding mail of `holds`:
    /// asked of search by meaning's model where the vectors are its, and the question may go to
    /// it. Off where nothing has a vector: the question isn't sent for nothing.
    pub(super) fn memory_by_meaning(&mut self, query: &str, holds: &[String]) -> ByMeaning {
        if query.trim().is_empty() || self.prefs.ai.memory_off {
            return ByMeaning::Off;
        }
        let Some(p) = self.memory_embedder() else { return ByMeaning::Off };
        let model = model_name(&p);
        if self.memory_vectors().is_none_or(|v| v.model != model || v.by_id.is_empty()) {
            return ByMeaning::Off;
        }
        match self.meaning_query_of(&p, query, holds, PURPOSE) {
            QueryVector::Off => ByMeaning::Off,
            QueryVector::Asked(id) => ByMeaning::Asked(id),
            QueryVector::Failed(why) => ByMeaning::Failed(why),
            QueryVector::Ready(v) => {
                let book = self.ai.memory.book();
                ByMeaning::Likeness(self.ai.memory.vectors.kept.as_ref().map(|k| k.likest(book, &v)).unwrap_or_default())
            }
        }
    }
}
