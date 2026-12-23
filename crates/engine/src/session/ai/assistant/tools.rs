//! The tools the assistant's model may call: what each is called, what it does, what it takes
//! (a JSON Schema), and which of them only read (run at once) or change something (proposed,
//! for the person to approve).

use mailcraft_model::{AiTool, AiToolCall, MessageKey};
use serde_json::{Value, json};

use super::commands::run_command::{self, LIST_COMMANDS, RUN_COMMAND};
use super::*;
use crate::Session;
use crate::session::ai::memory;

mod chrome;
mod contract;
mod deferred;
mod documents;
mod files;
mod loops;
mod made;
mod saving;
mod seeing;
mod web;

pub use chrome::chrome_step;
pub(super) use chrome::{CHROME_TOOLS, ChromeState, is_chrome_tool};
pub(super) use deferred::{LOAD_TOOLS, told_tools};
pub(super) use documents::Documents;
pub use documents::{
    DOC_WRITES_MOST, DOCUMENTS_MOST, DocKind, DocWrite, DocsNotKept, Document as IndexedDocument, FOLDER_FILES_MOST as DOC_FOLDER_FILES_MOST,
    FolderStatus as DocFolderStatus, TEXT_BYTES_MOST as DOC_TEXT_BYTES_MOST,
};
pub(super) use files::{READ_FILE, size_text};
pub(super) use made::MAKE_FILE;
pub(in crate::session::ai) use made::files_in;
pub use made::{CHAT_FILES_BYTES_MOST, CHAT_FILES_MOST, MadeFile};
pub(super) use saving::{SAVE_TO_FOLDER, saving_said};
pub(super) use seeing::{LOOK_AT_FILES, Seeing};
pub(super) use web::{FETCH_PAGE, WEB_SEARCH, WebState, is_web_tool, web_tools};

/// How a call went, as soon as it's made.
pub(super) enum Outcome {
    /// Read: what it gave (the text, for the model; the data, for a script), and the
    /// messages, events and people in it.
    Ran { what: Phrase, messages: Vec<String>, found: Vec<Found>, result: String, data: Value },
    /// It couldn't be done: why.
    Failed { what: Phrase, result: String },
    /// It reads a message still to download.
    Waiting { what: Phrase, key: MessageKey },
    /// A script, waiting for a message one of its calls reads; or a call to an MCP server's
    /// tool, waiting for its answer.
    Scripting { what: Phrase },
    /// A search waiting for its question's vector, search by meaning's question `id`.
    Meaning { what: Phrase, id: u64 },
    /// A change, for the person to approve.
    Proposed { what: Phrase, messages: Vec<String> },
}

/// The tools `profile` is told of: [`tools`] and `update_plan`; the business hub's, where there's one (`hub`);
/// memory's, where it's on (`memory`); the open loops' (a loop's own chat, `in_loop`, those that
/// move it on; any other, starting one); and, when it may run scripts, `run_script` (its scripts calling the MCP servers `servers`,
/// told of what else kept scripts `reach`), `check_script`, `keep_script` and the scripts `kept` that are on.
/// Each with its contract tightened ([`contract`]).
pub(super) fn tools_for(
    profile: &AiProfile,
    kept: &[script::KeptScript],
    servers: &[String],
    hub: bool,
    reach: script::Reach,
    memory: bool,
    in_loop: bool,
) -> Vec<AiTool> {
    let mut all = tools();
    if memory {
        all.extend(memory::memory_tools(true));
    }
    all.extend(if in_loop { mailcraft_model::loops::wake_tools() } else { mailcraft_model::loops::chat_tools() });
    // The model's own checklist: not a script's (it plans the reply, not a script's run).
    all.push(exchange::plan_tool());
    all.push(files::read_file_tool());
    all.push(seeing::look_at_files_tool());
    // The commands Undo puts back, proposed by id (`commands/run_command.rs`).
    all.extend(run_command::tools());
    if hub {
        if let Some(add) = all.iter_mut().find(|t| t.name == "add_task") {
            pim_changes::task_for_deal(&mut add.schema);
        }
        all.extend(pim_changes::deal_tools());
    }
    if profile.scripts {
        all.push(script::tool(kept, servers, reach));
        all.push(script::check_tool());
        all.push(script::keep_tool());
        // Saved script names cannot contain hyphens, including scripts from older installations.
        all.push(AiTool {
            name: "inspect-script".into(),
            description: "Read one saved script before editing it. Pass its revision to keep_script with the updated definition.".into(),
            schema: json!({"type":"object","properties":{"name":{"type":"string"}},"required":["name"],"additionalProperties":false}),
        });
        all.push(AiTool {
            name: "retire-script".into(),
            description: "Propose retiring a saved script after reviewing its use. Inspect the current definition first. Include its revision and observedParents from the inspection. The person approves the proposal. Retired scripts keep their source and history.".into(),
            schema: json!({"type":"object","properties":{"name":{"type":"string"},"revision":{"type":"string"},"observedParents":{"type":"array","items":{"type":"string"}}},"required":["name","revision","observedParents"],"additionalProperties":false}),
        });
        all.extend(script::kept_tools(kept));
    }
    all.into_iter().map(contract::tightened).collect()
}

