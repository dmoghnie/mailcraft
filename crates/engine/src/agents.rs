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
use crate::cmd::asking::AgentRule;

mod arrivals;
mod binding;
mod files;
mod params;
mod place;
mod reading;
mod sealed;
pub use params::agents_params;
pub use place::AgentsTurn;

/// The most messages one answer lists.
pub const MESSAGES_MAX: usize = 200;
/// The most characters of a message's text one answer holds.
pub const TEXT_MAX: usize = 100_000;
/// The longest a span of days asked for the calendar may be.
const DAYS_MAX: i64 = 366;

/// The most people one answer lists.
const PEOPLE_MAX: usize = 50;

/// The params that name a file or folder on this computer, in any command: none an AI agent's
/// command names may be in MailCraft's own data, a data file open, or off this computer's drives
/// ([`Session::agent_paths_ok`]); and each command that takes one asks every time
/// (`tests/agents/paths.rs` finds them in the commands' params).
pub const PATH_PARAMS: [&str; 5] = ["path", "dir", "paths", "pst", "photo"];

/// Those that do in one command alone (elsewhere the name means something else: `view.toolbar`'s
/// `module` is a part of the window).
pub const PATH_PARAMS_OF: [(&str, &str); 1] = [("security.findKeys", "module")];

/// Commands agents can't run at all, not even asking: what the user vouches for by their own
/// look (a key's fingerprint compared with its owner's, GHSA-h8qq-2hj9-h9vg), keeping the key a
/// message brings for its sender (found in review: one Allow away), and importing someone's key
/// from a file, kept as the user's own choice, trusted (found in the sixth review: an agent
/// saved a key from mail to a file, then imported it), or their own secret key, whose
/// signatures are trusted as theirs (found in the seventh: one mailed to them, made out to
/// them), or importing an S/MIME certificate of their own or choosing one found (found in the
/// eighth review: a .p12 whose chain ends in an authority of its own made that authority
/// trusted for every sender's seal). Nor does a keyboard shortcut run one (`keymap.json`).
pub const USERS_ONLY: [&str; 6] = ["pgp.confirmKnown", "pgp.import", "pgp.importAttached", "pgp.importPublic", "security.import", "security.useKey"];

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
/// deciding from the review inbox, many proposals at once. So is which folders it may save files
/// into, and whether it asks first (fork issue 212); removing one only narrows that, so an agent may
/// ask to. So is having the files already in one indexed (fork issue 213): reading what an agent
/// never saved is theirs to allow. So is keeping a secret for scripts, changing where it may go, or removing it (issue #225).
/// So is making or changing one of MailCraft's own agents, granting it something, or deleting it
/// (issue #236: `agent.grant` and `agent.delete` are named before they exist, so neither can
/// arrive reachable); listing them isn't.
pub const PERSON_ONLY: [&str; 37] = [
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
    "ai.saveFolderAdd",
    "ai.saveFolderMode",
    "ai.saveFolderIndex",
    "ai.chromeForms",
    "loop.approve",
    "loop.approveStart",
    "loop.checkSend",
    "loop.decline",
    "loop.reopen",
    "loop.resume",
    "options.agentSendHold",
    "options.agentSendingPaused",
    "options.commitments",
    "review.decide",
    "assistant.mcpAnswer",
    "ai.secretSave",
    "ai.secretDelete",
    "ai.secretKeep",
    "ai.secretMove",
    "agent.save",
    "agent.grant",
    "agent.delete",
];

/// Why an agent can't run one of [`PERSON_ONLY`]: an MCP server's, a backup's, and saying
/// MailCraft is left alone.
const PERSON_ONLY_SAID: &str = "Only the person using MailCraft adds an MCP server, turns one on or signs in to one (AI settings): it starts a program on their computer, or uses their own account";
const BACKUP_PERSON_ONLY_SAID: &str =
    "Only the person using MailCraft backs up its data folder (File › Options › Data files): a backup copies every account's mail into a folder";
const ALWAYS_PERSON_ONLY_SAID: &str =
    "Only the person using MailCraft says what its AI may do without asking (AI settings): nothing else may grant it";
