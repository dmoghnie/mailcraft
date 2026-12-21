//! What AI agents read here (issue #255): the accounts and their folders, a folder's mail, a
//! search of it, one message, its conversation and its files (`files.rs`), the calendar, the tasks and the people, everything with one
//! person (issue #178), and the open loops (`loops/agents.rs`), each a tool of MailCraft's MCP server. Nothing of it changes anything:
//! no message is marked read, the window's folder, search and reading pane stay as they are,
//! and nothing is asked of a server. Changes go through the commands, which the window asks the
//! user about first.
//!
//! Dates go out twice: as Unix seconds (`date`, `start`…), and as the user reads them, in their
//! time zone (`when`).

use serde_json::{Value, json};

use crate::Session;
use crate::allowing::reach::hidden_in;

mod arrivals;
mod files;
mod reading;

/// The most messages one answer lists.
pub const MESSAGES_MAX: usize = 200;
/// The most characters of a message's text one answer holds.
pub const TEXT_MAX: usize = 100_000;
/// The longest a span of days asked for the calendar may be.
const DAYS_MAX: i64 = 366;

/// The most people one answer lists.
const PEOPLE_MAX: usize = 50;

/// Commands an agent never runs, even let to ask, nor has run without asking: adding or changing
/// an MCP server, or turning one on, starts a program on the person's computer, and signing in
/// to one uses their own account; a backup copies every account's mail into a folder, so where
/// and when one is made, and the password it's locked with, are the person's alone, and a restore replaces
/// everything MailCraft keeps at the next start; deleting a folder a restore set aside loses what
/// MailCraft kept before it for good. Saying MailCraft is left alone
/// (`dataFile.idle`) begins the schedule's backup, so only the window says it, from what the
/// person does. What MailCraft's own AI may do without asking (Always allow) is the person's
/// to say alone, too (and so are files moved in Chrome unasked): an agent, a script or the
/// assistant granting it would ask no one; and so is
/// deciding from the review inbox, many proposals at once.
pub const PERSON_ONLY: [&str; 26] = [
    "mcpServer.save",
    "mcpServer.turn",
    "mcpServer.signIn",
    "backup.now",
    "backup.stop",
    "backup.schedule",
    "backup.lock",
    "backup.restore",
    "backup.cancelRestore",
    "backup.deleteSetAside",
    "dataFile.idle",
    "assistant.allow",
    "assistant.allowPause",
    "ai.chromeDownloads",
    "ai.chromeUploads",
    "ai.chromeForms",
    "loop.approve",
    "loop.approveStart",
    "loop.decline",
    "loop.reopen",
    "loop.resume",
    "options.agentSendHold",
    "options.agentSendingPaused",
    "options.commitments",
    "review.decide",
    "assistant.mcpAnswer",
];

/// Why an agent can't run one of [`PERSON_ONLY`]: an MCP server's, a backup's, and saying
/// MailCraft is left alone.
const PERSON_ONLY_SAID: &str = "Only the person using MailCraft adds an MCP server, turns one on or signs in to one (AI settings): it starts a program on their computer, or uses their own account";
const BACKUP_PERSON_ONLY_SAID: &str =
    "Only the person using MailCraft backs up its data folder (File › Options › Data files): a backup copies every account's mail into a folder";
const ALWAYS_PERSON_ONLY_SAID: &str =
    "Only the person using MailCraft says what its AI may do without asking (AI settings): nothing else may grant it";
/// Why an agent can't turn on reading an account's mail for commitments: it sends that mail to
/// a model, which only the person allows.
const COMMITMENTS_PERSON_ONLY_SAID: &str = "Only the person using MailCraft says whose mail its AI reads for commitments (AI settings)";
/// Why an agent can't approve or decline what MailCraft's AI sends, reopen a loop or resume one the
/// person paused (each wakes it, and a paused loop sends nothing without asking) or change how
/// it sends: an agent mustn't approve its own messages, nor lift the person's stops.
const LOOPS_PERSON_ONLY_SAID: &str =
    "Only the person using MailCraft approves what its AI sends in an open loop, reopens or resumes one, and says how it sends (AI settings)";
/// Why an agent can't decide what MailCraft's AI proposed from the review inbox: many at once,
/// from chats, automations and loops alike, is the person's to do.
const REVIEW_PERSON_ONLY_SAID: &str =
    "Only the person using MailCraft approves or declines what its AI proposed from the review inbox (Waiting for you)";
const IDLE_PERSON_ONLY_SAID: &str =
    "Only MailCraft's window says when the person has left it alone: the data folder's scheduled backup and data files' compacting begin then";
