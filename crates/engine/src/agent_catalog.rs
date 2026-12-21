//! Definitions of the read-only tools offered to agents.
use serde_json::{Value, json};

mod outputs;

/// A tool: its name, title, what it does, its arguments and its answer (JSON schemas).
pub struct AgentTool {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub schema: fn() -> Value,
    /// What it answers (MCP's `outputSchema`): always an object.
    pub output: fn() -> Value,
}

fn none() -> Value {
    json!({"type": "object", "properties": {}, "additionalProperties": false})
}

fn object(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

/// The `cursor` argument of a tool that answers a page at a time.
fn cursor() -> Value {
    json!({"type": "string", "description": "The nextCursor its last answer gave, for the next page."})
}

/// Every tool agents read with.
pub const AGENT_TOOLS: &[AgentTool] = &[
    AgentTool {
        name: "list_accounts",
        title: "Accounts and folders",
        description: "The mail accounts in MailCraft, each with its folders: their paths (to name a folder in other tools), names, roles (inbox, sent, drafts…) and how many messages and unread ones they hold.",
        schema: none,
        output: outputs::list_accounts,
    },
    AgentTool {
        name: "list_messages",
        title: "Messages in a folder",
        description: "The messages in one folder, newest first: each one's key (to read it with read_message), date, sender, recipients, subject, the start of its text, and whether it's unread, flagged or has files. Reading them changes nothing. Past one page, nextCursor gives the next.",
        schema: || {
            object(
                json!({
                    "account": {"type": "string", "description": "The account's id (list_accounts); default: the first account."},
                    "folder": {"type": "string", "description": "The folder's path (list_accounts); default: the account's Inbox."},
                    "limit": {"type": "integer", "description": "How many, at most (default 50, 200 at most)."},
                    "offset": {"type": "integer", "description": "How many of the newest to skip (default 0)."},
                    "cursor": cursor()
                }),
                &[],
            )
        },
        output: outputs::list_messages,
    },
    AgentTool {
        name: "search_mail",
        title: "Search mail",
        description: "Messages in every account's folders that match a search, newest first, as MailCraft's search box finds them: words anywhere (in the text and the files' names of the messages downloaded), attachment: a file's name, from:, to:, subject:, has:attachment, is:unread, is:flagged, received:2026-11, before:/after: a date, category:, -word to leave out, \"a phrase\". Reading them changes nothing, and the search box keeps what it had.",
        schema: || {
            object(
                json!({
                    "query": {"type": "string", "description": "What to search for, as typed in MailCraft's search box."},
                    "account": {"type": "string", "description": "Only this account (its id)."},
                    "folder": {"type": "string", "description": "Only this folder (its path; with account)."},
                    "limit": {"type": "integer", "description": "How many, at most (default 50, 200 at most)."},
                    "cursor": cursor()
                }),
                &["query"],
            )
        },
        output: outputs::search_mail,
    },
    AgentTool {
        name: "read_message",
        title: "Read a message",
        description: "One message by its key (from list_messages or search_mail): its sender, recipients, date, subject, text (HTML mail as text) and the files attached. It isn't marked read. A message whose text isn't downloaded yet says so.",
        schema: || object(json!({"key": {"type": "string", "description": "The message's key."}}), &["key"]),
        output: outputs::read_message,
    },
    AgentTool {
        name: "list_events",
        title: "Calendar",
        description: "The events in the user's calendars from one day to another (each occurrence of a series on its own): title, start and end, place, whether it's all day, the user's answer to a meeting, its organizer and guests, and its calendar (its name, and its id as `calendarId`). Default: today and the six days after.",
        schema: || {
            object(
                json!({
                    "from": {"type": "string", "description": "The first day, YYYY-MM-DD (default: today)."},
                    "to": {"type": "string", "description": "The last day, YYYY-MM-DD (default: six days after the first; a year at most)."}
                }),
                &[],
            )
        },
        output: outputs::list_events,
    },
    AgentTool {
        name: "list_tasks",
        title: "Tasks",
        description: "The user's tasks: title, due day, whether done, its list, and its notes. A search narrows them.",
        schema: || {
            object(
                json!({
                    "query": {"type": "string", "description": "Words its title or notes have (default: every task)."},
                    "done": {"type": "boolean", "description": "Done ones too (default false)."},
                    "cursor": cursor()
                }),
                &[],
            )
        },
        output: outputs::list_tasks,
    },
    AgentTool {
        name: "find_people",
        title: "Find people",
        description: "People whose name or address starts so, from the user's address books and the mail and meetings they've had with them, best known first: name and address.",
        schema: || {
            object(
                json!({
                    "query": {"type": "string", "description": "The start of a name, a word of it, or of an address."},
                    "limit": {"type": "integer", "description": "How many, at most (default 10, 50 at most)."}
                }),
                &["query"],
            )
        },
        output: outputs::find_people,
    },
    AgentTool {
        name: "everything_with",
        title: "Everything with one person",
        description: "Everything here with one person, by their address: the conversations the user and they had (each with its messages' keys), the files and links in them, the meetings they organize or are invited to, and the others on that mail. A search narrows it.",
        schema: || {
            object(
                json!({
                    "email": {"type": "string", "description": "Their address."},
                    "query": {"type": "string", "description": "A search narrowing every part, as search_mail's."},
                    "cursor": cursor()
                }),
                &["email"],
            )
        },
        output: outputs::everything_with,
    },
    AgentTool {
        name: "open_loops",
        title: "Open loops",
        description: "The work MailCraft's AI does by mail (open loops): each loop's goal, where it stands (writing, waiting for the person's approval, held in the Outbox, sent, delivered, read, replied, waiting, needs the person, done, failed), its account, the people it writes to, what's left of the person's approval to send without asking, and what happened to it last. With them the sent mail the person waits on an answer to, and the open commitments found in mail (the person's and others'). Or one loop by its id, with more of what happened to it. Reading them changes nothing; approving what the AI sends is the person's alone.",
        schema: || {
            object(
                json!({
                    "state": {"type": "string", "enum": ["open", "needsYou", "closed", "all"], "description": "Which loops (default open): those that need the person, those done or failed, or every one."},
                    "account": {"type": "string", "description": "Only this account's (its id)."},
                    "loop": {"type": "string", "description": "One loop, by its id: it alone, with more of what happened to it."},
                    "cursor": cursor()
                }),
                &[],
            )
        },
        output: outputs::open_loops,
    },
    AgentTool {
        name: "read_thread",
        title: "Read a conversation",
        description: "The conversation a message is in (by its key), as MailCraft's list groups it, across its account's folders but Junk and Deleted Items: each message's sender, recipients, date, subject and text, oldest first. The newest are given while their text fits in maxChars; leftOut says how many older ones weren't. Nothing is marked read.",
        schema: || {
            object(
                json!({
                    "key": {"type": "string", "description": "A message's key (from list_messages, search_mail…)."},
                    "maxChars": {"type": "integer", "description": "The most of the conversation's text given, in characters (default 40,000; 4,000 to 80,000)."}
                }),
                &["key"],
            )
        },
        output: outputs::read_thread,
    },
    AgentTool {
        name: "read_attachment",
        title: "Read a file attached to a message",
        description: "A file attached to a message, by the message's key and the file's index (as read_message lists them): a text file's text, a PDF's, or a Word, Excel or PowerPoint file's (truncated says when it was cut), or a picture as it is (picture, 5 MB at most). A PDF with no text, as a scan is, answers scan. The message must be downloaded.",
        schema: || {
            object(
                json!({
                    "key": {"type": "string", "description": "The message's key."},
                    "index": {"type": "integer", "description": "The file's index, as read_message lists it."}
                }),
                &["key", "index"],
            )
        },
        output: outputs::read_attachment,
    },
];

/// The agents' task board's control methods that change it in a way the person decides: each is
/// asked about in the window, and taken back when its client goes.
pub const TASK_CHANGES: [&str; 5] = ["agents.taskOffer", "agents.taskClaim", "agents.taskFinish", "agents.taskReply", "agents.taskWithdraw"];

/// The board's control methods that keep or give back a claim the person already allowed: they
/// grant nothing new, so they go to the store without asking while agents may run commands. A
/// renewal that waited for the person could outlast the lease it renews, and the task would go to
/// another session while its claimer still worked on it.
pub const TASK_HOLDS: [&str; 2] = ["agents.taskRenew", "agents.taskRelease"];

/// The task board's control methods that only read it.
pub const TASK_READS: [&str; 2] = ["agents.tasks", "agents.task"];

/// The business hub's control methods that change a deal: the person's data, so each is asked
/// about in the window, one at a time, and taken back when its client goes.
pub const DEAL_CHANGES: [&str; 2] = ["agents.dealSave", "agents.dealLink"];

/// The business hub's control method that reads the deals (less those naming an account kept
/// from agents).
pub const DEAL_READS: [&str; 1] = ["agents.deals"];

/// The agents' store's control methods a kept script calls with `agents(method, args)`, as its
/// own session: the channels, the task board, the mailbox and its scratch data. Each goes through
/// the window as the same call from an MCP client does, a change asked about there. Not the
/// sessions' directory, memory search, scratch tables, script drafts or deals.
pub const SCRIPT_STORE: [&str; 24] = [
    "agents.channelCreate",
    "agents.channelSubscribe",
    "agents.channelUnsubscribe",
    "agents.channelPublish",
    "agents.channelRead",
    "agents.channelAcknowledge",
    "agents.taskOffer",
    "agents.taskClaim",
    "agents.taskFinish",
    "agents.taskReply",
    "agents.taskWithdraw",
    "agents.taskRenew",
    "agents.taskRelease",
    "agents.tasks",
    "agents.task",
    "agents.conversationCreate",
    "agents.messageSend",
    "agents.messageAcknowledge",
    "agents.memberSet",
    "agents.conversations",
    "agents.messages",
    "agents.events",
    "agents.scratchRead",
    "agents.scratchWrite",
];