/// Why an agent can't grant a folder MailCraft's AI saves files into, or let it save there
/// without asking: it would write on the person's computer with no one asked.
const FOLDERS_PERSON_ONLY_SAID: &str = "Only the person using MailCraft chooses the folders its AI may save files into, whether it asks first, and whether the files already there are indexed (AI settings): nothing else may grant one";
/// Why an agent can't turn on reading an account's mail for commitments: it sends that mail to
/// a model, which only the person allows.
const COMMITMENTS_PERSON_ONLY_SAID: &str = "Only the person using MailCraft says whose mail its AI reads for commitments (AI settings)";
/// Why an agent can't approve or decline what MailCraft's AI sends, reopen a loop or resume one the
/// person paused (each wakes it, and a paused loop sends nothing without asking), say whether a
/// message whose sending isn't known went, or change how it sends: an agent mustn't approve its
/// own messages, nor lift the person's stops.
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
/// Why an agent can't add, change, remove or move a secret: a key or password is the person's
/// to give, and the hosts it may go to theirs to say (issue #225).
/// Why an agent can't make, change, grant or delete one of MailCraft's own agents: what one is
/// told and may use is the person's to say (issue #236).
const AGENT_PERSON_ONLY_SAID: &str =
    "Only the person using MailCraft makes or changes one of its agents, grants it something or deletes it (the Agents board)";