/// Why an agent can't run a memory command: what MailCraft's own AI remembers holds facts from
/// accounts whose mail may go to no model, or to local ones alone, so outside agents neither
/// read it nor change it (the owner's choice, for now).
const MEMORY_PERSON_ONLY_SAID: &str =
    "What MailCraft's AI remembers is the person's to see and change (AI settings › Memory): outside AI agents don't read it";
/// Why an agent can't fill in a form an MCP server asked the person to: it asks them, for what
/// only they know or agree to.
const FORM_PERSON_ONLY_SAID: &str = "Only the person using MailCraft fills in a form an MCP server asks them to";

pub mod always;

pub use crate::agent_catalog::{AGENT_TOOLS, AgentTool, DEAL_CHANGES, DEAL_READS, SCRIPT_STORE, TASK_CHANGES, TASK_HOLDS, TASK_READS};

/// The tools' definitions as MCP lists them (`name`, `title`, `description`, `inputSchema`, read
/// only).
pub fn agent_tool_list() -> Vec<Value> {
    AGENT_TOOLS
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "title": t.title,
                "description": t.description,
                "inputSchema": (t.schema)(),
                "annotations": {"title": t.title, "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
            })
        })
        .collect()
}

/// A number argument within `0..=most`, else `default`.
fn count(args: &Value, name: &str, default: usize, most: usize) -> usize {
    args.get(name).and_then(Value::as_u64).map_or(default, |n| usize::try_from(n).unwrap_or(most).min(most))
}

/// The folder of `folders` at `path`.
fn by_path<'a>(folders: &'a [mailcraft_model::Folder], path: &str) -> Option<&'a mailcraft_model::Folder> {
    folders.iter().find(|f| f.path == path)
}

fn text<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// `text`'s first `most` characters, and `[…]` after them when it went on.
fn cut_text(text: &str, most: usize) -> String {
    let mut cut: String = text.chars().take(most).collect();
    if text.chars().nth(most).is_some() {
        cut.push_str("\n[…]");
    }
    cut
}

/// The longest cursor read: longer is junk.
const CURSOR_LONGEST: usize = 64;
/// How many of each list `open_loops` gives a page.
const LOOPS_PAGE: usize = 100;

/// Where tool `tool`'s answer starts, as the `cursor` it gave as `nextCursor` says (its own
/// cursor alone: one of another tool's, or made up, is refused), else 0: an offset, or a page's
/// number, as the tool counts.
fn page_at(tool: &str, args: &Value) -> Result<usize, String> {
    let Some(cursor) = args.get("cursor").filter(|c| !c.is_null()) else { return Ok(0) };
    let refused = || format!("cursor: give back a nextCursor {tool} answered");
    let cursor = cursor.as_str().filter(|c| c.len() <= CURSOR_LONGEST).ok_or_else(refused)?;
    match cursor.split_once(':') {
        Some((named, at)) if named == tool => at.parse().map_err(|_| refused()),
        _ => Err(refused()),
    }
}

/// The cursor of tool `tool`'s answer starting `at`.
fn cursor_at(tool: &str, at: usize) -> String {
    format!("{tool}:{at}")
}

/// Leave page `page` of the list at `pointer` in `v`, `size` to a page: whether it went on.
fn page_of(v: &mut Value, pointer: &str, page: usize, size: usize) -> bool {
    let Some(Value::Array(items)) = v.pointer_mut(pointer) else { return false };
    let start = page.saturating_mul(size);
    let more = items.len() > start.saturating_add(size);
    *items = std::mem::take(items).into_iter().skip(start).take(size).collect();
    more
}

