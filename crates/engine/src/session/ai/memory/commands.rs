//! The person's commands over what MailCraft's AI remembers (AI settings › Memory): list it all,
//! add, change, delete, keep what's to review, undo a change, delete everything, and the switch
//! that lets the AI remember. The person's own writes are undone with Undo too; deleting all
//! can't be (the window asks first). Every parameter is checked; none opens a dialog.

use serde_json::{Value, json};

use super::book::{Fact, Kind, Review, Scope, is_fact_id};
use super::writing::{Edit, NewFact, Writer};
use crate::session::Undo;
use crate::{CmdError, CmdResult, CommandSpec, Session, p};

const WHERE: &str = "AI settings";
/// The most facts or changes listed at once, and how many when not said.
const LIST_MOST: u64 = 200;
const LIST_FIRST: u64 = 50;

fn kind_of(v: &Value) -> Result<Option<Kind>, CmdError> {
    match v.get("kind") {
        None | Some(Value::Null) => Ok(None),
        Some(k) => {
            k.as_str().and_then(Kind::named).map(Some).ok_or_else(|| CmdError::Params("`kind`: business, person, preference or commitment".into()))
        }
    }
}

fn scope_of(v: &Value) -> Result<Option<Scope>, CmdError> {
    match v.get("scope") {
        None | Some(Value::Null) => Ok(None),
        Some(s) => serde_json::from_value::<Scope>(s.clone()).ok().and_then(|s| s.normalized()).map(Some).ok_or_else(|| {
            CmdError::Params("`scope`: {\"on\": \"global\" | \"account\" (id) | \"contact\" (address) | \"deal\" (uid) | \"project\" (label)}".into())
        }),
    }
}

fn review_of(v: &Value) -> Result<Option<Review>, CmdError> {
    match v.get("review") {
        None | Some(Value::Null) => Ok(None),
        Some(r) => {
            serde_json::from_value::<Review>(r.clone()).map(Some).map_err(|_| CmdError::Params("`review`: kept, toReview or suggested".into()))
        }
    }
}

/// `due`: absent, none (`null`: no longer due) or a local day.
fn due_of(v: &Value) -> Result<Option<Option<i64>>, CmdError> {
    match v.get("due") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(d) => d.as_i64().map(|d| Some(Some(d))).ok_or_else(|| CmdError::Params("`due`: a local day (days since 1970) or null".into())),
    }
}

fn id_of(v: &Value) -> Result<&str, CmdError> {
    let id = p::req_str(v, "id")?;
    if is_fact_id(id) { Ok(id) } else { Err(CmdError::Params(format!("no memory {id}"))) }
}

fn pinned_of(v: &Value) -> Result<Option<bool>, CmdError> {
    match v.get("pinned") {
        None | Some(Value::Null) => Ok(None),
        Some(b) => b.as_bool().map(Some).ok_or_else(|| CmdError::Params("`pinned`: true or false".into())),
    }
}

/// Whether `fact` is found by `query`: each of its words in the fact's text or what it's about.
fn found(fact: &Fact, words: &[String]) -> bool {
    let text = mailcraft_model::search::fold_all(&format!("{} {}", fact.text, fact.scope.label()));
    words.iter().all(|w| text.contains(w.as_str()))
}

impl Session {
    /// Facts found by `v`'s `query`, `kind`, `scope` and `review`, the latest changed first,
    /// from `cursor` on: all of them, whatever a model may read.
    fn memory_list(&mut self, v: &Value) -> CmdResult {
        let (kind, scope, review) = (kind_of(v)?, scope_of(v)?, review_of(v)?);
        let words: Vec<String> = mailcraft_model::search::fold_all(p::str(v, "query").unwrap_or_default())
            .split(' ')
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect();
        let from = usize::try_from(p::u64(v, "cursor").unwrap_or(0)).unwrap_or(usize::MAX);
        let limit = usize::try_from(p::u64(v, "limit").unwrap_or(LIST_FIRST).clamp(1, LIST_MOST)).unwrap_or(1);
        let locked = self.memory_locked();
        let Some(book) = self.memory_book() else { return Ok(json!({"facts": [], "total": 0, "locked": locked})) };
        let mut facts: Vec<&Fact> = book
            .facts
            .values()
            .filter(|f| kind.is_none_or(|k| f.kind == k) && scope.as_ref().is_none_or(|s| f.scope == *s) && review.is_none_or(|r| f.review == r))
            .filter(|f| found(f, &words))
            .collect();
        facts.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
        let total = facts.len();
        let shown: Vec<&Fact> = facts.into_iter().skip(from).take(limit).collect();
        let next = from.saturating_add(shown.len());
        Ok(json!({"facts": shown, "total": total, "next": (next < total).then_some(next), "locked": locked}))
    }

    /// What a write by the person did, remembered for Undo.
    fn memory_done(&mut self, change: super::book::Change) -> Value {
        self.remember(Undo::Memory { change: change.seq });
        json!({"change": change.seq, "fact": change.after, "id": change.fact})
    }

    /// Change `change` undone: the fact as it was before, if it's still as the change left it.
    /// One a chat's tool call made, undone from its card or from Recent changes alike: its card
    /// says so, and the model is told, so it doesn't go on as if it still remembered it.
    pub(crate) fn memory_undo(&mut self, change: u64) -> CmdResult {
        let call = self.memory_book().and_then(|b| b.change(change)).and_then(|c| c.chat.clone().zip(c.call.clone()));
        let undone = self.memory_write(|book, at| book.undo(change, at))?;
        if let Some((chat, call)) = call {
            self.assistant_memory_undone(&chat, &call);
        }
        Ok(json!({"undone": "memory", "id": undone.fact}))
    }

