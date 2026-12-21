//! Tools told when wanted, as harnesses with a tool search load them: every question carries a
//! small core ([`CORE`]: finding and reading mail, the plan, recall, skills and the MCP servers'
//! own search, and scripts) and `load_tools`, whose description lists the rest, each by its name
//! and a line; a tool the model loads, or calls by its name, is told from its next step on, for
//! the rest of the chat. Told every tool, a question carried 38 of them (about 33 KB, 13k tokens):
//! a model of 16k tokens had no room left for the chat, and one in the cloud paid for them at
//! every step. What's loaded is read from the chat's own calls, so a chat reopened later asks
//! with the same tools; loaded tools come after the core and `load_tools`, in the order they were
//! loaded, so the start of a question a provider keeps in its cache stays as it was.

use mailcraft_model::AiTool;
use serde_json::{Value, json};

use super::super::*;
use super::Outcome;
use crate::Session;
use crate::session::ai::memory;

/// The tool's name.
pub(in crate::session::ai::assistant) const LOAD_TOOLS: &str = "load_tools";
/// The most names one call loads, and the most characters of a name read.
const NAMES_MOST: usize = 40;
const NAME_CHARS: usize = 64;
/// The most characters said of a tool in `load_tools`' list.
const LINE_CHARS: usize = 110;

/// The tools every question carries, where the chat may have them.
const CORE: [&str; 12] = [
    "find_messages",
    "grep_messages",
    "read_message",
    "read_thread",
    "everything_with",
    exchange::PLAN_TOOL,
    memory::RECALL,
    skills::USE_SKILL,
    script::FIND_TOOLS,
    script::CALL_MCP_TOOL,
    script::RUN_SCRIPT,
    script::CHECK_SCRIPT,
];

/// Tools loaded with another, whose schema says theirs in its terms: `change_rule`'s conditions
/// and actions are `add_rule`'s, said once.
const WITH: [(&str, &str); 1] = [(changes::CHANGE_RULE, changes::ADD_RULE)];

/// Whether every question carries `tool`: Chrome's too, offered only while the chat holds a
/// connection (`chrome.rs`), so a chat the person connected Chrome to is told them at once, as a
/// loop's own chat is its loop's.
fn is_core(tool: &str) -> bool {
    CORE.contains(&tool) || super::is_chrome_tool(tool)
}

/// What the model is told of `all`, the tools `chat` may have, in their order: the core (and, in
/// a loop's own chat, its loop's tools);
/// `load_tools`, listing the rest; then those of the rest `chat` loaded, in the order it did.
/// All of them when none is left for later.
pub(in crate::session::ai::assistant) fn told_tools(all: Vec<AiTool>, chat: &Chat) -> Vec<AiTool> {
    // A loop's own chat is woken to move its loop on: its loop's tools are its work, told at once.
    let in_loop = chat.loop_id.is_some();
    let (mut told, rest): (Vec<AiTool>, Vec<AiTool>) =
        all.into_iter().partition(|t| is_core(&t.name) || (in_loop && mailcraft_model::loops::is_loop_tool(&t.name)));
    if rest.is_empty() {
        return told;
    }
    told.push(load_tool(&rest));
    let names: Vec<&str> = rest.iter().map(|t| t.name.as_str()).collect();
    for name in loaded(chat, &names) {
        if let Some(t) = rest.iter().find(|t| t.name == name) {
            told.push(t.clone());
        }
    }
    told
}

/// The names of `later`, the tools told only once loaded, that `chat` loaded, in the order it
/// loaded them: by `load_tools`, by calling one by its name, or by keeping a script
/// (`keep_script`), whose own tool it is there to run: left unloaded, a model ran the kept script
/// through `run_script`, where web and browser requests are refused, again and again.
fn loaded(chat: &Chat, later: &[&str]) -> Vec<String> {
    let mut loaded: Vec<String> = Vec::new();
    let calls = chat.turns.iter().filter(|t| t.turn.role == AiRole::Assistant).flat_map(|t| &t.turn.calls);
    for call in calls {
        let named = match call.name.as_str() {
            LOAD_TOOLS => names_in(&call.input),
            script::KEEP_SCRIPT => call.input.get("name").and_then(Value::as_str).map(str::to_string).into_iter().collect(),
            _ => vec![call.name.clone()],
        };
        for name in named {
            for one in with_companions(&name) {
                if later.contains(&one.as_str()) && !loaded.contains(&one) {
                    loaded.push(one);
                }
            }
        }
    }
    loaded
}

/// `name`, after the tools loaded with it.
fn with_companions(name: &str) -> Vec<String> {
    let companions = WITH.iter().filter(|(tool, _)| *tool == name).map(|(_, with)| (*with).to_string());
    companions.chain([name.to_string()]).collect()
}

