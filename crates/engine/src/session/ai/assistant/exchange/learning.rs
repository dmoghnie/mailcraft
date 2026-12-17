//! What the person's approvals and declines teach memory (`memory/learning.rs`): the shape of
//! each proposal they decide, taken from what it was proposed with and the sender of the mail it
//! names, before any is made (a move changes the messages' keys). Only moves, deletes, marks,
//! categories and rules have a shape. A proposal naming mail from more than one sender domain
//! has none: what the person decided can't be put down to one of them.

use mailcraft_model::FolderRole;
use mailcraft_model::organize::Condition;

use super::*;
use crate::session::ai::memory::{Decision, Shape};

/// A proposal's shapes, and the accounts whose mail it names, by its call's id.
pub(super) type Shaped = Vec<(String, Vec<Shape>, Vec<String>)>;

/// The most a rule's tests are looked through for their kinds.
const TESTS_MOST: usize = 50;

impl Session {
    /// The shapes of `open`, `chat`'s proposals about to be decided.
    pub(super) fn shapes_of(&mut self, chat: &Chat, open: &[AiToolCall]) -> Shaped {
        open.iter()
            .filter_map(|c| {
                let (shapes, sources) = self.shape_of_call(chat, c)?;
                (!shapes.is_empty()).then(|| (c.id.clone(), shapes, sources))
            })
            .collect()
    }

    /// What the person decided of `shaped` in `chat`, counted in memory: an approval where the
    /// change was made, a decline where it was declined (one that failed is neither).
    pub(super) fn decisions_learned(&mut self, chat: &Chat, shaped: Shaped) {
        let decisions: Vec<Decision> = shaped
            .into_iter()
            .filter_map(|(call, shapes, sources)| {
                let approved = match chat.run(&call)?.state {
                    RunState::Done => true,
                    RunState::Declined => false,
                    _ => return None,
                };
                Some(shapes.into_iter().map(move |shape| Decision { shape, approved, sources: sources.clone() }))
            })
            .flatten()
            .collect();
        self.memory_learn(&decisions);
    }

    /// Call `c`'s shapes and the accounts whose mail it names; none for a tool learning doesn't
    /// count, or mail from no one sender domain.
    fn shape_of_call(&mut self, chat: &Chat, c: &AiToolCall) -> Option<(Vec<Shape>, Vec<String>)> {
        let input = &c.input;
        let text = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        if c.name == changes::ADD_RULE {
            let tests = rule_tests(input.get("where")?)?;
            let sources = text("account").map(|a| vec![a.to_string()]).unwrap_or_default();
            return Some((vec![Shape::Rule { tests }], sources));
        }
        let (domain, sources) = self.sender_domain(chat, input)?;
        let shapes = match c.name.as_str() {
            "move_messages" => {
                let folder = text("folder")?;
                let folder = FolderRole::from_code(folder).and_then(FolderRole::label).map_or(folder, |l| l);
                vec![Shape::Move { domain, folder: folder.to_string() }]
            }
            "delete_messages" => vec![Shape::Delete { domain }],
            "mark_messages" => {
                let read = input.get("read").and_then(Value::as_bool).map(|on| Shape::Read { domain: domain.clone(), on });
                let flag = input.get("flagged").and_then(Value::as_bool).map(|on| Shape::Flag { domain: domain.clone(), on });
                read.into_iter().chain(flag).collect()
            }
            "categorize_messages" if input.get("on").and_then(Value::as_bool).unwrap_or(true) => {
                let category = text("category")?;
                let name = self.category(category).map_or_else(|| category.to_string(), |c| c.name.clone());
                vec![Shape::Category { domain, category: name }]
            }
            _ => return None,
        };
        Some((shapes, sources))
    }

    /// The one sender domain of the messages `input` names (`ids`), lower case, and the accounts
    /// they're in, sorted; none when they're from more than one, or none can be found.
    fn sender_domain(&mut self, chat: &Chat, input: &Value) -> Option<(String, Vec<String>)> {
        let ids = input.get("ids").and_then(Value::as_array)?;
        let mut domains: Vec<String> = Vec::new();
        let mut accounts: Vec<String> = Vec::new();
        for id in ids.iter().take(changes::IDS_MOST) {
            let Some(key) = id.as_str().and_then(|i| chat.message_named(i)) else { continue };
            let Some(m) = self.shared_of(&key) else { continue };
            let Some((_, domain)) = m.from.email.trim().rsplit_once('@') else { continue };
            let domain = domain.trim().to_ascii_lowercase();
            if domain.is_empty() {
                continue;
            }
            if !domains.contains(&domain) {
                domains.push(domain);
            }
            if !accounts.contains(&key.account) {
                accounts.push(key.account);
            }
        }
        accounts.sort();
        match domains.as_slice() {
            [one] => Some((one.clone(), accounts)),
            _ => None,
        }
    }
}

/// The kinds of test (`if`) a rule's `where` holds, sorted, once each; none when it can't be
/// read as a rule's, or tests nothing.
fn rule_tests(filter: &Value) -> Option<Vec<String>> {
    let condition: Condition = serde_json::from_value(filter.clone()).ok()?;
    let mut tests = Vec::new();
    let mut open = vec![&condition];
    let mut looked = 0usize;
    while let Some(c) = open.pop() {
        looked = looked.saturating_add(1);
        if looked > TESTS_MOST {
            return None;
        }
        match c {
            Condition::All { of } | Condition::Any { of } => open.extend(of.iter()),
            Condition::Not { of } => open.push(of),
            leaf => {
                let kind = serde_json::to_value(leaf).ok()?.get("if")?.as_str()?.to_string();
                if !tests.contains(&kind) {
                    tests.push(kind);
                }
            }
        }
    }
    tests.sort();
    (!tests.is_empty()).then_some(tests)
}