/// The tools, as the model is told them.
pub(super) fn tools() -> Vec<AiTool> {
    let ids = json!({"type": "array", "items": {"type": "string"}, "description": "The messages' ids, as the tools give them", "maxItems": changes::IDS_MOST});
    let limit = json!({"type": "integer", "minimum": 1, "maximum": 50, "description": "How many to give at most (20 when not said)"});
    let id = |of: &str| json!({"type": "string", "description": format!("The {of}'s id, as the tools gave it")});
    let tool = |name: &str, description: &str, schema: Value| AiTool { name: name.into(), description: description.into(), schema };
    vec![
        tool(
            "list_folders",
            "List the accounts whose mail you may read, and their folders: each folder's path, role, and how many messages it has and how many are unread.",
            json!({"type": "object", "properties": {"account": {"type": "string", "description": "Only this account's (its id)"}}}),
        ),
        tool(
            "find_messages",
            "Find messages. Plain words are ranked: a message needn't have them all, and those with more of them, rarer ones, and ones in the subject or a name come first. Narrow it as in MailCraft's search box: from:, to:, cc:, subject:, received:, is:unread, is:flagged, has:attachment, category:, a quoted \"exact phrase\", -word to leave a word out. With no plain words, the newest first; with no query, the newest messages. Gives each message's id, date, sender, recipients, subject, folder and the start of its text.",
            json!({"type": "object", "properties": {
                "query": {"type": "string", "description": "Words, and what narrows them, e.g. `invoice march from:anna received:this year`"},
                "account": {"type": "string", "description": "Only this account's mail (its id)"},
                "folder": {"type": "string", "description": "Only this folder: its path, its name, or its role (inbox, sent, drafts, archive, junk, trash)"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50, "description": "How many to give at most, the best first (the newest first with no plain words; 20 when not said)"},
                "cursor": {"type": "string", "description": "For the next page: the cursor the last call of this search gave (\"20\"), with everything else as it was"}}}),
        ),
        tool(
            "grep_messages",
            "Look for a regular expression in the mail, as grep does: in each message's subject, sender and recipients, text and files' names, the newest first. Gives each message with lines that match, and those lines. For what words can't find: part of a word, a number or a code (INV-\\d+), spellings (colou?r), words near each other (budget.{0,40}approved).",
            json!({"type": "object", "properties": {
                "pattern": {"type": "string", "description": "A regular expression (Rust's syntax: no look-around or back-references; ^ and $ are a line's start and end), not case-sensitive unless case_sensitive"},
                "query": {"type": "string", "description": "Only the messages this search finds, as in MailCraft's search box (every word in each), e.g. `from:anna received:this year`"},
                "account": {"type": "string", "description": "Only this account's mail (its id)"},
                "folder": {"type": "string", "description": "Only this folder: its path, its name, or its role (inbox, sent, drafts, archive, junk, trash)"},
                "case_sensitive": {"type": "boolean"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50, "description": "How many messages to give at most, the newest first (20 when not said)"},
                "cursor": {"type": "string", "description": "To go on where the last grep of this pattern stopped: the cursor it gave, with everything else as it was"}}, "required": ["pattern"]}),
        ),
        tool(
            "read_message",
            "Read a message whole: who wrote it to whom and when, its text, and its files (by number: read_file reads one, look_at_files looks at pictures).",
            json!({"type": "object", "properties": {"id": {"type": "string"}, "max_chars": {"type": "integer", "minimum": 500, "maximum": 40000}}, "required": ["id"]}),
        ),
        tool(
            "read_thread",
            "Read the whole conversation a message is in, oldest first: each message's sender, recipients, date and text, the person's own replies too. For a back-and-forth, rather than read_message on each. Example: {\"id\": \"m0123456789\"}.",
            json!({"type": "object", "properties": {
                "id": id("message"),
                "max_chars": {"type": "integer", "minimum": 4000, "maximum": 80000, "description": "The most of its text to give (40000 when not said): the newest messages while there's room"}}, "required": ["id"]}),
        ),
        tool(
            "everything_with",
            "Everything with one person, from the mail you may read: the conversations with them (each message's id, date, sender, subject and start, the newest first), the files and links in that mail, the meetings with them, and the others on it. Example: {\"email\": \"zoe@studio.example\", \"query\": \"storyboard\"}.",
            json!({"type": "object", "properties": {
                "email": {"type": "string", "description": "Their address"},
                "query": {"type": "string", "description": "Only what has these words, as in MailCraft's search box"}}, "required": ["email"]}),
        ),
        tool(
            "find_events",
            "Find events in the calendars shown, as the calendar's search box does: words, and location:, subject:, notes:, organizer:, attendee:, category:, is:recurring, after: and before: YYYY-MM-DD. With no query, the next events. Gives each event's id, when it is, what, where, its calendar, organizer and attendees, and the start of its notes.",
            json!({"type": "object", "properties": {
                "query": {"type": "string", "description": "As typed in the calendar's search box, e.g. `attendee:zoe after:2026-01-01`"},
                "when": {"type": "string", "enum": ["all", "upcoming", "past"], "description": "Upcoming, past or both (upcoming when there's no query, else all)"},
                "account": {"type": "string", "description": "Only this account's calendars (its id)"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50, "description": "How many to give at most (20 when not said)"}}}),
        ),
        tool(
            "find_people",
            "Find people in the person's contacts, by name, organization or address. With no query, everyone. Gives each one's id, name, addresses, phones, title and organization.",
            json!({"type": "object", "properties": {
                "query": {"type": "string", "description": "A name, organization or address, or part of one"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50, "description": "How many to give at most (20 when not said)"}}}),
        ),
        tool(
            "find_tasks",
            "Find the person's tasks, by words of their title, notes or categories. With no query, all of them. Gives each task's id, title, due day, how far along it is, priority and the start of its notes.",
            json!({"type": "object", "properties": {"query": {"type": "string"}, "limit": limit}}),
        ),
        tool(
            "find_notes",
            "Find the person's notes, by words in them. With no query, the newest. Gives each note's id, when it was changed and its text (its first line is its title).",
            json!({"type": "object", "properties": {"query": {"type": "string"}, "limit": limit}}),
        ),
        tool(
            "selected_messages",
            "The messages the person has selected in the window, and the one open.",
            json!({"type": "object", "properties": {}}),
        ),
        tool(
            "move_messages",
            "Propose moving messages to a folder. The person approves it or not; nothing moves until they do.",
            json!({"type": "object", "properties": {"ids": ids, "folder": {"type": "string", "description": "The folder's path, or a role: inbox, archive, junk, trash"}}, "required": ["ids", "folder"]}),
        ),
        tool(
            changes::CREATE_FOLDER,
            "Propose making a mail folder. The person approves it or not; nothing is made until they do. To move mail into it, propose move_messages to it (its name) beside it, in the same reply or script: approved, the folder is made first. A folder that's there already isn't made again: move mail into it.",
            json!({"type": "object", "properties": {
                "name": {"type": "string", "description": "The new folder's name (not a path: no `/`)"},
                "account": {"type": "string", "description": "The account it's in (its id); needed when there's more than one"},
                "parent": {"type": "string", "description": "The folder it goes in: its path, as list_folders gives it, or a role (inbox, archive); at the top when not said"}}, "required": ["name"]}),
        ),
        tool(
            changes::ADD_RULE,
            "Propose a rule for one account's mail, run on each message as it arrives (`sent`: on each the person sends): what it looks at (`where`: tests combined with all, any and not) and what it does. It acts on mail from then on: to file what's there already, propose move_messages too. Its folder may be one create_folder proposes beside it. A rule that asks MailCraft's AI about each message isn't proposed: the person writes it in Home › Rules › Write a rule from my words.",
            changes::add_rule_schema(),
        ),
        tool(
            changes::LIST_RULES,
            "List the person's rules (Home › Rules), in the order they run: each one's id, name, account, whether it's on, and what it does, in words and as add_rule takes it. Only rules for one account whose mail you may read are listed; those for every account are the person's to change.",
            json!({"type": "object", "properties": {"account": {"type": "string", "description": "Only this account's (its id)"}}}),
        ),
        tool(
            changes::CHANGE_RULE,
            "Propose changing a rule, by the id list_rules gives: what's given replaces what it has (`where` all of it, `actions` all of them, as add_rule takes them), the rest stays; `on` turns it on or off. Checked as add_rule checks a rule.",
            changes::change_rule_schema(),
        ),
        tool(
            changes::DELETE_RULE,
            "Propose deleting a rule, by the id list_rules gives. The person approves it or not; Undo puts it back. To stop a rule for a while, propose change_rule with `on`: false instead.",
            json!({"type": "object", "properties": {"id": id("rule")}, "required": ["id"]}),
        ),
        tool(
            "delete_messages",
            "Propose deleting messages (to Deleted Items). The person approves it or not.",
            json!({"type": "object", "properties": {"ids": ids}, "required": ["ids"]}),
        ),
        tool(
            "mark_messages",
            "Propose marking messages read or unread, flagged or not. The person approves it or not.",
            json!({"type": "object", "properties": {"ids": ids, "read": {"type": "boolean"}, "flagged": {"type": "boolean"}}, "required": ["ids"]}),
        ),
        tool(
            changes::FOLLOW_UP,
            "Propose flagging messages for follow-up by a day, with a reminder, or marking their follow-up complete. The person approves it or not; Undo puts it back.",
            json!({"type": "object", "properties": {
                "ids": ids,
                "due": {"type": "string", "description": "The day it's due: today, tomorrow, thisWeek, nextWeek, YYYY-MM-DD, or none (flagged with no day); when not said, each keeps its own"},
                "reminder": {"type": "string", "description": "When the person is reminded: YYYY-MM-DDTHH:MM in their time (a day alone: 9:00), or none"},
                "done": {"type": "boolean", "description": "true: marked complete, the flag taken off (no due or reminder with it)"}}, "required": ["ids"]}),
        ),
        tool(
            "categorize_messages",
            "Propose putting messages in one of the person's categories, or taking them out of it. The person approves it or not.",
            json!({"type": "object", "properties": {"ids": ids, "category": {"type": "string", "description": "The category's name"}, "on": {"type": "boolean", "description": "false: taken out of it"}}, "required": ["ids", "category"]}),
        ),
        tool(
            "write_message",
            "Propose writing a message: approved, it opens for the person to check and send, or with save \"drafts\" it's saved in the account's Drafts without opening. You never send it. To answer a message, give its id as reply_to. It carries the files make_file made (files) and files of messages you read (forward_files).",
            json!({"type": "object", "properties": {
                "to": {"type": "string", "description": "Who it's to: addresses, `Name <address>`, separated by commas"},
                "cc": {"type": "string"},
                "subject": {"type": "string"},
                "body": {"type": "string", "description": "Its text, as plain text"},
                "reply_to": {"type": "string", "description": "The id of the message it answers"},
                "account": {"type": "string", "description": "The account it's sent from (its id)"},
                "save": {"type": "string", "enum": ["open", "drafts"], "description": "open (when not said): opened for the person; drafts: saved in Drafts, not opened"},
                "files": {"type": "array", "items": {"type": "string"}, "description": "make_file's ids"},
                "forward_files": {"type": "array", "maxItems": 20, "description": "Files of messages you read: the message's id, the file's name (and index, if two share it)", "items": {"type": "object", "properties": {
                    "id": {"type": "string"}, "name": {"type": "string"}, "index": {"type": "integer", "minimum": 0}}, "required": ["id", "name"]}}}, "required": ["body"]}),
        ),
        tool(
            "add_event",
            "Propose adding an event to the person's calendar, with a reminder. The person approves it or not; nothing is added until they do. It's in their calendar alone: no one is invited (to tell others, propose a message).",
            json!({"type": "object", "properties": {
                "summary": {"type": "string", "description": "Its title"},
                "start": {"type": "string", "description": "When it starts, in the person's time: YYYY-MM-DDTHH:MM, or YYYY-MM-DD for all day"},
                "end": {"type": "string", "description": "When it ends, as start (an hour after it starts when not said; all day: its last day)"},
                "location": {"type": "string"},
                "notes": {"type": "string"},
                "reminder": {"type": "integer", "minimum": 0, "maximum": mailcraft_model::ical::REMINDER_MAX_MINUTES, "description": "How many minutes before it starts the person is reminded (15 when not said)"},
                "account": {"type": "string", "description": "The account whose calendar it goes in (its id; the first you may read when not said)"},
                "calendar": {"type": "string", "description": "Its calendar's name, when not the one new events go to"}}, "required": ["summary", "start"]}),
        ),
        tool(
            "change_event",
            "Propose changing an event: what's given changes, the rest stays. Not the time of one that repeats, nor a meeting with others but for its reminder (they'd have to be told).",
            json!({"type": "object", "properties": {
                "id": id("event"), "summary": {"type": "string"}, "start": {"type": "string", "description": "As add_event's"},
                "end": {"type": "string"}, "location": {"type": "string"}, "notes": {"type": "string"},
                "reminder": {"type": "integer", "minimum": 0, "maximum": mailcraft_model::ical::REMINDER_MAX_MINUTES, "description": "Minutes before it starts"}}, "required": ["id"]}),
        ),
        tool(
            "add_person",
            "Propose adding someone to the person's contacts.",
            json!({"type": "object", "properties": {
                "name": {"type": "string"}, "emails": {"type": "string", "description": "Their addresses, separated by commas"},
                "phones": {"type": "string", "description": "Their numbers, separated by commas"}, "organization": {"type": "string"},
                "title": {"type": "string", "description": "Their job title"}, "birthday": {"type": "string", "description": "YYYY-MM-DD"},
                "notes": {"type": "string"}, "account": {"type": "string", "description": "The account whose contacts they go in (its id)"}}, "required": ["name"]}),
        ),
        tool(
            "change_person",
            "Propose changing someone in the contacts: what's given replaces what they have (emails: all their addresses), the rest stays.",
            json!({"type": "object", "properties": {
                "id": id("person"), "name": {"type": "string"}, "emails": {"type": "string"}, "phones": {"type": "string"},
                "organization": {"type": "string"}, "title": {"type": "string"}, "birthday": {"type": "string"}, "notes": {"type": "string"}}, "required": ["id"]}),
        ),
        tool(
            "add_task",
            "Propose adding a task to the person's tasks.",
            json!({"type": "object", "properties": {
                "title": {"type": "string"}, "due": {"type": "string", "description": "YYYY-MM-DD"}, "notes": {"type": "string"},
                "priority": {"type": "string", "enum": ["low", "normal", "high"]},
                "reminder": {"type": "string", "description": "When it reminds: YYYY-MM-DDTHH:MM"},
                "account": {"type": "string", "description": "The account whose tasks it goes in (its id)"}}, "required": ["title"]}),
        ),
        tool(
            "change_task",
            "Propose changing a task, or marking it done: what's given changes, the rest stays.",
            json!({"type": "object", "properties": {
                "id": id("task"), "title": {"type": "string"}, "due": {"type": "string", "description": "YYYY-MM-DD, or \"\" for none"},
                "notes": {"type": "string"}, "priority": {"type": "string", "enum": ["low", "normal", "high"]},
                "reminder": {"type": "string", "description": "YYYY-MM-DDTHH:MM, or \"none\""}, "done": {"type": "boolean"}}, "required": ["id"]}),
        ),
        tool(
            "add_note",
            "Propose adding a note.",
            json!({"type": "object", "properties": {
                "text": {"type": "string", "description": "Its text; its first line is its title"},
                "account": {"type": "string", "description": "The account whose notes it goes in (its id)"}}, "required": ["text"]}),
        ),
        tool(
            "change_note",
            "Propose changing a note's text.",
            json!({"type": "object", "properties": {"id": id("note"), "text": {"type": "string", "description": "Its new text, all of it"}}, "required": ["id", "text"]}),
        ),
        tool(
            "delete_items",
            "Propose deleting events, contacts, tasks or notes, by the ids the tools gave (messages: delete_messages). What's deleted is gone for good.",
            json!({"type": "object", "properties": {
                "ids": {"type": "array", "items": {"type": "string"}, "maxItems": 50},
                "series": {"type": "boolean", "description": "For an event that repeats: every time, not only the one named"}}, "required": ["ids"]}),
        ),
        changes::instructions_tool(),
        changes::propose_agent_tool(),
        made::tool(),
        changes::file_as_message_tool(),
    ]
}

