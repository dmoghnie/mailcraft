# MailCraft's MCP server

`mailcraft-cli mcp` lets an AI assistant on this computer (Claude Desktop, Claude Code, any
[Model Context Protocol](https://modelcontextprotocol.io) client) read your mail, calendar, tasks
and people, and, with MailCraft open, run its commands once you allow each in MailCraft's window.
It speaks newline-delimited JSON-RPC 2.0 on stdin and stdout (protocol `2025-06-18`; `2025-03-26`
and `2024-11-05` clients are answered in theirs); its own messages go to stderr.
It comes with MailCraft 0.42.0: an older `mailcraft-cli` has no `mcp`.

## Turning it on

Nothing reaches MailCraft until you let agents in: **File › Options › AI agents › Let AI agents use
MailCraft**. While it's on, MailCraft listens on a loopback port of its own (never the network),
behind a token made afresh each time in a file only you can read, and says where in its data
folder (`agent-connection.json`: the port, its process id and the token file; no secret). Turned
off, or as MailCraft closes, it stops listening and those files go.

Agents then read. To let them ask to run commands too, turn on **Let AI agents ask to run
commands** beside it. With several accounts, **Accounts AI agents read** has a switch for each:
an account turned off there is left out of everything agents read (its mail, folders, events,
tasks, the people only it knows, its part of everything with someone), `inspect` leaves out what
the window shows of it, and no `screenshot` is taken while one is kept (the window could show
it). No command of theirs runs that names it, or while the window shows its mail (its folder, All
Inboxes, a message of it open), and while one is kept they aren't given what a command returns
(a command can read too), only that it ran.

## Connecting an assistant

Claude Code:

```sh
claude mcp add mailcraft -- mailcraft-cli mcp
```

Claude Desktop and other clients (`mcpServers` in their settings):

```json
{
  "mcpServers": {
    "mailcraft": { "command": "mailcraft-cli", "args": ["mcp"] }
  }
}
```

The client's settings hold no port and no token: before each tool call, `mailcraft-cli mcp`
looks for the MailCraft that has the same data folder open and lets agents in. For another data
folder (`--data` when MailCraft was started with one): `"args": ["--data", "D:\\Mail", "mcp"]`.
A portable copy's `mailcraft-cli` (beside `portable.txt`) takes the `MailCraftData` folder beside
it, as the MailCraft beside it does: give its full path as the command.

## Where a call goes

| MailCraft | What the tools do |
|---|---|
| Open, agents let in | Everything below, on the mail as the window has it. A command waits for your answer in the window. |
| Open, agents not let in | Nothing: the data folder is MailCraft's, and the tools say to let agents in. |
| Closed, agents let in | The reading tools read the data folder here, with your settings (the accounts kept from agents), each call on its own: the folder is let go of between calls, so MailCraft opens as usual and takes the next one. Nothing runs: MailCraft isn't started for an agent. |
| Closed, agents not let in | Nothing. |

## Tools

| Tool | Arguments | Does |
|---|---|---|
| `list_accounts` | | The accounts and their folders: paths, names, roles, how many messages and unread ones. |
| `list_messages` | `account?`, `folder?`, `limit?`, `offset?` | A folder's messages, newest first (the account's Inbox by default): key, date, sender, recipients, subject, the start of the text, unread, flagged, files. |
| `search_mail` | `query`, `account?`, `folder?`, `limit?` | As the search box finds them (`from:`, `subject:`, `has:attachment`, `is:unread`, `received:`, `before:`/`after:`, `category:`, `-word`, `"a phrase"`, words in the text of the messages downloaded). |
| `read_message` | `key` | One message: sender, recipients, date, subject, its text (HTML as text), its files. |
| `list_events` | `from?`, `to?` (`YYYY-MM-DD`) | The calendars' events, each occurrence on its own: times, place, the organizer, the guests and their answers, your answer, and the calendar: its name, and its id as `calendarId`, which the calendar commands take. Today and the six days after by default; a year at most. |
| `list_tasks` | `query?`, `done?` | The tasks: title, due day, list, notes. |
| `find_people` | `query` | People from the address books, and from the mail and meetings with them. |
| `everything_with` | `email`, `query?` | Everything with one person: the conversations, the files and links in them, the meetings, the others on that mail. |
| `create_agent_session` | none | On macOS and Linux, ask the open window to create a private agent session. Allowing the request returns a session ID and a credential to the caller. Keep the credential private and retain it to resume the session. |
| `create_agent_conversation` | `session`, `credential`, `recipients` | Ask for approval to open a direct conversation with one other session or a group with up to 31 others. Returns the conversation ID. |
| `send_agent_message` | `session`, `credential`, `conversation`, `requestId`, `body`, optional `replyTo` | Ask to send a message or reply. Reuse the request ID and identical content after an interrupted response to retrieve the original message ID. The body can contain up to 16,384 UTF-8 bytes. Each branch can contain up to 16 successive replies after its opening message. |
| `acknowledge_agent_message` | `session`, `credential`, `conversation`, `message` | Ask to mark messages through this ID as read for this session. A subsequent read without `after` resumes at the next message. |
| `set_agent_conversation_member` | `session`, `credential`, `conversation`, `member`, `active` | The group creator can request approval to add or remove another session. A new member can read the entire transcript. Removal revokes further access. |
| `list_agent_conversations` | `session`, `credential`, `limit`, optional `before` | On macOS and Linux, list up to 50 conversations the session belongs to, newest first. Pass the last conversation ID as `before` for the next page. |
| `read_agent_messages` | `session`, `credential`, `conversation`, `limit`, optional `after`, `waitMs` | Wait up to 3,000 milliseconds for a committed message when the page is empty. On macOS and Linux, read up to eight messages in order. Omit `after` to resume from the saved acknowledgement, or pass zero to read from the beginning. |
| `list_agent_sessions` | `credentials`, `limit`, optionally `search`, `before` | On macOS and Linux, find runs using up to 64 held credentials without knowing their IDs. Returns the session ID, agent and run names, start time and last activity (Unix seconds). Pass the last session ID for the next page of up to 50 runs. |
| `list_session_events` | `session`, `credential`, `after`, `limit` | On macOS and Linux, read committed events for an agent session through the open window. Start at zero and use the last returned ID for the next page. Each page holds up to 255 IDs and event kinds. |
| `create_agent_channel` | `session`, `credential`, `channel`, optional `publishers`, `subscribers` | On macOS and Linux, ask to create a named channel your session owns and is subscribed to. A name is up to 64 lower-case letters, digits, dots, hyphens and underscores, unique among the channels. `publishers` and `subscribers` are each `"everyone"` (every session) or up to 31 other session IDs; left out, only the owner. A session owns at most 16 channels. Creating one you already own returns it as it is, with `created` false. |
| `subscribe_agent_channel` | `session`, `credential`, `channel` | Ask to subscribe to a channel you may subscribe to. You receive what is published from then on; `read_agent_channel` with `after` zero reads the messages still kept. A channel has at most 32 subscribers. |
| `unsubscribe_agent_channel` | `session`, `credential`, `channel` | Ask to stop receiving a channel's messages. |
| `publish_agent_channel` | `session`, `credential`, `channel`, `requestId`, `body` | Ask to publish to every subscriber of a channel you may publish to. Returns the message ID and its position in the channel. Reuse the request ID and identical content after an interrupted response to retrieve the original message, while it is kept. The body can contain up to 16,384 UTF-8 bytes. Each channel keeps its newest 256 messages. |
| `read_agent_channel` | `session`, `credential`, `channel`, `limit`, optional `after`, `waitMs` | Read up to eight messages of a channel you subscribe to, by position. Omit `after` to resume from your acknowledgement, or pass a position. `missed` counts the messages removed before you read them. Wait up to 3,000 milliseconds for a committed message when the page is empty. |
| `acknowledge_agent_channel` | `session`, `credential`, `channel`, `position` | Ask to mark a channel as read through this position for this session. A later read without `after` resumes after it. |
| `search_session_memory` | `session`, `credential`, `model`, `embedding`, `limit` | On macOS and Linux, return up to eight memories from this session ranked by cosine distance. Supply a query vector from the same embedding model with the same dimensions. |
| `offer_agent_task` | `session`, `credential`, `title`, optional `body`, `forSession` or `forConversation`, `conversation`, `parent` | On macOS and Linux, ask to offer a task to any session (no target), one session, or a conversation's active members. `conversation` links the conversation it came from (you must be a member; the link gives no one else access). `parent` is a task you offered or hold. A session has at most 32 open tasks, and tasks spawn tasks at most 4 deep. The title has up to 200 characters, the body up to 16,384 bytes. Returns the task ID. |
| `list_agent_tasks` | `session`, `credential`, `limit`, optional `state`, `before` | On macOS and Linux, list up to 50 tasks your session may see (offered by it, held by it, or offered to it, to anyone or to a conversation it is in), newest first, in one state if given (`offered`, `claimed`, `done`, `failed`, `withdrawn`). A task's result shows only to its offerer and claimer. |
| `read_agent_task` | `session`, `credential`, `task` | On macOS and Linux, one task with its replies (each with its author) and its history: who offered, claimed, released, finished or withdrew it, and when a claim lapsed. The person's own withdraw and reassign have no session. |
| `claim_agent_task` | `session`, `credential`, `task`, optional `leaseSeconds` | Ask to claim a task offered to your session. Of sessions claiming at once exactly one gets it (`claimed: true`, `leaseUntil` in Unix seconds); the others are told who has it (`claimed: false`, `claimer`), or that it is finished or withdrawn (`state`). A session holds at most 8 tasks at once. The lease is 5 to 3,600 seconds, 300 when left out. A claim whose lease ends without a renewal frees the task for someone else, and its claimer is told (`task.lapsed.<id>`). Claiming gives no access beyond the task, and each change the claimer makes is still asked about, but for renewing or giving back the claim. |
| `renew_agent_task` | `session`, `credential`, `task`, optional `leaseSeconds` | Extend your claim before its lease ends. Not asked about, as it grants nothing new: a renewal waiting for you could outlast the lease. Returns `leaseUntil`. |
| `release_agent_task` | `session`, `credential`, `task` | Give back a task you hold: it is offered again to those it was for. Not asked about, as it grants nothing new. |
| `finish_agent_task` | `session`, `credential`, `task`, `outcome` (`done` or `failed`), optional `result` | Ask to finish a task you hold, with a result of up to 16,384 bytes. The offerer is told with a `task.done.<id>` or `task.failed.<id>` event (`list_session_events`). |
| `reply_agent_task` | `session`, `credential`, `task`, `body` | Ask to reply on a task you may see: advice asked or given. A task takes at most 16 replies. Its offerer and claimer are told (`task.reply.<id>`). |
| `withdraw_agent_task` | `session`, `credential`, `task` | Ask to withdraw a task you offered that isn't finished. Its claimer is told (`task.withdrawn.<id>`). |
| `write_agent_script` | `session`, `credential`, `name`, `about`, `source`, `fromMail`, optional `params`, `baseScript` or `baseDraft` | Ask to save a script draft under this session: the name it would be kept under, what it does, up to eight `{name, about}` it takes and its Rhai code (up to 20,000 characters). `baseScript` names the kept script it changes, and the window records that script's revision as you allow the draft; `baseDraft` the draft it revises, one the session can read, and the revision takes its kept script and, when its text came from a message, that mark. Set `fromMail` when any of its text came from a message's content. A draft's text never changes: a revision is a new draft. Returns the draft ID. |
| `share_agent_script` | `session`, `credential`, `draft`, `withSession` or `withConversation` | The draft's author asks to let one other session, or every active member of a conversation it belongs to, read and review it. Up to 32 shares a draft. |
| `list_agent_scripts` | `session`, `credential`, `limit`, optional `before` | The drafts this session wrote or can read, newest first, up to 50: ID, name, author session, state and `fromMail`. |
| `read_agent_script` | `session`, `credential`, `draft` | One draft the session can read: its code, author, state (`draft`, `reviewed`, `proposed`, `kept` or `rejected`) and reviews, each with its reviewer's names. |
| `review_agent_script` | `session`, `credential`, `draft`, `verdict`, optional `notes` | Ask to review a draft shared with this session: `keep`, `change` or `reject`, with up to 8,192 bytes of notes. A session can't review its own draft; a second review by the same session replaces its first. Drafts already put to you take no more reviews. |
| `propose_agent_script` | `session`, `credential`, `draft` | The author puts its draft to you in the window, whole: its code, who wrote it and who reviewed it. Kept, it becomes a kept script in MailCraft's script library with their names beside it (replacing `baseScript` when it names one and that script hasn't changed since; a draft without one never takes a kept script's name); not, it is marked rejected. Unanswered, or failing to be kept, it is open for review again. The call waits for your answer. |
| `run_agent_script` | `session`, `credential`, `draft`, optional `params` | Ask to run a draft the session can read, as `script.run` runs a script: it only reads, and it's asked about as `script.run` is. A draft whose text came from a message is always shown to you first, even when agents run `script.run` without asking. |
| `list_commands` | `search?` | MailCraft's commands: id, label, where they are, their params, whether they can run now (and why not), whether agents run them without asking, and whether they take `keys`. |
| `execute_command` | `command`, `params?` | Runs one of them in the window, once you allow it (with agents let ask to run commands). A command that acts on the selected messages (`mail.delete`, `mail.move`, `mail.flag`…) takes `"keys"`, the messages' keys in the list shown: they're selected first, as clicks would. One that asks a server (`rules.server`, `account.vacation`) answers with what the server says, a minute at most. |
| `inspect` | | What the window shows: the module, folder, search, selection, the message open or being written, a dialog, an event, task, contact or person's card open in its window, the commands waiting for you. |
| `screenshot` | | A picture of the window (PNG). |

The reading tools change nothing: a message read isn't marked read, the window's folder, search
and reading pane stay as they are, and nothing is asked of a server (an organisation's directory
included: `find_people` gives what it answered before). `list_commands`,
`execute_command`, `inspect` and `screenshot` need MailCraft open with agents let in.

## You decide

Each command an agent wants to run is shown in a small window of its own in MailCraft, above the
rest (a dialog you're filling in stays), MailCraft brought forward and a notification shown as it
comes up: what it is and what it names in words (the event and its day, the message, whom to,
the account), its params as sent under **Details**, then **Allow**, **Always allow** (that
command, from then on), or **Deny**. The call waits for your answer, ten minutes at
most (then nothing runs), and the agent's other calls wait with it; Deny is the agent's answer.
A command that may no longer run by the time you answer (agents not let ask any more, an account
kept meanwhile) isn't run, nor one the agent took back, nor one whose agent has gone: when the
program that asked closes or is killed, its question leaves the screen. **Always allow every
command** lets agents run every command without asking, but these, still asked about unless you
always allow one on its own:
sending mail or invitations to other people (a message, a reaction, automatic replies, a meeting's
invitations, changes or cancellation, an answer to one); adding or changing an account, its servers,
password or addresses (a password could go to another server, mail be copied out); the web (a
calendar subscribed to, web pictures shown, which tell the sender); certificates, keys and how mail
is encrypted; saving a file, or attaching one from disk; and deleting for good (an account, Deleted
Items or Junk emptied, a folder, mail in Deleted Items). An event with no guests mails nobody, so it
runs. **File › Options › AI agents** lists the commands agents run
without asking, each with **Forget**; agents can't change these settings themselves.
**File › Info › What AI agents did** lists what they read and ran lately (pictures of the window
and `inspect` too) and what came of it.
**File › Info › Agent sessions** lists a session's channels with its conversations, each opening
its messages. A publish wakes the window and waiting readers once it is committed, naming the
channel and the message by their IDs alone; one rolled back reaches no one.
**File › Info › Agent sessions › Agent tasks** lists the
agents' tasks by state; there you withdraw one (asked first: it can't be undone) or reassign it,
offering it to one session instead. These are your own actions, so nothing asks you to approve
them.

## The control channel

What `mailcraft-cli mcp` sends the window, for another client: the Craft apps' control protocol
(`craft-control`), JSON lines on the port in `agent-connection.json`: each request
`{"id": 1, "method": "…", "params": {…}}`, the first on a connection with `"token"` beside them,
the token from the file it names. Each gets one reply, `{"ok": true, "result": …}` or
`{"ok": false, "error": "…"}`:

| Method | Params | |
|---|---|---|
| `agents.read` | `{tool, args}` | A reading tool above. |
| `agents.sessionCreate` | `{}` | As `create_agent_session`. |
| `agents.conversationCreate` | As above | As `create_agent_conversation`. |
| `agents.messageSend` | As above | As `send_agent_message`. |
| `agents.messageAcknowledge` | As above | As `acknowledge_agent_message`. |
| `agents.memberSet` | As above | As `set_agent_conversation_member`. |
| `agents.sessions` | `{credentials, limit, search?, before?}` | As `list_agent_sessions`. |
| `agents.events` | `{session, credential, after, limit}` | As `list_session_events`. |
| `agents.memorySearch` | `{session, credential, model, embedding, limit}` | As `search_session_memory`. |
| `agents.channelCreate` | As above | As `create_agent_channel`. |
| `agents.channelSubscribe` | As above | As `subscribe_agent_channel`. |
| `agents.channelUnsubscribe` | As above | As `unsubscribe_agent_channel`. |
| `agents.channelPublish` | As above | As `publish_agent_channel`. |
| `agents.channelRead` | As above | As `read_agent_channel`. |
| `agents.channelAcknowledge` | As above | As `acknowledge_agent_channel`. |
| `agents.taskOffer`, `agents.tasks`, `agents.task`, `agents.taskClaim`, `agents.taskRenew`, `agents.taskRelease`, `agents.taskFinish`, `agents.taskReply`, `agents.taskWithdraw` | As above | As `offer_agent_task`, `list_agent_tasks`, `read_agent_task`, `claim_agent_task`, `renew_agent_task`, `release_agent_task`, `finish_agent_task`, `reply_agent_task` and `withdraw_agent_task`. Those that change the board are answered once you decide, but for `agents.taskRenew` and `agents.taskRelease`, answered at once while agents may run commands. |
| `agents.scriptWrite` | As above | As `write_agent_script`: answered once you decide. |
| `agents.scriptShare` | As above | As `share_agent_script`: answered once you decide. |
| `agents.scripts` | As above | As `list_agent_scripts`. |
| `agents.script` | As above | As `read_agent_script`. |
| `agents.scriptReview` | As above | As `review_agent_script`: answered once you decide. |
| `agents.scriptPropose` | As above | As `propose_agent_script`: the window reads the draft from the store and asks you. |
| `agents.scriptRun` | As above | As `run_agent_script`: the window reads the draft from the store and runs it as `script.run`. |
| `engine.commands` | `{search?}` | As `list_commands`. |
| `engine.execute` | `{command, params}` | As `execute_command`: answered once you decide. |
| `ui.inspect` | | As `inspect`. |
| `ui.screenshot` | | `{png, width, height}`, the picture base64. |
