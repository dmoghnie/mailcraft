//! The assistant's commands: the chats kept, saying something in one, deciding on what it
//! proposed, stopping it, choosing its model, and deleting chats.

mod plugins;
pub(super) mod run_command;

use serde_json::{Value, json};

use super::context::ITEMS_MOST;
use super::*;
use crate::{CmdError, CmdResult, CommandSpec, Session, p};

const WHERE: &str = "AI assistant";
/// The longest selected part pointed at, in bytes.
pub const QUOTE_MOST: usize = 64 << 10;

/// The assistant's commands, its kept scripts' (`script.*`) and its automations'
/// (`automation.*`).
pub(crate) fn commands() -> Vec<CommandSpec> {
    let mut all = chats();
    all.extend(script::script_commands());
    all.extend(script::form_commands());
    all.extend(plugins::commands());
    all.extend(super::skills::commands());
    all.extend(super::automations::commands());
    all.extend(super::kept::agent_commands());
    all.extend(super::exchange::review::commands());
    all
}

fn list_chats(s: &mut Session, v: &Value) -> CmdResult {
    s.assistant_load();
    let assistant = &s.ai.assistant;
    let row = |h: &ChatHead| json!({"id": h.id, "title": h.title, "created": h.created, "updated": h.updated, "unread": h.unread, "asking": assistant.asking(&h.id).is_some(), "waitsOnYou": h.waits_on_you, "automationOrigin": h.automation_origin, "locked": h.locked});
    if ["limit", "cursor", "query"].iter().all(|key| v.get(key).is_none()) {
        return Ok(json!({"chats": assistant.listed().map(row).collect::<Vec<_>>()}));
    }
    let query = v
        .get("query")
        .map_or(Some(""), Value::as_str)
        .filter(|q| q.len() <= 1024)
        .ok_or_else(|| CmdError::Params("expected a title query of at most 1024 bytes".into()))?
        .trim()
        .to_lowercase();
    let limit = v
        .get("limit")
        .map_or(Some(25), Value::as_u64)
        .filter(|n| (1..=100).contains(n))
        .ok_or_else(|| CmdError::Params("expected a page size from 1 to 100".into()))? as usize;
    let cursor: Option<(i64, u64, String)> = v
        .get("cursor")
        .filter(|c| !c.is_null())
        .map(|c| serde_json::from_value(c.clone()).map_err(|_| CmdError::Params("invalid chat history cursor".into())))
        .transpose()?;
    let (heads, next) = assistant.history_page(&query, cursor.as_ref(), limit);
    Ok(json!({"chats":heads.into_iter().map(row).collect::<Vec<_>>(), "nextCursor":next}))
}