const SECRET_PERSON_ONLY_SAID: &str = "Only the person using MailCraft keeps a secret for its AI, and says where it may go (AI settings › Assistant › Secrets): a key or password is theirs to give";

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
    /// each, unless it's safe and the user always allows it): one there is, not one only the
    /// user runs ([`AgentRule::Never`]: the agents' own settings; one that loads a program, found
    /// in the sixteenth review), nor one of [`PERSON_ONLY`] or [`USERS_ONLY`]. Its label, to ask
    /// about it by.
    pub fn agent_command(&self, id: &str) -> Result<&'static str, String> {
        let registry = self.registry();
        let spec = registry.get(id).ok_or_else(|| format!("no command `{id}` (list_commands has them)"))?;
        if let AgentRule::Never(why) = spec.agents {
            return Err(why.into());
        }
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
                "ai.saveFolderAdd" | "ai.saveFolderMode" | "ai.saveFolderIndex" => FOLDERS_PERSON_ONLY_SAID,
                "review.decide" => REVIEW_PERSON_ONLY_SAID,
                "assistant.mcpAnswer" => FORM_PERSON_ONLY_SAID,
                "ai.secretSave" | "ai.secretDelete" | "ai.secretKeep" | "ai.secretMove" => SECRET_PERSON_ONLY_SAID,
                "agent.save" | "agent.grant" | "agent.delete" => AGENT_PERSON_ONLY_SAID,
                "loop.approve"
                | "loop.approveStart"
                | "loop.checkSend"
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
        if USERS_ONLY.contains(&id) {
            return Err(
                "which keys and certificates are trusted is the user's own: they compare a key's fingerprint with its owner's, and import their own"
                    .into(),
            );
        }
        Ok(spec.label)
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
        // Held for the user's own look at whom it goes to (a lookalike address, many people
        // shown each other's), a message is sent past that by the user alone (GHSA-j6hp-9m89-5m2c).
        if id == "compose.send" && params.get("checked").and_then(Value::as_bool) == Some(true) {
            return Err("`checked` is the user's own answer to the check of whom a message goes to: send without it".into());
        }
        // Approving with Always allow makes a rule: the person's alone, as `assistant.allow` is.
        if id == "assistant.decide" && params.get("always").and_then(Value::as_bool) == Some(true) {
            return Err(ALWAYS_PERSON_ONLY_SAID.into());
        }
        // Resuming one of MailCraft's own agents, or making an automation a trigger of one, lets
        // it run under what that agent is granted and always allowed: the person's alone, as
        // `agent.save` is. Pausing one only stops it.
        if (id == "agent.turn" && params.get("on").and_then(Value::as_bool) != Some(false))
            || (id == "automation.save" && params.get("agent").is_some_and(|a| !a.is_null()))
        {
            return Err(AGENT_PERSON_ONLY_SAID.into());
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
        agent_ids_ok(params)?;
        let registry = self.registry();
        if let Some(spec) = registry.get(id).filter(|c| !c.agents_always_free()) {
            params_taken(&registry, spec, params)?;
        }
        self.agent_paths_ok(id, params).map_err(|e| e.to_string())?;
        // Refused as things are: said now, not once the user has allowed it (issue #469); as the
        // agent's run would find them.
        if let Some(check) = self.registry().get(id).and_then(|c| c.checks) {
            check(&self.as_agent(), params).map_err(|e| e.to_string())?;
        }
        Ok(label)
    }

    /// Why an outside agent can't have `assistant.decide` approve with `params`: the call it
    /// names sends a loop's message or starts a proposed loop ([`mailcraft_model::loops::APPROVED_ALONE`]), which
    /// only the person approves, on its card, as they alone approve an agent it proposes to make;
    /// or the chat isn't read yet to tell. None when it declines, approves all (those are left
    /// out of that), or names another proposal.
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
        if c.runs.iter().any(|r| r.call == call && alone(&r.tool)) {
            return Some(LOOPS_PERSON_ONLY_SAID.to_string());
        }
        // An agent proposed in a chat is made by the person alone, as `agent.save` is theirs.
        c.runs.iter().any(|r| r.call == call && Session::proposes_agent(&r.tool)).then(|| AGENT_PERSON_ONLY_SAID.to_string())
    }

    /// Run an AI agent's command (allowed by the user, or let run without asking): as
    /// [`Session::run`], with what it finds and acts on by itself, naming no account, kept to
    /// the accounts agents see (found in review: a rule with no account, an event found by its
    /// uid alone, reached accounts kept from them).
    pub fn run_for_agent(&mut self, id: &str, params: &Value) -> crate::CmdResult {
        let params = &*agents_params(id, params).map_err(crate::CmdError::Params)?;
        self.agent_paths_ok(id, params)?;
        // Which messages being written are its own, as it leaves them (found in review: one
        // with the user's text in it thrown away, unasked).
        let writing = self.agents_writing_before();
        let (given, writing_in) = (writing.1, self.compose.as_ref().map(|c| c.id));
        let was = self.for_agent.replace(true);
        // Put back whatever happens: [`Session::run`] catches a panic in the command itself, not
        // in what it checks and does around it (found in the tenth review: one there left every
        // command after it, the user's own, kept to what agents see).
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.run(id, params)));
        self.for_agent.set(was);
        self.agents_see_window();
        self.note_agents_writing(writing);
        self.note_agents_place(writing_in, given);
        result.unwrap_or_else(|_| {
            log::error!("command {id} panicked");
            crate::session::PANICS_CAUGHT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Err(crate::CmdError::Failed(format!("{id} failed unexpectedly")))
        })
    }

    /// The session as an AI agent's command sees it, while what's returned is held: what the
    /// window asks about it, says it acts on, and checks first is what its run would find
    /// (found in the ninth review: an event's copy in an account kept from agents, asked about
    /// and named, while the run acted on another's, mailing its guests unasked).
    pub fn as_agent(&self) -> AsAgent<'_> {
        AsAgent { session: self, was: self.for_agent.replace(true) }
    }

    /// No file or folder an AI agent's command names (`path`, `dir`, `paths`, `pst`, `photo`)
    /// is in MailCraft's own data (found in the seventh review: an attachment saved over
    /// `keymap.json`, or the OpenPGP settings, changed what MailCraft does and whose keys it
    /// trusts). One whose place can't be told is refused too. Nor is it a data file open as an
    /// account (found in the ninth review: a `.mailcraft` kept beside its `.pst`, outside the
    /// data folder, could be written over, and the `.pst` MailCraft never writes into).
    fn agent_paths_ok(&self, id: &str, params: &Value) -> Result<(), crate::CmdError> {
        let own: Vec<std::path::PathBuf> = self.store.as_ref().map(|s| s.own_folders()).unwrap_or_default();
        let files: Vec<std::path::PathBuf> = self.open_data_files().iter().filter_map(|f| resolved(f)).collect();
        let own: Vec<std::path::PathBuf> = own.iter().filter_map(|f| resolved(f)).collect();
        let keys = PATH_PARAMS.into_iter().chain(PATH_PARAMS_OF.into_iter().filter(|(c, _)| *c == id).map(|(_, k)| k));
        let named = keys.filter_map(|k| params.get(k)).flat_map(|v| match v {
            Value::Array(list) => list.iter().filter_map(Value::as_str).collect::<Vec<_>>(),
            v => v.as_str().into_iter().collect(),
        });
        for path in named.filter(|p| !p.trim().is_empty()) {
            let given = std::path::Path::new(path.trim());
            // Only on a drive of this computer's: a share (`\\localhost\C$\…`, a drive mapped to
            // one) or a device names the data folder by another way, which no comparison of
            // names sees (found in the eighth review); and a program there loaded runs (found
            // in the sixteenth: refused only where MailCraft had a data folder).
            if !on_a_drive(given) || resolved(given).is_some_and(|p| !on_a_drive(&p)) {
                return Err(crate::CmdError::Params(format!("`{path}` isn't on a drive of this computer's, which AI agents can only use")));
            }
            if own.is_empty() && files.is_empty() {
                continue;
            }
            let at = resolved(given);
            if at.as_ref().is_none_or(|p| own.iter().any(|f| p.starts_with(f))) {
                return Err(crate::CmdError::Params(format!("`{path}` is in MailCraft's own data, which AI agents can't read or write")));
            }
            if at.is_some_and(|p| files.contains(&p)) {
                return Err(crate::CmdError::Params(format!("`{path}` is a data file MailCraft has open, which AI agents can't read or write")));
            }
        }
        Ok(())
    }

    /// The data files open as accounts: each account's own (a `.mailcraft`, wherever it's kept),
    /// and the Outlook file each was made from.
    fn open_data_files(&self) -> Vec<std::path::PathBuf> {
        let ids = self.accounts.iter().map(|a| a.config.id.as_str());
        let kept = ids.clone().filter_map(|id| self.store.as_ref().and_then(|s| s.data_file(id)));
        let sources = ids.filter_map(|id| self.data_source(id)).map(|d| std::path::PathBuf::from(&d.path));
        kept.chain(sources).filter(|p| !p.as_os_str().is_empty()).collect()
    }

    /// Whether the command running may reach `rule`: any, unless it's an AI agent's and the rule
    /// is for an account kept from agents, or names one (a folder of its, its key).
    pub fn agent_sees_rule(&self, rule: &mailcraft_model::organize::Rule) -> bool {
        !self.for_agent.get() || self.agents_see_rule(rule)
    }

    /// Whether agents see `rule`: it isn't for an account kept from them, nor names one.
    fn agents_see_rule(&self, rule: &mailcraft_model::organize::Rule) -> bool {
        rule.account.as_deref().is_none_or(|a| self.agent_sees(a))
            && hidden_in(&self.agents_kept(), &serde_json::to_value(rule).unwrap_or_default(), 0).is_none()
    }

    /// The rules an AI agent's `rules.export` writes, for the question about it.
    pub fn agent_rules_exported(&self) -> Vec<&mailcraft_model::organize::Rule> {
        self.rules.iter().filter(|r| self.agents_see_rule(r)).collect()
    }

    /// Whether the command running may reach account `id` by itself: any, unless it's an AI
    /// agent's and `id` is kept from agents.
    pub(crate) fn reaches(&self, id: &str) -> bool {
        !self.for_agent.get() || self.agent_sees(id)
    }

    /// Rules an AI agent's command makes (`new`, those not among the rules here): each for an
    /// account agents see, named, and moving mail to none kept from them. Any rule for every
    /// account is refused while one is kept from them: it would act on its mail too.
    pub(crate) fn agent_rules_ok(&self, new: &[&mailcraft_model::organize::Rule]) -> Result<(), crate::CmdError> {
        if !self.for_agent.get() || self.agents_kept().is_empty() {
            return Ok(());
        }
        for r in new {
            if r.account.is_none() {
                return Err(crate::CmdError::Params(
                    "name the account the rule is for (`account`): a rule for every account would act on one kept from AI agents too".into(),
                ));
            }
            if let Some(a) = hidden_in(&self.agents_kept(), &serde_json::to_value(r).unwrap_or_default(), 0) {
                return Err(crate::CmdError::Params(format!("the account `{a}` is kept from AI agents")));
            }
        }
        Ok(())
    }

    /// The rules `rules.import` with `params` would read from its file, for the question about
    /// it.
    pub fn agent_rules_in(&self, params: &Value) -> Result<Vec<mailcraft_model::organize::Rule>, crate::CmdError> {
        let path = params.get("path").and_then(Value::as_str).ok_or_else(|| crate::CmdError::Params("`path` is required".into()))?;
        let bytes = crate::cmd::read_capped(path, 4 << 20)?;
        Ok(self.rules_in_file(&bytes)?.0.into_iter().map(|(r, _)| r).collect())
    }

    /// What a rule command an agent asks to run acts on that could change while the user is
    /// asked, by its SHA-256: the rule `rules.delete` deletes (by its place, which another's
    /// deletion moves), the rules `rules.run` runs, those `rules.import` reads from its file, and
    /// the rules here that `rules.set`, or an import in their place, replaces (found in review: a
    /// rule the user added while asked went, never said). An agent's question is allowed for
    /// those, not others put in their place (found in review). `None` for other commands.
    pub fn agent_rules_binding(&self, command: &str, params: &Value) -> Option<String> {
        use sha2::Digest as _;
        let index = params.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok());
        // Run on the messages in the list (not the Inbox): those listed too (found in review: the
        // list shown by the time it was allowed).
        let listed = || {
            let on_list = command == "rules.run" && params.get("inbox").and_then(Value::as_bool) != Some(true);
            serde_json::json!(if on_list { self.list.iter().map(|m| m.key.to_id()).collect::<Vec<_>>() } else { Vec::new() })
        };
        // The rules here an agent's replace: those it sees (the others stay).
        let replaced =
            || serde_json::json!(self.rules.iter().filter(|r| r.account.as_deref().is_none_or(|a| self.agent_sees(a))).collect::<Vec<_>>());
        let replacing = params.get("replace").and_then(Value::as_bool) == Some(true);
        let acted_on = match (command, index) {
            ("rules.set", _) => replaced(),
            ("rules.delete", Some(i)) => serde_json::json!(self.rules.get(i)),
            ("rules.run", Some(i)) => serde_json::json!([self.rules.get(i), listed()]),
            ("rules.run", None) => serde_json::json!([&self.rules, listed()]),
            ("rules.import", _) => {
                let read = match self.agent_rules_in(params) {
                    Ok(rules) => serde_json::json!(rules),
                    Err(e) => serde_json::json!(e.to_string()),
                };
                if replacing { serde_json::json!([read, replaced()]) } else { read }
            }
            _ => return None,
        };
        let digest = sha2::Sha256::digest(serde_json::to_vec(&acted_on).unwrap_or_default());
        Some(digest.iter().map(|b| format!("{b:02x}")).collect())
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