/// Whether `tool` only reads (or, `update_plan`, `load_tools` and `make_file`, changes nothing of
/// the person's: it's never a proposal, and a skill or a plugin that may only read may plan, load
/// the tools it may have, and make a file in its chat).
pub(super) fn reads(tool: &str) -> bool {
    matches!(
        tool,
        exchange::PLAN_TOOL
            | LOAD_TOOLS
            | "list_folders"
            | "find_messages"
            | "grep_messages"
            | "read_message"
            | "read_thread"
            | READ_FILE
            | LOOK_AT_FILES
            | "everything_with"
            | "find_events"
            | "find_people"
            | "find_tasks"
            | "find_notes"
            | "selected_messages"
            | changes::LIST_RULES
            | LIST_COMMANDS
            | pim_changes::FIND_DEALS
            | "recall"
            // Starting a helper changes nothing: what it proposes is the person's to decide.
            | exchange::DELEGATE
            | MAKE_FILE
            | WEB_SEARCH
            | FETCH_PAGE
            // Checking a script compiles it, and runs nothing.
            | script::CHECK_SCRIPT
    )
}

impl Session {
    /// Make `call` for chat `chat`, asked of `profile`: what it read, or why it couldn't, or the
    /// change it proposes.
    pub(super) fn tool_call(&mut self, chat: &mut Chat, profile: &AiProfile, call: &AiToolCall) -> Outcome {
        if !self.plugin_chat_tool(chat, &call.name) {
            return Outcome::failed(Phrase::plain(&call.name), "this tool is outside the plugin permissions".into());
        }
        // A helper calls only its own tools, whatever it names (`exchange/helpers.rs`): its
        // scripts' calls too.
        if let Some(why) = self.helper_refuses(chat, &call.name) {
            return Outcome::failed(Phrase::plain(&call.name), why);
        }
        // A run arriving mail started gets less (`exchange/mail_started.rs`): its scripts' calls too.
        if let Some(why) = self.mail_started_refuses(chat, &call.name) {
            return Outcome::failed(Phrase::plain(&call.name), why);
        }
        // An agent that only reads calls nothing else, whatever it names (`kept/agents/applying.rs`).
        if let Some(why) = self.agent_refuses(chat, &call.name) {
            return Outcome::failed(Phrase::plain(&call.name), why);
        }
        let outcome = self.tool_made(chat, profile, call);
        exchange::mail_started::mail_started_capped(chat, outcome)
    }