fn chats() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("assistant.chats", "List the chats with MailCraft's AI", WHERE, list_chats)
            .params(r#"{"query"?: title substring, "limit"?: 1..100 (default 25), "cursor"?: nextCursor from the previous page} (an open loop's chats aren't listed: loop.get names them)"#),
        CommandSpec::new("ui.aiSettings", "AI settings", "Home", |s, v| {
            let section = match v.get("section") {
                None => crate::AiSection::Models,
                Some(value) => serde_json::from_value(value.clone()).map_err(|_| CmdError::Params("Unknown AI settings section".into()))?,
            };
            s.ai.settings_requested = Some(section);
            Ok(json!({"section": section}))
        }).params(r#"{"section"?: "models" | "tasks" | "accounts" | "spending" | "assistant" | "memory" | "automations" | "allowed" | "library" | "record"}"#),
        CommandSpec::new("assistant.pane", "Ask AI", "Home", |s, v| {
            let pane = &mut s.prefs.assistant_pane;
            pane.shown = p::bool(v, "on").unwrap_or(!pane.shown || v.get("width").is_some());
            if let Some(w) = p::u64(v, "width") {
                let (least, most) = (*ASSISTANT_WIDTH.start(), *ASSISTANT_WIDTH.end());
                pane.width = u16::try_from(w).unwrap_or(most).clamp(least, most);
            }
            Ok(json!({"shown": pane.shown, "width": pane.width}))
        })
        .params(r#"{"on"?: bool (shown or hidden; not given: the other way, or shown when a width is given), "width"?: number}"#),
        CommandSpec::new("assistant.chat", "Show a chat with MailCraft's AI", WHERE, show).params(r#"{"chat": string}"#),
        // How each reply went, never what was said.
        CommandSpec::new("assistant.trace", "How MailCraft's AI's replies went", WHERE, |s, v| Ok(json!({"replies": s.ai_traces(p::str(v, "chat"))})))
            .params(r#"{"chat"?: string (its replies alone)} (newest first: when, the model, questions and steps, the tools called and how each went, the tokens read and written, and how it ended)"#),
        CommandSpec::new("assistant.open", "Open what an answer of MailCraft's AI links to", WHERE, open).params(r#"{"chat": string, "link": string (as the answer has it: mailcraft:m0123456789)} (an event or a person: gives {"event": {"uid", "occurrence"}} or {"person": uid} for the window to open; a document: {"document": {"id", "folder", "path"}}, its folder for the window to show)"#),
        CommandSpec::new("assistant.send", "Say something to MailCraft's AI", WHERE, send).params(
            r#"{"chat"?: string (none: a new chat), "text": string, "alternateBrowser"?: bool (new chat only), "memory"?: bool (new chat only; false: it's told nothing remembered and has no memory tools), "browserRoute"?: string (configured route, new chat only), "context"?: [{"kind": "message", "id": string} | {"kind": "quote", "id": string, "text": string (the part selected)} | {"kind": "folder", "account": string, "folder": string}], "profile"?: string (the model the chat asks from now on; empty: the one chat work goes to), "skill"?: string (a new chat begun with this skill: its instructions, its tools and its model; "text" may then be empty), "agent"?: string (a new chat begun as a conversation of this agent, by id from agent.list: it goes by the agent's instructions, model, tools and accounts, and uses only what the agent is granted; none: the Assistant's), "queue"?: bool (said while it answers: true keeps it for after the answer; else it goes in before its next step), "anyway"?: bool (said even if it looks like it holds a key or password)} (one that does isn't said: gives {"credential": {"kind", "said", "name", "hosts"}}, to keep it as a secret with ai.secretKeep)"#,
        ),
        CommandSpec::new("assistant.edit", "Change what you said to MailCraft's AI and send it again", WHERE, |s, v| {
            not_a_helper(s, v)?;
            let chat = p::req_str(v, "chat")?.to_string();
            let text = p::req_str(v, "text")?.to_string();
            if let Some(held) = credential_held(s, v, &text) {
                return Ok(held);
            }
            s.assistant_edit(&chat, at(v, "turn")?, &text)?;
            Ok(json!({"chat": chat}))
        })
        .params(r#"{"chat": string, "turn": number (the index in the chat's "turns" of what you said), "text": string, "anyway"?: bool} (the chat from there on is kept as a version, switched back to with assistant.branch; text holding a key isn't said, as assistant.send)"#),
        CommandSpec::new("assistant.regenerate", "Ask MailCraft's AI for its last answer again", WHERE, |s, v| {
            not_a_helper(s, v)?;
            let chat = p::req_str(v, "chat")?.to_string();
            s.assistant_regenerate(&chat)?;
            Ok(json!({"chat": chat}))
        })
        .params(r#"{"chat": string} (the answer there now is kept as a version)"#),
        CommandSpec::new("assistant.branch", "Show another version of a chat with MailCraft's AI", WHERE, |s, v| {
            not_a_helper(s, v)?;
            let chat = p::req_str(v, "chat")?.to_string();
            s.assistant_branch(&chat, at(v, "at")?, at(v, "version")?)?;
            Ok(json!({"chat": chat}))
        })
        .params(r#"{"chat": string, "at": number (the turn its "forks" entry is at), "version": number (from 0, in the order made)}"#),
        CommandSpec::new("assistant.unqueue", "Take back what waits to be said to MailCraft's AI", WHERE, |s, v| {
            let chat = p::req_str(v, "chat")?.to_string();
            let taken = s.assistant_unqueue(&chat, index(v)?)?;
            Ok(json!({"text": taken.text, "context": taken.context}))
        })
        .params(r#"{"chat": string, "index": number (in the chat's "pending", from 0)} (gives what it was: {"text", "context"}, to change and send again)"#),
        CommandSpec::new("assistant.sendNow", "Say now what waits to be said to MailCraft's AI", WHERE, |s, v| {
            let chat = p::req_str(v, "chat")?.to_string();
            Ok(json!({"sent": s.assistant_send_now(&chat, index(v)?)?}))
        })
        .params(r#"{"chat": string, "index": number (in the chat's "pending", from 0)} (while it answers, it goes in before its next step: {"sent": false}; else it's said at once: {"sent": true})"#),
        CommandSpec::new("assistant.decide", "Approve or decline what MailCraft's AI proposed", WHERE, |s, v| {
            let chat = p::req_str(v, "chat")?.to_string();
            let approve = p::bool(v, "approve").ok_or_else(|| CmdError::Params("`approve` (bool) is required".into()))?;
            let always = p::bool(v, "always").unwrap_or(false);
            let decided = s.assistant_decide(&chat, p::str(v, "call"), approve, always)?;
            Ok(json!({"decided": decided}))
        })
        .params(r#"{"chat": string, "call"?: string (none: everything it proposed that may be decided with others, as `review.list` says, "bulk" to approve and "declineBulk" to decline: what's decided on its own, a delete, new standing permission, and to approve it a loop's message, needs its call), "approve": bool, "always"?: bool (with approve and a call: that kind of change, in those accounts, from there, is made without asking from now on; only what Undo puts back; the person's alone)}"#),
        CommandSpec::new("assistant.undoMade", "Undo a change MailCraft's AI made", WHERE, |s, v| {
            let chat = p::req_str(v, "chat")?.to_string();
            s.assistant_undo_made(&chat, Some(p::req_str(v, "call")?), None)
        })
        .params(r#"{"chat": string, "call": string} (what that call made, put back as far as it can be: {"undone": [what], "failed": [{"what", "why"}]})"#),
        CommandSpec::new("assistant.undoRun", "Undo all a reply of MailCraft's AI made", WHERE, |s, v| {
            let chat = p::req_str(v, "chat")?.to_string();
            let turn = match v.get("turn") {
                None | Some(Value::Null) => None,
                Some(t) => Some(t.as_u64().and_then(|t| usize::try_from(t).ok()).ok_or_else(|| CmdError::Params("`turn` is a turn's place, from 0".into()))?),
            };
            s.assistant_undo_made(&chat, None, turn)
        })
        .params(r#"{"chat": string, "turn"?: number (the person's turn that began it; none: the last reply that changed anything)} (newest first, as far as each can be put back: a message moved since isn't forced; {"undone": [what], "failed": [{"what", "why"}]})"#),
        CommandSpec::new("assistant.stop", "Stop MailCraft's AI in a chat", WHERE, |s, v| {
            let chat = p::req_str(v, "chat")?.to_string();
            Ok(json!({"stopped": s.assistant_stop(&chat)?}))
        })
        .params(r#"{"chat": string}"#),
        CommandSpec::new("assistant.retry", "Ask MailCraft's AI again in a chat, as it is", WHERE, |s, v| {
            not_a_helper(s, v)?;
            let chat = p::req_str(v, "chat")?.to_string();
            s.assistant_retry(&chat)?;
            Ok(json!({"chat": chat}))
        })
        .params(r#"{"chat": string}"#),
        CommandSpec::new("memory.leaveOut", "Leave memory out of a chat", WHERE, |s, v| {
            not_a_helper(s, v)?;
            let id = p::req_str(v, "chat")?.to_string();
            let out = p::bool(v, "out").ok_or_else(|| CmdError::Params("`out` (bool) is required".into()))?;
            if s.assistant_busy(&id) {
                return Err(CmdError::Disabled("memory is left out of a chat, or used in it again, once it has answered".into()));
            }
            s.assistant_chat(&id)?.memory_out = out;
            s.assistant_changed(&id);
            Ok(json!({"chat": id, "out": out}))
        })
        .params(r#"{"chat": string, "out": bool} (left out, the chat's model is told nothing remembered and has none of memory's tools: it neither reads nor writes it, in this chat alone; a new chat: assistant.send's "memory": false)"#),
        CommandSpec::new("assistant.why", "Where the values of what MailCraft's AI proposed are found", WHERE, |s, v| {
            let id = p::req_str(v, "chat")?.to_string();
            let call = p::req_str(v, "call")?.to_string();
            s.assistant_chat(&id)?;
            Ok(json!({"why": s.proposal_why(&id, &call)}))
        })
        .params(r#"{"chat": string, "call": string} (each value of the change proposed, by field, and where it's found in the chat before it: "typed" by the person, "pointed" at, "read" by a tool (its call, and the message's link where it can be told), "remembered", or found nowhere: "inferred" (the model's wording) or "unsupported" (a fact with nothing behind it). Where a value is, never that it's right)"#),
        CommandSpec::new("assistant.browserPane", "Use the browser pane for this chat", WHERE, Session::browser_pane_command).leaves_body()
            .params(r#"{"chat":string,"page"?:number,"action":"open"|"retryCapacity"|"retryNavigation"|"newTab"|"focusTab"|"linkAt"|"frame"|"takeControl"|"resume"|"back"|"forward"|"reload"|"navigate"|"click"|"wheel"|"type"|"key"|"resize"|"close"}"#),
        CommandSpec::new("assistant.browser", "Choose a configured browser for this chat", WHERE, |s,v| {
            not_a_helper(s, v)?;
            let id=p::req_str(v,"chat")?;
            let explicit = chosen_browser(s,v)?;
            let alternate=explicit.is_some() || p::bool(v,"alternate").ok_or_else(|| CmdError::Params("choose a configured browser".into()))?;
            if explicit.is_none() && alternate && s.prefs.ai.chat_browser_endpoint(true).is_none() {return Err(CmdError::Params("configure the alternate local browser first".into()));}
            let target=explicit.or_else(||alternate.then(||s.prefs.ai.alternate_browser()).flatten());
            if s.prefs.ai.browser_for_selection(alternate, target.clone()) != Some(mailcraft_model::job::BrowserTarget::ChromeTab) { s.disconnect_chrome(id); }
            let chat=s.assistant_chat(id)?;
            chat.alternate_browser=alternate;
            chat.browser_override=target;
            s.assistant_changed(id);
            Ok(json!({"alternate":alternate}))
        }).params(r#"{"chat":string,"alternate"?:bool,"browserRoute"?:string}"#),
        CommandSpec::new("assistant.moveChrome", "Use Chrome in this chat instead of the chat holding it", WHERE, |s, v| {
            not_a_helper(s, v)?;
            let to = p::req_str(v, "chat")?.to_string();
            let from = p::req_str(v, "from")?.to_string();
            s.move_chrome(&from, &to)?;
            Ok(json!({"chat": to}))
        })
        .params(r#"{"chat": string (the chat to use Chrome in), "from": string (the chat holding it now; the sites approved there are forgotten)}"#),
        CommandSpec::new("assistant.checkBrowsers", "Check whether each local browser is ready", WHERE, Session::check_browsers_command).params("{}"),
        CommandSpec::new("assistant.model", "Choose the model a chat asks", WHERE, |s, v| {
            not_a_helper(s, v)?;
            let chat = p::req_str(v, "chat")?.to_string();
            let profile = match p::req_str(v, "profile")? {
                "" => None,
                id => Some(s.prefs.ai.profile(id).map(|p| p.id.clone()).ok_or_else(|| CmdError::Params("no such model profile".into()))?),
            };
            s.assistant_chat(&chat)?.profile.clone_from(&profile);
            s.assistant_changed(&chat);
            Ok(json!({"profile": profile}))
        })
        .params(r#"{"chat": string, "profile": string (empty: the one chat work goes to)}"#),
        CommandSpec::new("assistant.delete", "Delete a chat with MailCraft's AI", WHERE, |s, v| {
            let chat = p::req_str(v, "chat")?.to_string();
            s.assistant_delete(&chat)?;
            Ok(json!({"deleted": chat}))
        })
        .params(r#"{"chat": string}"#),
        CommandSpec::new("assistant.deleteAll", "Delete every chat with MailCraft's AI", WHERE, |s, _| {
            Ok(json!({"deleted": s.assistant_delete_all()?}))
        }),
        CommandSpec::new("assistant.saveFile", "Save a file MailCraft's AI made", WHERE, save_file)
            .params(r#"{"chat": string, "file": string (its id in the chat), "path": string, "open"?: bool (saved to be opened by another app: never a file that runs code)}"#)
            .asks().ai_asks(),
    ]
}

/// A file the chat's model made, written where the window asked (a command never opens a
/// dialog), or for another app to open.
fn save_file(s: &mut Session, v: &Value) -> CmdResult {
    let chat = p::req_str(v, "chat")?.to_string();
    let file = p::req_str(v, "file")?.to_string();
    let path = p::req_str(v, "path")?;
    if p::bool(v, "open").unwrap_or(false) {
        crate::cmd::refuse_runnable(path)?;
    }
    let (_, data) = s.assistant_file(&chat, &file)?;
    std::fs::write(path, &data).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    crate::cmd::mark_from_internet(std::path::Path::new(path), &data);
    Ok(json!({"saved": path, "bytes": data.len()}))
}

/// A chat as the window shows it: its turns, each call's card, and what's come so far of the
/// answer it waits for.
fn show(s: &mut Session, v: &Value) -> CmdResult {
    let id = p::req_str(v, "chat")?.to_string();
    let chat = s.assistant_chat(&id)?.clone();
    let asking = s.ai.assistant.asking(&id);
    let part = asking.and_then(|q| s.ai.part(q)).map(|(text, thinking)| json!({"text": text, "thinking": thinking}));
    let profile = s.assistant_profile(&chat).ok().map(|p| json!({"id": p.id, "name": p.name, "model": p.endpoint.model, "local": p.local()}));
    // Its files by name and size: their bytes are `assistant.saveFile`'s to write.
    let mut shown = json!(chat);
    shown["files"] = json!(
        chat.files.iter().map(|f| json!({"id": f.id, "name": f.name, "mime": f.mime, "bytes": f.data.len(), "made": f.made})).collect::<Vec<_>>()
    );
    Ok(json!({"chat": shown, "asking": asking.is_some(), "part": part, "waitsOnYou": chat.waits_on_person(), "profile": profile}))
}

/// What an answer links to, gone to: a message (Mail, its folder, and it open), or the place of
/// an event, a person, a task or a note, for the window to open it. Only what the chat has seen:
/// a link is written by the model, from mail others wrote.
fn open(s: &mut Session, v: &Value) -> CmdResult {
    let id = p::req_str(v, "chat")?.to_string();
    let link = p::req_str(v, "link")?;
    let linked = s.assistant_chat(&id)?.linked(link);
    match linked.ok_or_else(|| CmdError::Failed("MailCraft's AI linked to something it hasn't found in this chat".into()))? {
        Linked::Message(key) => crate::cmd::go_to_message(s, &key),
        Linked::Found(Found::Event { account, uid, occurrence, start, .. }) => crate::cmd::go_to_event(s, &account, &uid, occurrence, start),
        Linked::Found(Found::Person { account, uid }) => crate::cmd::go_to_person(s, &account, &uid),
        Linked::Found(Found::Task { account, uid }) => crate::cmd::go_to_task(s, &account, &uid),
        Linked::Found(Found::Note { account, uid }) => crate::cmd::go_to_note(s, &account, &uid),
        // Its folder's place, for the window to show: the file itself is never opened.
        Linked::Found(Found::Document { id }) => match s.document_place(&id) {
            Some((folder, path)) => Ok(json!({"document": {"id": id, "folder": folder, "path": path}})),
            None => Err(CmdError::Failed("that document isn't in a folder granted any more".into())),
        },
    }
}

/// Which of a chat's pending things a command is for.
fn index(v: &Value) -> Result<usize, CmdError> {
    at(v, "index")
}

/// The place in a chat `key` names: a number from 0.
fn at(v: &Value, key: &str) -> Result<usize, CmdError> {
    p::u64(v, key).and_then(|i| usize::try_from(i).ok()).ok_or_else(|| CmdError::Params(format!("`{key}` (a number from 0) is required")))
}

/// Why a command that changes a chat refuses chat `v.chat`: it's a helper's, which answers the
/// assistant that started it alone (`exchange/helpers.rs`), so the person reads it, stops it
/// or deletes its parent, and goes on in its parent.
fn not_a_helper(s: &mut Session, v: &Value) -> Result<(), CmdError> {
    let Some(id) = p::str(v, "chat") else { return Ok(()) };
    s.assistant_load();
    if s.ai.assistant.heads.iter().any(|h| h.id == id && h.parent.is_some()) {
        return Err(CmdError::Disabled("a helper's chat is read-only: it answers the chat that started it, where you go on".into()));
    }
    Ok(())
}

/// What the person was about to say holds what looks like a key or a password (issue #225):
/// it isn't sent to a model, and the window offers to keep it as a secret instead
/// (`ai.secretKeep`), with a name and hosts to start from. Said as it is only when the person
/// says so (`anyway`).
fn credential_held(s: &Session, v: &Value, text: &str) -> Option<Value> {
    if p::bool(v, "anyway").unwrap_or(false) {
        return None;
    }
    let found = crate::session::ai::settings::credential_looks::first(text)?;
    let (name, hosts) = crate::session::ai::settings::secret_suggested(s, text);
    Some(json!({"credential": {"kind": found.kind.code(), "said": found.kind.said(), "name": name, "hosts": hosts}}))
}

fn send(s: &mut Session, v: &Value) -> CmdResult {
    not_a_helper(s, v)?;
    let text = p::str(v, "text").unwrap_or_default().to_string();
    if let Some(held) = credential_held(s, v, &text) {
        return Ok(held);
    }
    let context = match v.get("context") {
        None | Some(Value::Null) => Vec::new(),
        Some(c) => context_of(c)?,
    };
    let profile = p::str(v, "profile").map(|p| Some(p.to_string()).filter(|p| !p.is_empty()));
    let alternate = match v.get("alternateBrowser") {
        Some(value) => {
            if v.get("chat").is_some() {
                return Err(CmdError::Params("use assistant.browser to change an existing chat".into()));
            }
            value.as_bool().ok_or_else(|| CmdError::Params("alternateBrowser must be a boolean".into()))?
        }
        None => false,
    };
    let explicit = chosen_browser(s, v)?;
    if explicit.is_some() && v.get("chat").is_some() {
        return Err(CmdError::Params("use assistant.browser to change an existing chat".into()));
    }
    let target = match (explicit, alternate) {
        (Some(route), _) => Some(route),
        (None, true) => {
            Some(s.prefs.ai.chat_browser_endpoint(true).ok_or_else(|| CmdError::Params("configure the alternate local browser first".into()))?)
        }
        _ => None,
    };
    // A new chat may leave memory out: one begun already is changed by `memory.leaveOut`.
    let memory_out = match v.get("memory") {
        None | Some(Value::Null) => false,
        Some(_) if v.get("chat").is_some() => return Err(CmdError::Params("use memory.leaveOut to change an existing chat".into())),
        Some(m) => !m.as_bool().ok_or_else(|| CmdError::Params("`memory` must be a boolean".into()))?,
    };
    let chat = s.assistant_send(
        p::str(v, "chat"),
        &text,
        &context,
        profile,
        p::str(v, "skill"),
        super::exchange::SendOptions {
            memory_out,
            queue: p::bool(v, "queue").unwrap_or(false),
            browser: target,
            agent: p::str(v, "agent").map(str::to_string),
        },
    )?;
    Ok(json!({"chat": chat}))
}

/// The things pointed at, checked as they're given.
fn context_of(v: &Value) -> Result<Vec<ContextItem>, CmdError> {
    let items = v.as_array().ok_or_else(|| CmdError::Params("`context` must be a list".into()))?;
    if items.len() > ITEMS_MOST {
        return Err(CmdError::Params(format!("at most {ITEMS_MOST} things can be pointed at")));
    }
    items
        .iter()
        .map(|i| {
            let item: ContextItem =
                serde_json::from_value(i.clone()).map_err(|_| CmdError::Params("each thing pointed at is a message, a quote or a folder".into()))?;
            if let ContextItem::Quote { text, .. } = &item
                && (text.trim().is_empty() || text.len() > QUOTE_MOST)
            {
                return Err(CmdError::Params("a quote's `text` is what was selected, at most 64 KB".into()));
            }
            Ok(item)
        })
        .collect()
}

fn chosen_browser(s: &Session, v: &Value) -> Result<Option<mailcraft_model::job::BrowserTarget>, CmdError> {
    v.get("browserRoute")
        .map(|value| {
            let route = value.as_str().and_then(|s| s.parse().ok()).ok_or_else(|| CmdError::Params("give a configured browser route".into()))?;
            if !s.prefs.ai.script_browser_on || !s.prefs.ai.browser_available(&route) {
                return Err(CmdError::Disabled("The selected browser is unavailable. Check AI settings or choose another browser.".into()));
            }
            Ok(route)
        })
        .transpose()
}
