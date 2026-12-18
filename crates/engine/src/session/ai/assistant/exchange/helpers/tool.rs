//! The `delegate` tool, as the model is told it and as its calls are checked. Told only once
//! loaded (`tools/deferred.rs`), so the start of every question stays as it was. A call checks
//! all it's given before anything starts: the task, the model, the accounts, the tools and the
//! messages; then the helper waits its turn to start (`running.rs`), and the call waits for its
//! answer.

use serde_json::{Value, json};

use super::running::HelperAsk;
use super::*;
use crate::session::ai::AiPrefs;
use mailcraft_model::{AiTool, AiToolCall};

/// The longest task handed to a helper, in characters.
const TASK_CHARS_MOST: usize = 8_000;
/// The longest title for its card, in characters.
const TITLE_CHARS_MOST: usize = 80;
/// The most tools, accounts and messages a call names; each name read to [`NAME_CHARS`].
const TOOLS_MOST: usize = 40;
const ACCOUNTS_MOST: usize = 20;
const POINTED_MOST: usize = 20;
const NAME_CHARS: usize = 64;
/// The most helpers one reply starts (since the person last said something).
pub(super) const HELPERS_A_REPLY: usize = 6;

/// `delegate`, as the model is told it, offering the profiles in `ai` a helper may ask (never
/// search by meaning's); none when there's none.
pub(in crate::session::ai::assistant) fn delegate_tool(ai: &AiPrefs) -> Option<AiTool> {
    let embeds = ai.uses.get(&AiTask::Meaning);
    let decides = ai.uses.get(&AiTask::Decision);
    let profiles: Vec<&AiProfile> = ai.profiles.iter().filter(|p| Some(&p.id) != embeds).collect();
    if profiles.is_empty() {
        return None;
    }
    let ids: Vec<&str> = profiles.iter().map(|p| p.id.as_str()).collect();
    let said: Vec<String> = profiles
        .iter()
        .map(|p| {
            let place = if p.local() { "on this computer" } else { "in the cloud" };
            let default = if Some(&p.id) == decides { ", the default" } else { "" };
            format!("{}: {} ({place}{default})", p.id, p.name.chars().take(NAME_CHARS).collect::<String>())
        })
        .collect();
    let schema = json!({"type": "object", "properties": {
        "task": {"type": "string", "maxLength": TASK_CHARS_MOST, "description": "What the helper is to do, whole: it sees nothing of this chat but this and the messages you point at"},
        "title": {"type": "string", "maxLength": TITLE_CHARS_MOST, "description": "A few words for its card"},
        "profile": {"type": "string", "enum": ids, "description": format!("The model it asks: {}. When not said, the one for quick decisions", said.join("; "))},
        "tools": {"type": "array", "items": {"type": "string"}, "maxItems": TOOLS_MOST, "description": "Only these of your tools (when not said: every one a helper may have)"},
        "accounts": {"type": "array", "items": {"type": "string"}, "maxItems": ACCOUNTS_MOST, "description": "Only these accounts' mail, by id (when not said: every account you may read)"},
        "messages": {"type": "array", "items": {"type": "string"}, "maxItems": POINTED_MOST, "description": "Messages you've seen that it starts from, by id"}},
        "required": ["task"], "additionalProperties": false});
    Some(AiTool {
        name: DELEGATE.into(),
        description: format!(
            "Hand a self-contained part of the work to a helper with a context of its own: it does it with its own tools and answers once, as text linking what it relied on. Helpers can't send, approve, or start helpers; the changes they propose come to the person in this chat. Call several at once to work in parallel: at most {HELPERS_A_REPLY} a reply. Example: {{\"task\": \"Find what Zoe asked for in March, and the files she sent\", \"title\": \"Zoe in March\"}}."
        ),
        schema,
    })
}

/// The names `input` gives as `field`: a list (or, as a small model may write it, one text of
/// names separated by commas); none when not given. Too many, or one too long, is why not.
fn names(input: &Value, field: &str, most: usize) -> Result<Option<Vec<String>>, String> {
    let given: Vec<String> = match input.get(field) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(a)) => {
            a.iter().map(|v| v.as_str().map(str::to_string).ok_or(format!("`{field}`: a list of texts"))).collect::<Result<_, _>>()?
        }
        Some(Value::String(s)) => s.split(',').map(str::to_string).collect(),
        Some(_) => return Err(format!("`{field}`: a list of texts")),
    };
    if given.len() > most {
        return Err(format!("`{field}`: at most {most}"));
    }
    let mut names: Vec<String> = Vec::new();
    for name in given.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
        if name.chars().count() > NAME_CHARS {
            return Err(format!("`{field}`: each at most {NAME_CHARS} characters"));
        }
        if !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
    }
    Ok(Some(names))
}

/// How many helpers `chat`'s reply going on started: its calls of `delegate` since the person
/// (or what started it) last said something.
fn delegated_this_reply(chat: &Chat) -> usize {
    let said = chat.turns.iter().rposition(|t| t.turn.role == AiRole::User && t.turn.results.is_empty()).map_or(0, |n| n.saturating_add(1));
    let calls: HashSet<&str> =
        chat.turns.iter().skip(said).filter(|t| t.turn.role == AiRole::Assistant).flat_map(|t| t.turn.calls.iter().map(|c| c.id.as_str())).collect();
    chat.runs.iter().filter(|r| r.tool == DELEGATE && calls.contains(r.call.as_str())).count()
}