    /// `call` made for chat `chat`, asked of `profile`, once it may be called.
    fn tool_made(&mut self, chat: &mut Chat, profile: &AiProfile, call: &AiToolCall) -> Outcome {
        let input = if call.input.is_object() { call.input.clone() } else { json!({}) };
        if !call.input.is_object() {
            return Outcome::failed(Phrase::plain(&call.name), "what was given isn't a JSON object".into());
        }
        // The same search again finds the same: said so, for the model to go on, not loop.
        if let Some(first) = chat.searched_before(call) {
            let why = format!(
                "not run again: call {first} earlier in this reply searched the same, and what it found is above (or named where earlier turns were left out). Search in other words, or go on with what was found."
            );
            return Outcome::ran(phrase!("The same search: not run again"), Vec::new(), why, Value::Null);
        }
        match call.name.as_str() {
            "list_folders" => self.tool_list_folders(chat, profile, &input),
            "find_messages" => self.tool_find_messages(chat, profile, &input),
            "grep_messages" => self.tool_grep_messages(chat, profile, &input),
            "read_message" => self.tool_read_message(chat, profile, &input),
            "read_thread" => self.tool_read_thread(chat, profile, &input),
            READ_FILE => self.tool_read_file(chat, profile, &input),
            LOOK_AT_FILES => self.tool_look_at_files(chat, profile, call),
            "everything_with" => self.tool_everything_with(chat, profile, &input),
            "find_events" => self.tool_find_events(chat, profile, &input),
            "find_people" => self.tool_find_people(chat, profile, &input),
            "find_tasks" => self.tool_find_tasks(chat, profile, &input),
            "find_notes" => self.tool_find_notes(chat, profile, &input),
            "selected_messages" => self.tool_selected(chat, profile),
            exchange::PLAN_TOOL => self.tool_plan(chat, &input),
            LOAD_TOOLS => self.tool_load(chat, profile, &input),
            exchange::DELEGATE => self.tool_delegate(chat, profile, call),
            MAKE_FILE => self.tool_make_file(chat, call),
            SAVE_TO_FOLDER => self.tool_save_to_folder(chat, call),
            super::skills::USE_SKILL => self.tool_use_skill(chat, &input),
            script::FIND_TOOLS => self.script_find_tools(chat, profile, &input),
            script::CALL_MCP_TOOL => self.tool_call_mcp(chat, profile, call),
            WEB_SEARCH => self.tool_web_search(chat, call),
            FETCH_PAGE => self.tool_fetch_page(chat, call),
            name if is_chrome_tool(name) => self.tool_chrome(chat, call),
            changes::LIST_RULES => self.tool_list_rules(chat, profile, &input),
            LIST_COMMANDS => self.tool_list_commands(),
            pim_changes::FIND_DEALS => self.tool_find_deals(chat, profile, &input),
            name if pim_changes::DEAL_CHANGES.contains(&name) || name == RUN_COMMAND => match self.change_of(chat, name, &input) {
                Ok(change) => Outcome::Proposed { what: change.what(self), messages: change.ids() },
                Err(why) => Outcome::failed(Phrase::plain(name), why),
            },
            "inspect-script" if profile.scripts => {
                let name = input["name"].as_str().unwrap_or_default().trim();
                let Ok(facts) = self.review_facts(name) else {
                    return Outcome::failed(Phrase::plain("inspect-script"), "no saved script with that name".into());
                };
                let saved = self.kept_loaded().iter().find(|k| k.name == name);
                let data = json!({"definition":saved,"revision":facts["revision"],"observedParents":facts["observedParents"]});
                Outcome::ran(phrase!("Read saved script"), Vec::new(), data.to_string(), data)
            }
            script::RUN_SCRIPT => self.tool_run_script(chat, profile, call),
            script::CHECK_SCRIPT => self.tool_check_script(profile, call),
            name @ (script::KEEP_SCRIPT | "retire-script") if profile.scripts => match self.change_of(chat, name, &input) {
                Ok(change) => Outcome::Proposed { what: change.what(self), messages: change.ids() },
                Err(why) => Outcome::failed(Phrase::plain(name), why),
            },
            name if self.kept_on(name).is_some() => self.tool_run_kept(chat, profile, call),
            name if mailcraft_model::loops::is_loop_tool(name) => self.tool_loop(chat, call),
            // Memory's writes are made at once, unasked (owner decision 3), with Undo.
            name if memory::is_memory_tool(name) => {
                let reads_only = self.reads_only(chat);
                match self.memory_tool(chat, profile, call, reads_only) {
                    memory::MemoryOutcome::Ran { what, result, data, messages, found } => Outcome::Ran { what, messages, found, result, data },
                    memory::MemoryOutcome::Failed { what, result } => Outcome::Failed { what, result },
                    memory::MemoryOutcome::Meaning { what, id } => Outcome::Meaning { what, id },
                }
            }
            name if !reads(name) && tools().iter().any(|t| t.name == name) => match self.change_of(chat, name, &input) {
                Ok(change) => Outcome::Proposed { what: change.what(self), messages: change.ids() },
                Err(why) => Outcome::failed(Phrase::plain(name), why),
            },
            name => Outcome::failed(Phrase::plain(name), format!("there's no tool `{}`", name.chars().take(64).collect::<String>())),
        }
    }
}
