//! What a helper proposes goes to the person through its parent: moved into the parent's chat
//! under the `delegate` call that started it, where it's approved, declined, always allowed and
//! undone as a script's proposals are, and listed with the parent's for review. The messages it
//! names are named by their full ids there, so approving one never depends on what the parent
//! has seen. The helper is told its proposal went on, and goes on with its task; its parent's
//! model hears what became of each once the helper has answered (`script::decided`).

use serde_json::Value;

use super::*;

/// What a helper's copy of a change it proposed says once it's gone to the person.
const LIFTED: &str = "Proposed to the person through the assistant: decided after you answer.";
/// What it says when the chat that started it stopped waiting for it.
const NOT_LIFTED: &str = "Not proposed: the assistant stopped waiting for this helper.";
/// The fields of a change's input that may name messages.
const NAMING: [&str; 3] = ["ids", "id", "reply_to"];

impl Session {
    /// The changes helper chat `chat` proposed from run `start` on, moved into its parent, where
    /// a rule of the person's may make them at once (`changes/allowing.rs`).
    pub(in crate::session::ai::assistant) fn helper_lift(&mut self, chat: &mut Chat, start: usize) {
        let Some(h) = chat.helper.clone() else { return };
        let open = chat.open_calls();
        let lifted: Vec<ToolRun> = chat
            .runs
            .iter()
            .skip(start)
            .filter(|r| r.state == RunState::Proposed)
            .filter_map(|r| {
                let input = if r.part_of.is_some() { r.input.clone() } else { open.iter().find(|c| c.id == r.call)?.input.clone() };
                Some(ToolRun {
                    script_owner: None,
                    script_base: r.script_base.clone(),
                    call: format!("{}#{}", h.call, r.call),
                    tool: r.tool.clone(),
                    state: RunState::Proposed,
                    what: r.what.clone(),
                    line: r.line.clone(),
                    messages: r.messages.iter().map(|m| in_full(chat, m)).collect(),
                    found: r.found.clone(),
                    result: String::new(),
                    part_of: Some(h.call.clone()),
                    input: named_in_full(chat, input),
                    by_always: false,
                    undone: false,
                    next_model: None,
                })
            })
            .collect();
        if lifted.is_empty() {
            return;
        }
        let waits = self.ai.assistant.chats.get(&h.parent).and_then(|p| p.run(&h.call)).is_some_and(|r| r.state == RunState::Waiting);
        let said = if waits { LIFTED } else { NOT_LIFTED };
        for r in chat.runs.iter_mut().skip(start).filter(|r| r.state == RunState::Proposed) {
            r.state = if waits { RunState::Ran } else { RunState::Declined };
            r.result = said.into();
        }
        if !waits {
            return;
        }
        let Ok(mut parent) = self.take_chat(&h.parent) else { return };
        // What it proposes names its mail (a subject, a body quoting it): in the parent now, so
        // the parent holds that mail, as once the helper answers.
        for a in &chat.accounts {
            parent.holds(a);
        }
        let from = parent.runs.len();
        parent.runs.extend(lifted);
        self.allow_by_policy(&mut parent, from);
        self.put_chat(parent);
    }
}

/// `name`, a message's name in helper chat `chat`, as its full id; anything else as it is.
fn in_full(chat: &Chat, name: &str) -> String {
    chat.message_named(name).map_or_else(|| name.to_string(), |k| k.to_id())
}

/// `input`, a change helper chat `chat` proposed, with the messages it names by their full ids.
fn named_in_full(chat: &Chat, mut input: Value) -> Value {
    for field in NAMING {
        match input.get_mut(field) {
            Some(Value::String(s)) => *s = in_full(chat, s),
            Some(Value::Array(list)) => {
                for v in list.iter_mut() {
                    if let Value::String(s) = v {
                        *s = in_full(chat, s);
                    }
                }
            }
            _ => {}
        }
    }
    input
}