impl Session {
    /// Whether agents may ask to run the command `id` at all (the window asks the user about
    /// each, unless the user always allows it): one there is, not one of the agents' own
    /// settings, which only the user changes, nor one of [`PERSON_ONLY`]. Its label, to ask
    /// about it by.
    pub fn agent_command(&self, id: &str) -> Result<&'static str, String> {
        let registry = self.registry();
        let label = registry.get(id).map(|spec| spec.label).ok_or_else(|| format!("no command `{id}` (list_commands has them)"))?;
        if id == "ai.log" && !self.agents_kept().is_empty() {
            return Err("the AI activity record can include accounts kept from agents".into());
        }
        // Changing them shows them all too, as they're left.
        if matches!(id, "ai.instructions" | "ai.setInstructions") && !self.agents_kept().is_empty() {
            return Err("the standing instructions can include those of accounts kept from agents".into());
        }
        // Each lists the loops or the commitments of every account, a kept one's too: the
        // open_loops tool reads those of the others.
        if matches!(id, "commitment.list" | "loops.open" | "loop.list") && !self.agents_kept().is_empty() {
            return Err("the open loops and commitments can include those of accounts kept from agents: the open_loops tool reads the others".into());
        }
        if id == "assistant.browserPane" {
            return Err("the browser pane controls are for the person using MailCraft".into());
        }
        if id.starts_with("options.agents") {
            return Err("agents' own settings are the user's to change, in File › Options".into());
        }
        // The writing style is kept in memory, with the accounts whose sent mail it was learned
        // from (one may be kept from agents): reading or changing it is memory's too.
        if id.starts_with("memory.") || matches!(id, "ai.memory" | "ai.style" | "ai.setStyle" | "ai.learnStyle") {
            return Err(MEMORY_PERSON_ONLY_SAID.into());
        }
        if PERSON_ONLY.contains(&id) {
            let said = match id {
                "dataFile.idle" => IDLE_PERSON_ONLY_SAID,
                "options.commitments" => COMMITMENTS_PERSON_ONLY_SAID,
                "assistant.allow" | "assistant.allowPause" | "ai.chromeDownloads" | "ai.chromeUploads" | "ai.chromeForms" => ALWAYS_PERSON_ONLY_SAID,
                "review.decide" => REVIEW_PERSON_ONLY_SAID,
                "assistant.mcpAnswer" => FORM_PERSON_ONLY_SAID,
                "loop.approve"
                | "loop.approveStart"
                | "loop.decline"
                | "loop.reopen"
                | "loop.resume"
                | "options.agentSendHold"
                | "options.agentSendingPaused" => LOOPS_PERSON_ONLY_SAID,
                _ if id.starts_with("backup.") => BACKUP_PERSON_ONLY_SAID,
                _ => PERSON_ONLY_SAID,
            };
            return Err(said.into());
        }
        Ok(label)
    }

    /// Whether an agent may ask to run the command `id` with `params` now: commands let in
    /// (File › Options › AI agents), [`Session::agent_command`]'s, and nothing of an account kept
    /// from agents named in its params. Its label, to ask about it by.
    pub fn agent_may_run(&self, id: &str, params: &Value) -> Result<&'static str, String> {
        if !self.prefs.agents_run {
            return Err(
                "MailCraft lets AI agents read only: the user lets them ask to run commands in File › Options › AI agents › Let AI agents ask to run commands"
                    .into(),
            );
        }
        let label = self.agent_command(id)?;
        // Approving with Always allow makes a rule: the person's alone, as `assistant.allow` is.
        if id == "assistant.decide" && params.get("always").and_then(Value::as_bool) == Some(true) {
            return Err(ALWAYS_PERSON_ONLY_SAID.into());
        }
        // Approving a loop's message, or a proposed loop, one by one is `loop.approve`'s and
        // `loop.approveStart`'s, the person's alone: not through the command for every proposal.
        if id == "assistant.decide"
            && let Some(why) = self.agent_decides_loop_send(params)
        {
            return Err(why);
        }
        if (id == "rules.serverSave" && self.server_save_sends_more(params)) || (id == "rules.serverSwitch" && self.server_switch_sends_more(params))
        {
            return Err(crate::session::server_rules::FORWARD_PERSON_ONLY.into());
        }
        if let Some(a) = hidden_in(&self.agents_kept(), params, 0) {
            return Err(format!("the account `{a}` is kept from AI agents"));
        }
        // A loop or a commitment of such an account, named by its id, is as if there were none.
        if let Some(why) = self.agent_names_hidden(id, params) {
            return Err(why);
        }
        Ok(label)
    }

    /// Why an outside agent can't have `assistant.decide` approve with `params`: the call it
    /// names sends a loop's message or starts a proposed loop ([`mailcraft_model::loops::APPROVED_ALONE`]), which
    /// only the person approves, on its card; or the chat isn't read yet to tell. None when it
    /// declines, approves all (the loops' are left out of that), or names another proposal.
    fn agent_decides_loop_send(&self, params: &Value) -> Option<String> {
        let named = |k: &str| params.get(k).and_then(Value::as_str).map(str::trim);
        if params.get("approve").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let (Some(chat), Some(call)) = (named("chat"), named("call")) else { return None };
        let Some(c) = self.ai.assistant.chat(chat) else {
            return Some("that chat isn't read yet: assistant.chat reads it, then ask again".into());
        };
        let alone = |tool: &str| mailcraft_model::loops::APPROVED_ALONE.contains(&tool);
        c.runs.iter().any(|r| r.call == call && alone(&r.tool)).then(|| LOOPS_PERSON_ONLY_SAID.to_string())
    }

    /// Whether MailCraft's own AI may be offered command `id` with `params` (design C): one Undo
    /// puts back, not on the window's selection nor a setting
    /// ([`crate::allowing::reach::unreachable_why`]), that doesn't ask with these params, and that
    /// an agent may ask to run at all ([`Session::agent_command`]). Its label, or why not.
    pub fn assistant_exposed(&self, id: &str, params: &Value) -> Result<&'static str, String> {
        let registry = self.registry();
        let spec = registry.get(id).ok_or_else(|| format!("no command `{id}`"))?;
        if let Some(why) = crate::allowing::reach::unreachable_why(spec) {
            return Err(format!("{id} isn't for MailCraft's AI: {why}"));
        }
        if spec.asks.is_some_and(|asks| asks(self, params)) {
            return Err(format!("{id} is always asked with these params"));
        }
        self.agent_command(id)
    }

    /// Whether agents read the account `id`: not one the person kept from them, nor one the
    /// organisation keeps ([`Session::agents_kept`]).
    pub fn agent_sees(&self, id: &str) -> bool {
        !self.prefs.agents_hidden.iter().any(|a| a == id) && !self.org_keeps_from_agents(id)
    }

    /// Run the agents' tool `tool` with `args`: what it read, or why it couldn't. An account kept
    /// from agents is left out of all of it, as if it weren't there.
    pub fn agent_read(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        match tool {
            "list_accounts" => {
                let mut v = self.run("account.list", &json!({})).map_err(|e| e.to_string())?;
                if let Value::Array(list) = &mut v {
                    list.retain(|a| a["account"].as_str().is_some_and(|id| self.agent_sees(id)));
                }
                Ok(json!({"accounts": v}))
            }
            "list_messages" => self.agent_messages(args),
            "search_mail" => self.agent_search(args, false),
            "read_message" => self.agent_message(args),
            "list_events" => self.agent_events(args),
            "list_tasks" => self.agent_tasks(args),
            "find_people" => {
                let q = text(args, "query").ok_or("say whom to look for")?;
                let limit = count(args, "limit", 10, PEOPLE_MAX);
                // Nothing asked of a directory's server. With an account kept from agents, those
                // only it knows of (its mail, its address book) aren't told of, nor its
                // organisation's directory: the most asked for, then those the others know.
                let kept = !self.agents_kept().is_empty();
                let mut people = self.suggest_contacts_here(q, if kept { PEOPLE_MAX } else { limit }, !kept);
                if kept {
                    let known = self.agent_known_people();
                    people.retain(|c| known.contains(&c.address.email.trim().to_lowercase()));
                    people.truncate(limit);
                }
                Ok(json!({"people": people.iter().map(|c| json!({"name": c.address.name, "email": c.address.email})).collect::<Vec<_>>()}))
            }
            "everything_with" => self.agent_person(args),
            "open_loops" => {
                let page = page_at(tool, args)?;
                let mut v = self.agent_loops(args)?;
                // One loop asked for is given whole; the lists a page at a time.
                if v.get("loop").is_none() {
                    // Every list is paged, whichever goes on.
                    let more: Vec<bool> = ["/loops", "/waitingOn", "/commitments/mine", "/commitments/theirs"]
                        .iter()
                        .map(|list| page_of(&mut v, list, page, LOOPS_PAGE))
                        .collect();
                    if more.contains(&true) {
                        v["nextCursor"] = json!(cursor_at(tool, page.saturating_add(1)));
                    }
                }
                Ok(v)
            }
            "read_thread" => self.agent_thread(args),
            "read_attachment" => self.agent_attachment(args),
            // What came into an Inbox: read by `mailcraft-cli mcp` for its arrival tools, not a
            // tool of its own.
            "mail_arrivals" => self.agent_arrivals(args, true),
            other => Err(format!("no tool `{other}`")),
        }
    }

    /// [`Session::agent_read`] in a session opened for this one call, with MailCraft closed
    /// (`mailcraft-cli mcp`): a search reads each account's whole search index, which the window
    /// keeps, rather than the text of the newest thousand messages, and says when an index was
    /// missing or out of date. Nothing here waits on a window's thread.
    pub fn agent_read_here(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        // No feed of new mail runs here: only what the Inboxes hold since a time.
        if tool == "mail_arrivals" {
            return self.agent_arrivals(args, false);
        }
        if tool != "search_mail" {
            return self.agent_read(tool, args);
        }
        // An index is a file like any other: one a search can't get through is left for the
        // messages' text, as the window's search leaves it.
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.agent_search(args, true))) {
            Ok(found) => found,
            Err(_) => {
                log::error!("an agent's search stopped: a search index couldn't be searched");
                crate::PANICS_CAUGHT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut v = self.agent_search(args, false)?;
                v["note"] = json!(
                    "The search index couldn't be searched: the newest messages' text was searched instead (textsNotRead says how many weren't)."
                );
                Ok(v)
            }
        }
    }
}

#[cfg(test)]
mod tests;