    /// The latest changes, the newest first, each with whether it can still be undone.
    fn memory_changes(&mut self, v: &Value) -> CmdResult {
        let limit = usize::try_from(p::u64(v, "limit").unwrap_or(LIST_FIRST).clamp(1, LIST_MOST)).unwrap_or(1);
        let Some(book) = self.memory_book() else { return Ok(json!({"changes": [], "locked": true})) };
        let changes: Vec<Value> = book.changes.iter().rev().take(limit).map(|c| json!({"change": c, "undoable": book.undoable(c)})).collect();
        Ok(json!({"changes": changes, "locked": false}))
    }

    /// Everything remembered deleted, its changes too.
    fn memory_clear(&mut self) -> Result<(), CmdError> {
        let now = self.clock.now;
        let cleared = self.memory_book().map(|b| b.clear(now)).unwrap_or_default();
        self.memory_keep_then(cleared, |merged| merged.clear(now))?;
        self.memory_vectors_forget();
        Ok(())
    }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("memory.list", "Show what MailCraft's AI remembers", WHERE, |s, v| s.memory_list(v)).params(
            r#"{"query"?: string, "kind"?: "business" | "person" | "preference" | "commitment", "scope"?: {"on": "global" | "account" | "contact" | "deal" | "project", …}, "review"?: "kept" | "toReview" | "suggested", "cursor"?: number, "limit"?: number (at most 200)} (all of it, the latest changed first)"#,
        ),
        CommandSpec::new("memory.add", "Add a memory", WHERE, |s, v| {
            let text = p::req_str(v, "text")?.to_string();
            let new = NewFact {
                text,
                kind: kind_of(v)?.unwrap_or_default(),
                scope: scope_of(v)?.unwrap_or_default(),
                links: Vec::new(),
                due: due_of(v)?.flatten(),
                pinned: pinned_of(v)?.unwrap_or(false),
            };
            let change = s.memory_write(|book, at| book.add(new, &Writer::person(), at))?;
            Ok(s.memory_done(change))
        })
        .params(r#"{"text": string (at most 500 characters), "kind"?: "business" | "person" | "preference" | "commitment", "scope"?: {"on": …}, "due"?: number (a local day), "pinned"?: bool (in every chat's summary)}"#),
        CommandSpec::new("memory.update", "Change a memory", WHERE, |s, v| {
            let id = id_of(v)?.to_string();
            let edit = Edit { text: p::str(v, "text").map(str::to_string), kind: kind_of(v)?, scope: scope_of(v)?, pinned: pinned_of(v)?, due: due_of(v)? };
            let change = s.memory_write(|book, at| book.update(&id, edit, &Writer::person(), at))?;
            Ok(s.memory_done(change))
        })
        .params(r#"{"id": string, "text"?: string, "kind"?: string, "scope"?: {"on": …}, "due"?: number or null, "pinned"?: bool} (what it comes from stays)"#),
        CommandSpec::new("memory.delete", "Delete a memory", WHERE, |s, v| {
            let id = id_of(v)?.to_string();
            let change = s.memory_write(|book, at| book.forget(&id, &Writer::person(), at))?;
            Ok(s.memory_done(change))
        })
        .params(r#"{"id": string} (Undo puts it back)"#),
        CommandSpec::new("memory.review", "Keep or delete a memory to review", WHERE, |s, v| {
            let id = id_of(v)?.to_string();
            let keep = p::bool(v, "keep").ok_or_else(|| CmdError::Params("`keep` (bool) is required".into()))?;
            let change = s.memory_write(|book, at| book.review(&id, keep, at))?;
            Ok(s.memory_done(change))
        })
        .params(r#"{"id": string, "keep": bool} (one written during a run an arriving message started, or a suggestion: kept, or deleted)"#),
        CommandSpec::new("memory.undo", "Undo a change to memory", WHERE, |s, v| {
            let change = p::u64(v, "change").ok_or_else(|| CmdError::Params("`change` (number) is required".into()))?;
            s.memory_undo(change)
        })
        .params(r#"{"change": number} (while the memory is still as that change left it)"#),
        CommandSpec::new("memory.undoCall", "Undo what MailCraft's AI wrote to memory", WHERE, |s, v| {
            let chat = p::req_str(v, "chat")?.to_string();
            let call = p::req_str(v, "call")?.to_string();
            let change = s.memory_change_for(&chat, &call).ok_or_else(|| CmdError::Disabled("that call left nothing in memory to undo".into()))?;
            s.memory_undo(change.seq)
        })
        .params(r#"{"chat": string, "call": string} (what that tool call of the chat remembered, changed or forgot, put back while the memory is still as it left it; the model is told)"#),
        CommandSpec::new("memory.changes", "Show the latest changes to memory", WHERE, |s, v| s.memory_changes(v))
            .params(r#"{"limit"?: number (at most 200)} (the newest first)"#),
        CommandSpec::new("memory.clear", "Delete all memory", WHERE, |s, _| {
            s.memory_clear()?;
            Ok(json!({"cleared": true}))
        })
        .params(r#"{} (everything remembered, and its changes: it can't be undone)"#),
        CommandSpec::new("ai.memory", "Let MailCraft's AI remember", WHERE, |s, v| {
            let on = match v.get("on") {
                None | Some(Value::Null) => s.prefs.ai.memory_off,
                Some(b) => b.as_bool().ok_or_else(|| CmdError::Params("`on`: true or false".into()))?,
            };
            s.prefs.ai.memory_off = !on;
            Ok(json!({"on": on}))
        })
        .params(r#"{"on"?: bool (none: switch)} (what it remembers is kept either way)"#),
    ]
}