/// Whether `path`, made absolute, is on a drive of this computer's (`C:\`, `\\?\C:\`), not a share
/// or a device; anywhere but Windows, any.
fn on_a_drive(path: &std::path::Path) -> bool {
    use std::path::{Component, Prefix};
    let Ok(whole) = std::path::absolute(path) else { return false };
    match whole.components().next() {
        Some(Component::Prefix(p)) => matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)),
        _ => true,
    }
}

/// `path` made absolute with every link resolved, as far as it is there: what's past the deepest
/// folder there is, as it's written. `None` when that can't be told (a `..` past it).
fn resolved(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let whole = std::path::absolute(path).ok()?;
    let mut there = whole.as_path();
    let mut past = Vec::new();
    loop {
        if let Ok(found) = std::fs::canonicalize(there) {
            return Some(past.iter().rev().fold(found, |p: std::path::PathBuf, part| p.join(part)));
        }
        past.push(there.file_name()?.to_os_string());
        there = there.parent()?;
    }
}

/// What names an item, an account or a place among an agent's params, each read as it's given.
const IDS: [&str; 9] = ["account", "uid", "key", "keys", "calendar", "list", "id", "folder", "parent"];

/// Each id an AI agent's command names is one as it's given: none empty, or with spaces around
/// it (found in the twelfth review: the question took `" B"` for account `B`, and named its copy
/// of an event, while the run found no such account and deleted another's, mailing its guests).
fn agent_ids_ok(params: &Value) -> Result<(), String> {
    for k in IDS {
        let values: Vec<&Value> = match params.get(k) {
            Some(Value::Array(list)) => list.iter().collect(),
            Some(v) => vec![v],
            None => Vec::new(),
        };
        for v in values {
            if let Some(t) = v.as_str()
                && (t.is_empty() || t.trim() != t)
            {
                return Err(format!("`{k}`: {t:?} isn't one: name it as it is, with no spaces around it"));
            }
        }
    }
    Ok(())
}