impl Session {
    /// `delegate`, called by chat `chat` asking `profile`: checked, its helper queued to start,
    /// and the call waiting for its answer; why not, when it can't be.
    pub(in crate::session::ai::assistant) fn tool_delegate(&mut self, chat: &Chat, profile: &AiProfile, call: &AiToolCall) -> Outcome {
        match self.delegate_checked(chat, profile, call) {
            Ok(ask) => {
                let what = phrase!("Helper: {title}", title = ask.title.as_str());
                self.ai.assistant.helpers.queue(ask);
                Outcome::Scripting { what }
            }
            Err(why) => Outcome::failed(Phrase::plain(DELEGATE), why),
        }
    }

    /// The helper `call` of chat `chat` (asking `profile`) asks for, all it's given checked.
    fn delegate_checked(&self, chat: &Chat, profile: &AiProfile, call: &AiToolCall) -> Result<HelperAsk, String> {
        let input = &call.input;
        if delegated_this_reply(chat) >= HELPERS_A_REPLY {
            return Err(format!("at most {HELPERS_A_REPLY} helpers a reply: go on with what they found"));
        }
        let task = input
            .get("task")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or("`task` (what the helper is to do) is required")?;
        if task.chars().count() > TASK_CHARS_MOST {
            return Err(format!("`task`: at most {TASK_CHARS_MOST} characters"));
        }
        let title = input.get("title").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).unwrap_or(task);
        let title: String = title.lines().next().unwrap_or_default().chars().take(TITLE_CHARS_MOST).collect();
        let requested = input.get("profile").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty());
        let accounts = names(input, "accounts", ACCOUNTS_MOST)?.filter(|a| !a.is_empty());
        // Never more than the chat may read, whatever model would read them.
        if let Some(outside) = accounts.iter().flatten().find(|a| self.unreadable(a, profile).is_some()) {
            return Err(format!("{outside} isn't an account this chat may read"));
        }
        // Its model must be allowed the mail its parent holds, which the task may quote, and that
        // of the accounts it's narrowed to.
        let mut needed = chat.accounts.clone();
        needed.extend(accounts.iter().flatten().filter(|a| !chat.accounts.contains(a)).cloned());
        let helper = self.helper_profile(requested, profile, &needed)?;
        let scope = self.helper_scope(chat, profile, accounts.as_deref(), &helper)?;
        let pointed = self.delegate_pointed(chat, input, &scope)?;
        let tools = self.delegate_tools(chat, profile, &helper, &scope, names(input, "tools", TOOLS_MOST)?)?;
        let told_all = input.get("tools").is_some_and(|t| !t.is_null());
        Ok(HelperAsk {
            parent: chat.id.clone(),
            call: call.id.clone(),
            title,
            task: task.to_string(),
            helper: HelperOf { parent: chat.id.clone(), call: call.id.clone(), profile: helper.id.clone(), accounts: scope, tools, told_all },
            pointed,
            holds: chat.accounts.clone(),
        })
    }

    /// The messages `input` points the helper at, by their full ids: each one chat `chat` has
    /// seen, of an account in `scope`.
    fn delegate_pointed(&self, chat: &Chat, input: &Value, scope: &[String]) -> Result<Vec<String>, String> {
        let mut pointed = Vec::new();
        for name in names(input, "messages", POINTED_MOST)?.unwrap_or_default() {
            let key = chat.linked_message(&name).ok_or_else(|| format!("{name} isn't a message this chat has seen"))?;
            if !scope.contains(&key.account) {
                return Err(format!("{name} is in an account the helper may not read"));
            }
            pointed.push(key.to_id());
        }
        Ok(pointed)
    }

    /// The tools a helper of chat `chat` (asking `parent`) gets, asking `helper` and reading
    /// `scope`: those `chat` has that a helper may (only those `asked` for, when it names
    /// them), and that `helper` may have.
    fn delegate_tools(
        &self,
        chat: &Chat,
        parent: &AiProfile,
        helper: &AiProfile,
        scope: &[String],
        asked: Option<Vec<String>>,
    ) -> Result<Vec<String>, String> {
        let mine: Vec<String> = self.offered_tools(chat, parent).into_iter().map(|t| t.name).filter(|n| self.helper_may_have(n)).collect();
        if let Some(unknown) = asked.iter().flatten().find(|n| !mine.contains(n)) {
            return Err(format!("{unknown} isn't a tool a helper may have: name yours, but delegate, scripts, commands, loops and memory writes"));
        }
        // What its own model may have there: a plugin's grant and how far mail may go hold.
        let scoped = AiProfile { helper_accounts: Some(scope.iter().cloned().collect()), ..helper.clone() };
        let child = Chat {
            plugin_scope: chat.plugin_scope.clone(),
            started_by_mail: chat.started_by_mail,
            automation_origin: chat.automation_origin,
            ..Chat::default()
        };
        let its: Vec<String> = self.offered_tools(&child, &scoped).into_iter().map(|t| t.name).collect();
        let tools: Vec<String> = mine.into_iter().filter(|n| its.contains(n) && asked.as_ref().is_none_or(|a| a.contains(n))).collect();
        if tools.is_empty() {
            return Err("none of those tools is one a helper may have".into());
        }
        Ok(tools)
    }
}