/// The names `input` gives: `names`, a list (or, as a small model may write it, one text of
/// names separated by commas); at most [`NAMES_MOST`], each cut to [`NAME_CHARS`].
fn names_in(input: &Value) -> Vec<String> {
    let given: Vec<String> = match input.get("names") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        Some(Value::String(s)) => s.split(',').map(str::to_string).collect(),
        _ => Vec::new(),
    };
    let mut names: Vec<String> = Vec::new();
    for name in given.iter().map(|n| n.trim().chars().take(NAME_CHARS).collect::<String>()).filter(|n| !n.is_empty()) {
        if !names.contains(&name) {
            names.push(name);
        }
        if names.len() >= NAMES_MOST {
            break;
        }
    }
    names
}

/// What a tool's line in the list says: the start of its description, on one line (one written
/// over lines, a kept script's or a plugin's, can't start a line that reads as another tool's),
/// to the end of its first sentence or the first colon, at most [`LINE_CHARS`]; cut inside
/// brackets, it ends before them (`as it arrives (`sent`: …` is `as it arrives`).
fn line(tool: &AiTool) -> String {
    let d = tool.description.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = [". ", ": ", " Example:"].iter().filter_map(|stop| d.find(stop)).min().unwrap_or(d.len());
    let mut first = d.get(..end).unwrap_or(&d);
    if let Some(open) = first.rfind('(').filter(|&open| !first.get(open..).is_some_and(|b| b.contains(')'))) {
        first = first.get(..open).unwrap_or(first).trim_end();
    }
    let first = first.trim_end_matches(['.', ',']);
    if first.chars().count() > LINE_CHARS {
        format!("{}…", first.chars().take(LINE_CHARS).collect::<String>().trim_end())
    } else {
        first.to_string()
    }
}

/// `load_tools`, as the model is told it: the tools in `later`, by name, each with its line.
fn load_tool(later: &[AiTool]) -> AiTool {
    let list: Vec<String> = later.iter().map(|t| format!("- {}: {}", t.name, line(t))).collect();
    AiTool {
        name: LOAD_TOOLS.into(),
        description: format!(
            "Load more of your tools by name, when you need them: those for changes, and these. Each is yours from your next step on, for the rest of the chat; calling one by its name loads it too. Example: {{\"names\": [\"list_folders\", \"move_messages\"]}}.\n{}",
            list.join("\n")
        ),
        schema: json!({"type": "object", "properties": {
            "names": {"type": "array", "items": {"type": "string"}, "maxItems": NAMES_MOST, "description": "The tools' names, from the list"}},
            "required": ["names"], "additionalProperties": false}),
    }
}

impl Session {
    /// `load_tools` for `chat`, asked of `profile`: the tools it names that the chat may have,
    /// loaded (told from the next step on, as [`told_tools`] reads them from the call); why not, when
    /// it names none of them.
    pub(in crate::session::ai::assistant) fn tool_load(&self, chat: &Chat, profile: &AiProfile, input: &Value) -> Outcome {
        let asked = names_in(input);
        if asked.is_empty() {
            return Outcome::failed(Phrase::plain(LOAD_TOOLS), "give `names`: the tools' names, from load_tools' list".into());
        }
        let all = self.offered_tools(chat, profile);
        let (mut loaded, mut had, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
        for name in asked {
            match all.iter().find(|t| t.name == name) {
                Some(_) if is_core(&name) => had.push(name),
                Some(_) => {
                    for one in with_companions(&name) {
                        if all.iter().any(|t| t.name == one) && !loaded.contains(&one) {
                            loaded.push(one);
                        }
                    }
                }
                None => unknown.push(name),
            }
        }
        if loaded.is_empty() && had.is_empty() {
            return Outcome::failed(Phrase::plain(LOAD_TOOLS), format!("no tool named {}: the names are in load_tools' list", unknown.join(", ")));
        }
        let mut result = String::new();
        if !loaded.is_empty() {
            result.push_str(&format!("Loaded {}: yours from your next step on.", loaded.join(", ")));
        }
        if !had.is_empty() {
            result.push_str(&format!(" Already yours: {}.", had.join(", ")));
        }
        if !unknown.is_empty() {
            result.push_str(&format!(" No tool named {}.", unknown.join(", ")));
        }
        // Nothing new loaded: its card says only its title.
        let what = if loaded.is_empty() { Phrase::default() } else { phrase!("Loaded tools: {tools}", tools = loaded.join(", ")) };
        Outcome::ran(&what, Vec::new(), result.trim_start().to_string(), json!({"loaded": loaded}))
    }
}

#[cfg(test)]
impl Session {
    /// Every tool chat `chat`'s model may have, told it now or loading it.
    pub(crate) fn assistant_tools(&self, chat: &str) -> Vec<AiTool> {
        let Some(chat) = self.ai.assistant.chats.get(chat) else { return Vec::new() };
        self.assistant_profile(chat).map(|profile| self.offered_tools(chat, &profile)).unwrap_or_default()
    }

    /// Tool `name` as chat `chat`'s model may have it; none when it may not.
    pub(crate) fn assistant_tool(&self, chat: &str, name: &str) -> Option<AiTool> {
        self.assistant_tools(chat).into_iter().find(|t| t.name == name)
    }
}
