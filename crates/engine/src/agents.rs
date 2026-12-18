//! What AI agents read here (issue #255): the accounts and their folders, a folder's mail, a
//! search of it, one message, the calendar, the tasks and the people, everything with one
//! person (issue #178), and the open loops (`loops/agents.rs`), each a tool of MailCraft's MCP server. Nothing of it changes anything:
//! no message is marked read, the window's folder, search and reading pane stay as they are,
//! and nothing is asked of a server. Changes go through the commands, which the window asks the
//! user about first.
//!
//! Dates go out twice: as Unix seconds (`date`, `start`…), and as the user reads them, in their
//! time zone (`when`).

use mailcraft_model::summary::{MessageKey, Summary};
use serde_json::{Value, json};

use crate::Session;
use crate::allowing::reach::hidden_in;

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
/// to say alone, too: an agent, a script or the assistant granting it would ask no one; and so is
/// deciding from the review inbox, many proposals at once.
pub const PERSON_ONLY: [&str; 23] = [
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
                "assistant.allow" | "assistant.allowPause" => ALWAYS_PERSON_ONLY_SAID,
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
                Ok(v)
            }
            "list_messages" => self.agent_messages(args),
            "search_mail" => self.agent_search(args, false),
            "read_message" => self.agent_message(args),
            "list_events" => self.agent_events(args),
            "list_tasks" => Ok(self.agent_tasks(args)),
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
                Ok(json!(people.iter().map(|c| json!({"name": c.address.name, "email": c.address.email})).collect::<Vec<_>>()))
            }
            "everything_with" => self.agent_person(args),
            "open_loops" => self.agent_loops(args),
            other => Err(format!("no tool `{other}`")),
        }
    }

    /// [`Session::agent_read`] in a session opened for this one call, with MailCraft closed
    /// (`mailcraft-cli mcp`): a search reads each account's whole search index, which the window
    /// keeps, rather than the text of the newest thousand messages, and says when an index was
    /// missing or out of date. Nothing here waits on a window's thread.
    pub fn agent_read_here(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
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

    /// A message's summary as agents read it.
    pub(crate) fn agent_summary(&self, m: &Summary) -> Value {
        let folder = self.account(&m.key.account).and_then(|a| by_path(&a.folders, &m.key.folder)).map(|f| f.display_name()).unwrap_or_default();
        json!({
            "key": m.key.to_id(),
            "account": m.key.account,
            "folder": m.key.folder,
            "folderName": folder,
            "date": m.date,
            "when": mailcraft_model::dates::full_time(m.date, &self.clock),
            "from": m.from.to_string(),
            "to": mailcraft_model::addr::format_list(&m.to),
            "cc": mailcraft_model::addr::format_list(&m.cc),
            "subject": m.subject,
            "preview": m.preview,
            "unread": !m.flags.seen,
            "flagged": m.flags.flagged,
            "attachments": m.has_attachments,
        })
    }

    /// The addresses the accounts agents read know of, lower-case: their address books', and
    /// their Inbox's and Sent Items' (senders and recipients), as far as those are on this
    /// computer. Every folder of every account would be too much to load for one look-up.
    fn agent_known_people(&mut self) -> std::collections::HashSet<String> {
        let mut known = std::collections::HashSet::new();
        for (a, p) in &self.pim {
            if self.agent_sees(a) {
                known.extend(p.cards.iter().flat_map(|c| c.card.emails.iter().map(|e| e.value.trim().to_lowercase())));
            }
        }
        let folders: Vec<(String, String)> = self
            .accounts
            .iter()
            .filter(|a| self.agent_sees(&a.config.id))
            .flat_map(|a| {
                [mailcraft_model::FolderRole::Inbox, mailcraft_model::FolderRole::Sent]
                    .into_iter()
                    .filter_map(|role| a.folder(role).map(|f| (a.config.id.clone(), f.path.clone())))
            })
            .collect();
        for (a, f) in folders {
            for m in &self.folder_state(&a, &f).messages {
                known.extend(std::iter::once(&m.from).chain(&m.to).chain(&m.cc).map(|x| x.email.trim().to_lowercase()));
            }
        }
        known
    }

    /// The account `id` names, when agents read it; else as if there were none.
    fn agent_account(&self, id: &str) -> Result<&crate::AccountState, String> {
        self.account(id).filter(|_| self.agent_sees(id)).ok_or_else(|| format!("no account `{id}`"))
    }

    fn agent_messages(&mut self, args: &Value) -> Result<Value, String> {
        let account = match text(args, "account") {
            Some(a) => self.agent_account(a)?,
            None => self.accounts.iter().find(|a| self.agent_sees(&a.config.id)).ok_or("no accounts yet")?,
        };
        let id = account.config.id.clone();
        let folder = match text(args, "folder") {
            Some(f) => by_path(&account.folders, f).map(|f| f.path.clone()).ok_or_else(|| format!("no folder `{f}` in {id}"))?,
            None => account.folder(mailcraft_model::FolderRole::Inbox).map(|f| f.path.clone()).ok_or("the account has no Inbox")?,
        };
        let (limit, offset) = (count(args, "limit", 50, MESSAGES_MAX), count(args, "offset", 0, usize::MAX));
        let mut list: Vec<mailcraft_model::summary::SharedSummary> =
            self.folder_state(&id, &folder).messages.iter().filter(|m| !m.flags.deleted).cloned().collect();
        list.sort_by_key(|m| std::cmp::Reverse(m.date));
        let total = list.len();
        let messages: Vec<Value> = list.iter().skip(offset).take(limit).map(|m| self.agent_summary(m)).collect();
        Ok(json!({"account": id, "folder": folder, "total": total, "messages": messages}))
    }

    fn agent_message(&mut self, args: &Value) -> Result<Value, String> {
        let id = text(args, "key").ok_or("say which message (its key)")?;
        let key = MessageKey::from_id(id).ok_or_else(|| format!("`{id}` isn't a message's key"))?;
        if !self.agent_sees(&key.account) {
            return Err(format!("no message `{id}`"));
        }
        let summary = self.folder_state(&key.account, &key.folder).messages.iter().find(|m| m.key == key).cloned();
        let Some(raw) = self.body_raw(&key) else {
            let s = summary.ok_or_else(|| format!("no message `{id}`"))?;
            let mut v = self.agent_summary(&s);
            v["downloaded"] = json!(false);
            return Ok(v);
        };
        let m = mailcraft_mime::parse(&raw).ok_or("the message couldn't be read")?;
        let mut body: String = m.text.chars().take(TEXT_MAX).collect();
        if m.text.chars().nth(TEXT_MAX).is_some() {
            body.push_str("\n[…]");
        }
        Ok(json!({
            "key": key.to_id(),
            "downloaded": true,
            "from": m.from.to_string(),
            "to": mailcraft_model::addr::format_list(&m.to),
            "cc": mailcraft_model::addr::format_list(&m.cc),
            "date": m.date,
            "when": mailcraft_model::dates::full_time(m.date, &self.clock),
            "subject": m.subject,
            "text": body,
            "attachments": m.attachments.iter().map(|a| json!({"index": a.index, "name": a.name, "mime": a.mime, "size": a.size})).collect::<Vec<_>>(),
            "unread": summary.is_some_and(|s| !s.flags.seen),
        }))
    }

    fn agent_events(&mut self, args: &Value) -> Result<Value, String> {
        let day = |name: &str| -> Result<Option<i64>, String> {
            text(args, name)
                .map(|d| mailcraft_model::dates::read_day(d, self.clock.style.order).ok_or_else(|| format!("{name}: `{d}` isn't a day (YYYY-MM-DD)")))
                .transpose()
        };
        let today = self.clock.local_day(self.clock.now);
        let first = day("from")?.unwrap_or(today);
        let last = day("to")?.unwrap_or_else(|| first.saturating_add(6));
        if last < first || last.saturating_sub(first) >= DAYS_MAX {
            return Err("from one day to another, a year at most".into());
        }
        let (from, to) = (self.local_midnight(first), self.local_midnight(last.saturating_add(1)));
        let mine = self.my_addresses();
        let events: Vec<Value> = self
            .agenda(from, to)
            .into_iter()
            .filter(|i| !i.task && self.agent_sees(&i.account))
            .take(1000)
            .map(|i| {
                let stored = self.pim.get(&i.account).and_then(|p| {
                    p.events
                        .iter()
                        .find(|e| e.event.uid == i.uid && e.event.recurrence_id == Some(i.occurrence))
                        .or_else(|| p.events.iter().find(|e| e.event.uid == i.uid && e.event.recurrence_id.is_none()))
                });
                let calendar = self.pim.get(&i.account).and_then(|p| p.calendars.iter().find(|c| c.id == i.calendar)).map(|c| c.name.clone());
                let mut v = json!({
                    "uid": i.uid,
                    "account": i.account,
                    "calendar": calendar.unwrap_or_else(|| i.calendar.clone()),
                    "calendarId": i.calendar,
                    "title": i.summary,
                    "location": i.location,
                    "start": i.start,
                    "end": i.end,
                    "when": mailcraft_model::dates::full_time(i.start, &self.clock),
                    "allDay": i.all_day,
                    "recurring": i.recurring,
                    "occurrence": i.occurrence,
                    "status": i.status,
                    "showAs": format!("{:?}", i.show_as),
                    "busyOnly": i.busy_only,
                });
                if let Some(e) = stored.map(|s| &s.event).filter(|_| !i.busy_only) {
                    v["organizer"] = json!(e.organizer.as_ref().map(|o| o.email.clone()));
                    v["guests"] =
                        json!(e.attendees.iter().map(|a| json!({"email": a.email, "name": a.name, "answer": a.partstat})).collect::<Vec<_>>());
                    v["yourAnswer"] =
                        json!(e.attendees.iter().find(|a| mine.iter().any(|m| m.eq_ignore_ascii_case(&a.email))).map(|a| a.partstat.clone()));
                    v["notes"] = json!(e.description.chars().take(4000).collect::<String>());
                }
                v
            })
            .collect();
        Ok(json!({"from": from, "to": to, "events": events}))
    }

    fn agent_tasks(&self, args: &Value) -> Value {
        let done = args.get("done").and_then(Value::as_bool).unwrap_or(false);
        let tasks: Vec<Value> = self
            .tasks(text(args, "query").unwrap_or(""))
            .into_iter()
            .filter(|t| (done || !t.task.is_done()) && self.agent_sees(t.account))
            .take(500)
            .map(|t| {
                json!({
                    "uid": t.task.uid,
                    "account": t.account,
                    "list": t.list,
                    "title": t.task.title,
                    "due": t.task.due,
                    "done": t.task.is_done(),
                    "notes": t.task.notes.chars().take(4000).collect::<String>(),
                })
            })
            .collect();
        json!(tasks)
    }

    /// `search_mail`: `indexed`, each account's search index read whole
    /// ([`Session::agent_read_here`]).
    fn agent_search(&mut self, args: &Value, indexed: bool) -> Result<Value, String> {
        let query = text(args, "query").ok_or("say what to search for")?;
        let folders: Vec<(String, String)> = match (text(args, "account"), text(args, "folder")) {
            (Some(a), Some(f)) => {
                let account = self.agent_account(a)?;
                let folder = by_path(&account.folders, f).ok_or_else(|| format!("no folder `{f}` in {a}"))?;
                vec![(a.to_string(), folder.path.clone())]
            }
            (Some(a), None) => {
                let account = self.agent_account(a)?;
                account.folders.iter().filter(|f| f.selectable).map(|f| (a.to_string(), f.path.clone())).collect()
            }
            (None, Some(_)) => return Err("say the folder's account too".into()),
            (None, None) => {
                let mut all = self.scope_folders(crate::SearchScope::All);
                all.retain(|(a, _)| self.agent_sees(a));
                all
            }
        };
        let (found, index) = if indexed {
            let (found, used) = self.agent_search_indexed(query, &folders);
            (found, Some(used))
        } else {
            (self.agent_search_in(query, &folders), None)
        };
        let limit = count(args, "limit", 50, MESSAGES_MAX);
        let messages: Vec<Value> = found.hits.iter().take(limit).map(|m| self.agent_summary(m)).collect();
        let mut v = json!({
            "query": query,
            "found": found.hits.len(),
            "messages": messages,
            "textsRead": found.texts_read,
            "textsNotRead": found.texts_left,
        });
        if let Some(used) = index {
            v["searchIndex"] = json!({"read": true, "accountsWithout": used.without, "notIndexed": used.not_indexed});
            if let Some(note) = used.note() {
                v["note"] = json!(note);
            }
        }
        Ok(v)
    }

    fn agent_person(&mut self, args: &Value) -> Result<Value, String> {
        let email = text(args, "email").ok_or("say whose (their address)")?;
        if !mailcraft_model::addr::is_valid_email(email) {
            return Err(format!("`{email}` isn't an address"));
        }
        // From the accounts agents read alone, before any limit or a message met twice is left out.
        let kept = self.agents_kept();
        let all = self.person_activity_in(email, &|a| !kept.iter().any(|k| k == a));
        let p = match text(args, "query") {
            Some(q) => self.person_searched(&all, q),
            None => all,
        };
        let threads: Vec<Value> = p
            .threads
            .iter()
            .take(100)
            .map(|t| json!({"subject": t.subject, "latest": t.latest, "messages": t.messages.iter().take(50).map(|m| self.agent_summary(m)).collect::<Vec<_>>()}))
            .collect();
        Ok(json!({
            "email": email,
            "messages": p.message_count(),
            "conversations": threads,
            "files": p.files.iter().take(200).map(|f| json!({"name": f.name, "size": f.size, "key": f.key.to_id(), "index": f.index, "date": f.date, "fromThem": f.from_them})).collect::<Vec<_>>(),
            "links": p.links.iter().take(200).map(|l| json!({"url": l.url, "key": l.key.to_id(), "date": l.date})).collect::<Vec<_>>(),
            "meetings": p.meetings.iter().take(200).map(|m| json!({"uid": m.uid, "title": m.summary, "start": m.start, "theirs": m.theirs})).collect::<Vec<_>>(),
            "people": p.people.iter().take(100).map(|x| json!({"name": x.name, "email": x.email})).collect::<Vec<_>>(),
        }))
    }
}