/// The params `doc` (a command's params, as agents are told them) names: each `"name":` or
/// `"name"?:` in it.
pub fn params_named(doc: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = doc;
    while let Some(open) = rest.find('"') {
        let after = rest.get(open + 1..).unwrap_or_default();
        let Some(close) = after.find('"') else { break };
        let name = after.get(..close).unwrap_or_default();
        let tail = after.get(close + 1..).unwrap_or_default();
        if tail.trim_start_matches('?').starts_with(':') {
            out.push(name);
        }
        rest = tail;
    }
    out
}

/// Each param an AI agent gives a command that asks first is one the command takes, as its params
/// say, or one the window names for it (the messages selected, the message open, the folder and
/// account shown): one it doesn't take is refused (found in the fourteenth review: a param of
/// 25,000 characters the command ignored pushed the server it went to past what the question's
/// JSON showed).
pub(crate) fn params_taken(registry: &crate::Registry, spec: &crate::CommandSpec, params: &Value) -> Result<(), String> {
    let mut named = params_named(spec.params);
    // Another command's, where its params say they're that one's ("…account.update's params",
    // "the fields of event.update", "as task.create"), and those that one refers to in turn.
    let mut docs = vec![spec.params];
    let mut at = 0;
    while let Some(doc) = docs.get(at).copied() {
        at += 1;
        for other in registry.all() {
            let refers = [format!("{}'s params", other.id), format!("fields of {}", other.id), format!("as {}", other.id)]
                .iter()
                .any(|r| doc.contains(r.as_str()));
            if refers && !docs.contains(&other.params) {
                docs.push(other.params);
                named.extend(params_named(other.params));
            }
        }
    }
    let bound = |k: &str| match k {
        "keys" => spec.on_selection,
        "key" => spec.on_open_message || spec.on_message_in_focus,
        "folder" => spec.on_shown_folder,
        "account" => spec.on_shown_folder || spec.on_shown_account,
        _ => false,
    };
    let Some(o) = params.as_object() else { return Ok(()) };
    match o.keys().find(|k| !named.contains(&k.as_str()) && !bound(k)) {
        Some(k) => Err(format!("`{}` isn't a param of {}: its params are {}", k.chars().take(40).collect::<String>(), spec.id, spec.params)),
        None => Ok(()),
    }
}

/// [`Session::as_agent`]'s hold: the session seen as an AI agent's command sees it until it's
/// dropped, then as before.
pub struct AsAgent<'a> {
    session: &'a Session,
    was: bool,
}

impl std::ops::Deref for AsAgent<'_> {
    type Target = Session;
    fn deref(&self) -> &Session {
        self.session
    }
}

impl Drop for AsAgent<'_> {
    fn drop(&mut self) {
        self.session.for_agent.set(self.was);
    }
}

#[cfg(test)]
mod tests;
