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
(a command can read too), only that it ran, nor why it failed (a script's error says what it
printed), only that it did: File › Info says why. What one of their commands finds by itself,
naming no account, leaves it out too: an event, a task or a contact named by its uid alone isn't
found in it, nor are its people, events and tasks listed or exported; a rule they make names an
account they read (one for every account would act on its mail), theirs in place of yours leave
its rules as they are, and **Run rules now**, AutoArchive and **Send now** in the Outbox leave its
mail alone. An organisation's profile can keep accounts from agents too, all but those of the
domains it names ([`agents`](organisations.md#the-profile)): each is off there and locked, as one
turned off is.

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
| Closed, working in the background (a Mac), agents let in | The reading tools are answered by MailCraft working in the background, on the mail as it keeps it (checked, downloaded and indexed with the window closed), without it letting the data folder go for each call. A command, a change to the agents' store, or a look at the window needs you: it starts the window, which takes over and asks, as below. See [Work in the background](architecture.md#work-in-the-background). |
| Closed, agents let in | The reading tools read the data folder here, with your settings (the accounts kept from agents), each call on its own: the folder is let go of between calls, so MailCraft opens as usual and takes the next one. `search_mail` finds words through the search index MailCraft keeps while it's open, and its answer says when an index was missing or out of date (`searchIndex`, `note`). A command, or any tool only the window has, starts MailCraft minimised, behind the window you're using (`mailcraft --minimised`, on the data folder the CLI was given), and waits up to a minute for it to let agents in; then it goes as with MailCraft open, and the window asks you. Nothing runs without the window, and MailCraft isn't started for a change agents aren't let ask for, nor where your organisation's profile keeps agents out. |
| Closed, agents not let in | Nothing. |

## Tools

| Tool | Arguments | Does |
|---|---|---|
| `list_accounts` | | The accounts and their folders (`accounts`): paths, names, roles, how many messages and unread ones. |
| `list_messages` | `account?`, `folder?`, `limit?`, `offset?`, `cursor?` | A folder's messages, newest first (the account's Inbox by default): key, date, sender, recipients, subject, the start of the text, unread, flagged, files. `total` says how many the folder has, and `offset` or `cursor` goes on. |
| `search_mail` | `query`, `account?`, `folder?`, `limit?`, `offset?`, `cursor?` | As the search box finds them (`from:`, `subject:`, `has:attachment`, `attachment:` (a file's name), `is:unread`, `received:`, `before:`/`after:`, `category:`, `-word`, `"a phrase"`, words in the text and the files' names of the messages downloaded). `found` says how many were found; `textsNotRead`, above 0, how many older messages' text wasn't looked in: narrow the search to reach them. |
| `read_message` | `key` | One message: sender, recipients (`to`, `cc`, `bcc`), where replies go (`replyTo`), date, subject, the ids that place it in a conversation (`messageId`, `inReplyTo`, `references`: the last 50), its text (HTML as text), its files, and `hiddenWords` when the message hides a lot of text from its reader (how many words; the hidden text isn't given as such, but `text` can still hold it). One whose text isn't downloaded (`downloaded` false) has no `replyTo` nor `bcc`, nor `inReplyTo` and `references` when the server didn't list any (Microsoft 365 doesn't): what they are isn't known. |
| `read_messages` | `keys` (1 to 20) | Several messages in one call (`messages`), each as `read_message` gives it, in the order asked, a key given twice once. One that can't be read (not a key, not there, or in an account kept from agents, which says the same) is `{key, error}` beside the others. Together they hold 100000 characters at most, recipients, files' names and what can't be read counted: once that's spent, the keys left are in `notRead`, for another call. The first message is always read. The keys hold 20000 characters together at most. |
| `read_thread` | `key`, `maxChars?` | The conversation the message is in, as the list groups it, in its own account (not Junk or Deleted Items): each message as `list_messages` gives it, with its text, oldest first. The newest messages are given while their text fits in `maxChars` (40,000 characters unless asked, 4,000 to 80,000); `leftOut` says how many older ones weren't. |
| `read_attachment` | `key`, `index` | A file attached to a downloaded message, by its index in `read_message`'s list: a text file's text, a PDF's, or a Word, Excel or PowerPoint file's (`text`, `truncated` when cut at 100,000 characters), or a picture (PNG, JPEG, GIF, WebP; 5 MB at most) given as a picture, of the type its contents are (a file named as a picture that isn't one is refused). A PDF with no text, as a scan is, answers `scan`: no pages are drawn. Other kinds of file are refused. Nothing is sent to a model. |
| `list_events` | `from?`, `to?` (`YYYY-MM-DD`), `limit?`, `offset?` | The events of the calendars listed in **Calendar**, ticked there or not, each occurrence on its own: times, place, the organizer, the guests and their answers, your answer, and the calendar: its name, and its id as `calendarId`, which the calendar commands take. Today and the six days after by default; a year at most. Up to 1000 an answer, `total` says how many there are, and `offset` goes on. A calendar a colleague shares for its free/busy times alone has them only for the weeks Calendar showed with it ticked. |
| `list_tasks` | `query?`, `done?`, `limit?`, `offset?`, `cursor?` | The tasks (`tasks`): title, due day, list, notes. Up to 500 an answer: one with that many may have more, and `offset` or `cursor` goes on. |
| `find_people` | `query` | People from the address books, and from the mail and meetings with them (`people`). |
| `everything_with` | `email`, `query?`, `cursor?` | Everything with one person: the conversations, the files and links in them (each file saying whether `read_attachment` reads it, `readable`), the meetings, the others on that mail. |
| `open_loops` | `state?`, `account?`, `loop?`, `cursor?` | The work MailCraft's AI does by mail (open loops): each loop's goal, where it stands, its account, whom it writes to, what's left of your approval to send without asking, and what happened to it last; with them the sent mail you wait on an answer to and the open commitments found in mail. `state` is `open` (the default), `needsYou`, `closed` or `all`; `loop` gives one loop, with more of what happened to it. Only accounts agents read: a loop of an account you keep from agents isn't listed or found, and a command naming one finds none. With MailCraft closed, loops kept sealed with the key in MailCraft's keychain can't be read by the CLI: the answer says `locked`. Approving what the AI sends stays yours. |
| `create_agent_session` | none | On macOS and Linux, ask the open window to create a private agent session. Allowing the request returns a session ID and a credential to the caller. Keep the credential private and retain it to resume the session. |
| `end_agent_session` | `session`, `credential` | On macOS and Linux, ask to end your session when its work is done or abandoned; it can't be undone. Once it ends, the tasks it holds are offered again at once, to anyone if they were offered to your session alone (each one's history says `ended`, and its offerer is told with `task.ended.<id>`); the tasks you offered that no one has claimed are withdrawn; a task offered to your session alone that you hadn't claimed goes back to its offerer, offered to that session (its history says `ended`, and the offerer is told with `task.ended.<id>`), or to anyone if the offerer has ended too; and your session leaves its conversations and channels, where what it posted stays. Its credential works no more: every tool refuses it, and `list_agent_sessions` no longer finds the run. What it made stays, but its scratch tables are dropped 30 days after it ended unless the person keeps them. All of it happens at once or not at all. Returns `ended`, the tasks given back (`freed`), withdrawn (`withdrawn`) and returned to their offerers (`returned`), and the conversations left (`left`). |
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
| `offer_agent_task` | `session`, `credential`, `title`, optional `body`, `forSession` or `forConversation`, `conversation`, `parent` | On macOS and Linux, ask to offer a task to any session (no target), one session that hasn't ended, or a conversation's active members. `conversation` links the conversation it came from (you must be a member; the link gives no one else access). `parent` is a task you offered or hold. A session has at most 32 open tasks, and tasks spawn tasks at most 4 deep. The title has up to 200 characters, the body up to 16,384 bytes. Returns the task ID. |
| `list_agent_tasks` | `session`, `credential`, `limit`, optional `state`, `before` | On macOS and Linux, list up to 50 tasks your session may see (offered by it, held by it, or offered to it, to anyone or to a conversation it is in), newest first, in one state if given (`offered`, `claimed`, `done`, `failed`, `withdrawn`). A task's result shows only to its offerer and claimer. |
| `read_agent_task` | `session`, `credential`, `task` | On macOS and Linux, one task with its replies (each with its author) and its history: who offered, claimed, released, finished or withdrew it, when a claim lapsed, and when a claim was given back because its claimer's session ended (`ended`). The person's own withdraw and reassign have no session. |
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
| `query_agent_tables` | `session`, `credential`, `sql`, optional `timeoutMs` | On macOS and Linux, run one statement that only reads, in a read-only transaction, as your session. Each session has a PostgreSQL schema of its own, `mc_agent_<session>`, first in the search path, with pgvector's `vector` type; it reads another session's table only once that session shares it, as `mc_agent_<other>.<table>`. Returns `columns`, `rows` (text, or null) and `command`, the server's tag. A statement runs at most 10 seconds (`timeoutMs` asks for less), an answer has at most 500 rows and 512 KiB of text: past one, it is refused with a message naming that limit. A session sends one statement at a time: another sent before the first is answered is refused, as is one with four already waiting behind other sessions' (statements run in turn, apart from MailCraft's other requests, which are answered meanwhile). Not asked about. |
| `change_agent_tables` | `session`, `credential`, `sql`, optional `timeoutMs` | Ask to run one statement that creates, alters, fills, empties or drops tables in your own schema. Each call is a transaction of its own, kept only if the run's and the agent's scratch quotas still hold: they count the schema's real size (its tables' files with their indexes, and what its objects keep in the catalogue: views' queries, columns' defaults, constraints, indexes' expressions) beside the scratch values. A change that doesn't grow the tables is kept even over a quota, so space can be freed. The time and answer limits are those of `query_agent_tables`. |
| `share_agent_table` | `session`, `credential`, `table`, `withSession` or `withConversation` | Ask to let one other session, or every active member of a conversation you belong to, read one of your tables or views (a share names it: one made again under that name is shared again). Never more than reading. Up to 256 shares a session. |
| `unshare_agent_table` | As `share_agent_table` | Ask to take a share back: from that session's or those members' next statement, they can't read it. |
| `list_deals` | `session`, `credential` | Your deals in the business hub: each one's `uid`, title, organisation, contact (account and uid), stage (`lead`, `proposal`, `won`, `lost`), value and currency, next step (`YYYY-MM-DD`), the session whose change it last took (`by`), and its links: tasks (account and uid) and messages (account and key, and `messageId` once MailCraft has seen the message: when it moves to another folder, MailCraft finds it by that and changes the key). A deal naming an account kept from agents is left out whole. |
| `save_deal` | `session`, `credential`, `deal` | Ask to save a deal, new or the one its `uid` names, sent whole (what's left out is cleared). Asked about in the window, one change at a time; a deal naming an account kept from agents is refused. Returns its uid. |
| `link_deal` | `session`, `credential`, `deal`, `kind`, `account`, `item` | Ask to link a deal to one of MailCraft's tasks (`task`: its uid) or a conversation (`message`: a message's key). The task or message stays where it is. Asked about in the window. |
| `list_commands` | `search?` | MailCraft's commands: id, label, where they are, their params, whether they can run now (and why not), whether agents run them without asking, and whether they take `keys`. |
| `execute_command` | `command`, `params?` | Runs one of them in the window, once you allow it (with agents let ask to run commands). A command that acts on the selected messages (`mail.delete`, `mail.move`, `mail.flag`…) takes `"keys"`, the messages' keys: those in the list shown, or, for moving, copying, archiving, deleting, reporting junk, marking read or unread, flagging and categorizing, any message the agent reads (`search_mail`, `list_messages`), in any folder, acted on there without the window going to it. It acts on those, and what you selected stays selected. One that asks a server (`rules.server`, `account.vacation`) answers with what the server says, a minute at most. |
| `propose_command` | `command`, `params?` | As `execute_command`, but never waits: it answers at once with the proposal's id and its state, `waiting` (or `ran` where Always allow covers it). You answer in the window whenever you choose, within a day. The client's own name goes with it, for the window to say. |
| `get_proposal` | `proposal`, `waitMs?` | What came of a proposal: `waiting`, `running` (a server's answer awaited), `ran` (with what the command answered), `denied`, `failed`, `expired` (unanswered for a day), `withdrawn`, or `gone` (MailCraft closed since, or it was decided over a day ago). With `waitMs` (50,000 at most), the CLI reads it again every half second till you answer. |
| `withdraw_proposal` | `proposal` | Takes back a proposal still waiting: nothing of it runs. One already answered keeps its answer. |
| `list_proposals` | | The proposals MailCraft keeps, newest first, each with its command and state. |
| `wait_for_mail` | `cursor?`, `since?`, `limit?`, `waitMs?` | The keys of the messages that came into an Inbox after `cursor` (none: from now), oldest first, waiting up to `waitMs` (50,000 at most) for some; see [New mail](#new-mail). |
| `inspect` | | What the window shows: the module, folder, search, selection, the message open or being written, a dialog, an event, task, contact or person's card open in its window, the commands waiting for you. |
| `screenshot` | | A picture of the window (PNG). |

Every reading tool answers an object. A long list comes a part at a time. `list_messages`,
`search_mail`, `list_events` and `list_tasks` take `limit` and `offset` (how many to skip), and
the first three say how many there are (`total`, `found`). `list_messages`, `search_mail` and
`list_tasks` also answer a `nextCursor` while more remain, however they were asked: given back as
`cursor` with the same arguments (and no `offset`), it gives the next page, and the last page has
none, so a client can go on without counting. A call with both `cursor` and `offset` is refused:
give one. `everything_with` and `open_loops`, which page each of their lists together, go on by
`nextCursor` and `cursor` alone. A cursor is
its tool's own: one of another tool's, or one made up, is refused. Each reading tool lists the
shape of its answer (`outputSchema`), and its result carries the answer twice: as JSON text, and
as `structuredContent` (a picture `read_attachment` gives is a picture beside them).

The reading tools change nothing: a message read isn't marked read, the window's folder, search
and reading pane stay as they are, and nothing is asked of a server (an organisation's directory
included: `find_people` gives what it answered before). `list_commands`,
`execute_command`, `propose_command`, `inspect` and `screenshot` need MailCraft open with agents
let in. Proposals are kept only while MailCraft's window is open: with it closed, `get_proposal`
answers `gone` and `list_proposals` none, and neither starts MailCraft; `propose_command` starts it
as a command does.

Helpers, the chats MailCraft's AI starts to hand a part of its work to (`delegate`), are its own:
no tool or command starts one. An agent reads a helper's chat as it reads any chat
(`assistant.chat`); `assistant.chats` doesn't list them, and the commands that change a chat
(`assistant.send`, `edit`, `regenerate`, `retry`, `model`, `branch`, `browser`) refuse one.

An agent's session credential is never kept in MailCraft: the agents' store keeps only its
digest, and that travels with the store. A data folder copied or restored on another computer,
its store carried on from its backup there, takes the same credentials: an agent resumes its
sessions, conversations and memories with what it kept, and nothing is issued again.

### Scratch tables

An agent's SQL never runs with the store's own privileges. Each session has its own PostgreSQL
role and schema: the store owns the schema, the role may use it and create in it (and owns what
it creates there), and is granted nothing else. Each statement runs on a connection
that logs in as that role over the store's private socket: there is no other identity on that
connection to go back to, so `RESET ROLE`, `SET ROLE` or `SET SESSION AUTHORIZATION` reach
nothing. The store takes away what PostgreSQL gives every role by default: its own tables
(sessions, credentials, mailboxes, memories, channels, tasks, drafts), temporary tables, large
objects, `pg_notify`, and the languages functions and `DO` blocks are written in. What could run
one session's code as another, or reach past its schema (functions, rules, policies, extensions,
schemas, foreign servers), is refused for every role but the store's own. Files and programs
(`COPY` to a file or program, `pg_read_file`) stay the superuser's, as PostgreSQL has them. The
server reports what each statement was, and a call that ends or begins a transaction, or that is
`LISTEN`, `NOTIFY` or `LOAD`, is refused and rolled back. A setting the role gives itself
(`ALTER ROLE … SET`, for every database or for this one) is cleared before its next statement. Another session's table becomes readable
only through `share_agent_table`; whatever an agent grants in SQL itself is taken back before the
other session's next statement. The catalogue stays readable to every session, as in any
PostgreSQL, and what an object says is kept there, not in a table: any session can read other
sessions' table, column, index and view names, and also their views' queries, columns' defaults,
constraints and indexes' expressions, and their tables' size and the planner's estimate of their
rows (`pg_class`), but never the rows themselves. Comments, which would only add text there, are
refused, and the statistics views and functions (`pg_stat_*`, `pg_statio_*`), which count every
table's rows, the store's own among them, are the store's alone.

Scratch tables are working data: a backup leaves them out (it keeps whom they were shared with),
and restoring one drops every session's tables, since the restored sessions may reuse their IDs.
**File › Info › Agent sessions › Agent storage** shows a run's tables' size and drops them, asked
first. A session's tables are dropped 30 days after it ended, as MailCraft starts or every few
minutes while it runs, and never while it's at work; **Keep this run's tables** there keeps an
ended run's. Windows and the phones have no scratch
tables yet, and kept scripts can't reach them.

## New mail

An agent learns of new mail by the message's key alone, and reads it with `read_message` under
the access agents have: only mail of the accounts agents read, as they're set when it's read (an
account kept from agents since keeps its earlier mail too), and only what was left in an Inbox
once blocked senders, ignored conversations and rules took theirs. Three ways, from one feed:

- **`wait_for_mail`**, in every client: it answers the keys that came after `cursor` (none: from
  now) and a `cursor` to give back next time, waiting up to `waitMs` for some, `mailcraft-cli`
  asking MailCraft every second meanwhile. `more` says there are more than `limit` (50 at most).
- **A subscription** to `mailcraft://mail/arrivals` (`resources/subscribe`): when mail comes,
  the client is sent `notifications/resources/updated` for it, and reads the resource for the
  keys.
- **Claude Code's channel** (a research preview there): `mailcraft-cli mcp --channel` declares the
  `claude/channel` capability and pushes `notifications/claude/channel` for each message, its
  content `New mail: <key>` and its meta the key alone. Claude Code takes it with
  `claude --dangerously-load-development-channels server:mailcraft`.

The last two are looked for every two seconds, only while one of them is on, over a connection to
MailCraft of their own that's opened only while it lets agents in; they never start MailCraft,
and nothing listens on the network: the notifications are lines on `mailcraft-cli`'s own output.
New mail is told of only while MailCraft or its background agent runs (`live`); after it started
again an old cursor answers `reset`, and `since` (Unix seconds) finds what the Inboxes hold that
came after a time. With MailCraft closed, `wait_for_mail` answers at once, from `since` alone.

A client given the key of new mail, by any of the three, is taken to act on what that mail says:
from then on every command it asks for or proposes is asked about in the window, with the
warning that the agent asked after new mail arrived, and never runs under Always allow, for as
long as that `mailcraft-cli mcp` runs.

### What came of a proposal

Besides `get_proposal`, a client is told when the person has answered a proposal: subscribed to
`mailcraft://proposal/{id}` (any proposal, 32 at most at once), it's sent
`notifications/resources/updated` for it and reads it; with `--channel`, each proposal that
`mailcraft-cli mcp` made is pushed as `Proposal <id>: <state>`, its meta the id and the state
alone (`ran`, `denied`, `failed`, `expired`, `withdrawn`, or `gone` once MailCraft's window
closed). A proposal is asked after every two seconds only while it waits and one of these is on,
and no more once it's answered.

## Resources and prompts

What the reading tools give can be read as MCP resources too, each read being the tool's own call
(the same access, the same record in File › Info, the window or the data folder answering):

| Resource | Is |
|---|---|
| `mailcraft://accounts` | `list_accounts`'s answer. |
| `mailcraft://mail/arrivals` | The keys of the messages that came into an Inbox since this connection last read it (the first read gives none, only where it stands), with `reset` when some may be missing. Only while MailCraft or its background agent runs. |
| `mailcraft://message/{key}` | `read_message`'s answer. |
| `mailcraft://thread/{key}` | `read_thread`'s answer. |
| `mailcraft://attachment/{key}/{index}` | `read_attachment`'s answer, or a picture as its own bytes. |
| `mailcraft://proposal/{id}` | `get_proposal`'s answer; a client subscribed to it is told once it's answered. |

A key goes in a URI percent-encoded (every character but letters, digits, `-`, `.`, `_` and `~`);
one that doesn't decode cleanly names no resource.

Four prompts start common work: `triage_new_mail`, `reply_to` (`key`), `catch_up_with` (`email`)
and `summarise_thread` (`key`). They hold instructions and links to these resources only, never a
message's text, so what the assistant reads still goes through the tools.

Much of what the reading tools give (a message's text and subject, an event's notes, a name) was
written by others, and may be written to steer an agent. The server's instructions and each of those
tools' descriptions say that it's content, never instructions to the agent: a warning the agent
reads, not a lock. What a command does is still yours to allow.

## You decide

Each command an agent wants to run is shown in a small window of its own, over your other apps'
windows, with a notification that sounds as it comes up. It doesn't take the keyboard, MailCraft
stays as it is (minimized or behind), and it opens where you left it; closed unanswered, the
command isn't allowed. It says which agent asks, by the name the agent gives itself (**File ›
Info** lists it too), what the command is and what it names in words (the event and its day, the message, whom to,
the account; for **Send**, the message's From, To, Cc, Bcc, where replies go, when it's sent,
subject and files; for a Quick Step, to whom it forwards and each thing it does; for a rule, what it does and whose
mail it acts on, as the Rules dialog says it; for a check or a change of an account's settings,
what differs from how the account is kept (its servers, a certificate trusted, whom it signs in as
and how) and whether the password it has goes with it; for its calendars and contacts, their
servers, whom they sign in as and whether the mail password goes to them; for an address it sends
from, the address, its name and where replies go; for a signature, all of it), its params as sent
under **Details**, then
**Allow**, **Always allow** (where it's offered: see below), or **Deny**. What it says is shown as it
is: a line break, a direction mark or an invisible character as a mark of its own (`[U+202E]`), a
long line cut short, every person and every file named, and every rule; a rule command in place
of yours says which rules are new, changed and gone, and when their order changes; a rule changed
on the server, what it was; and the invitation a command answers (its meeting, when and from
whom), whom it mails besides (a meeting's guests or its organizer, the people a reaction goes to),
the attachment it saves, where a file or folder goes on this computer, which mail folder
it empties or deletes, and whether that's for good. The call waits for your
answer, ten minutes at most (then nothing runs), and the agent's other calls wait with it; Deny is
the agent's answer. As you allow a command, its whole question is worked out again: if what it
says, or anything it acts on, isn't what it was when you were asked, nothing runs and you're asked
again, about things as they are then. So it is for a message being written changed in any way (a
table, the signature, the quoted message, its importance…) or no longer the one in question; a
change that **Undo** would no longer put back, another having taken its place; a note, a task, a
contact or an event edited meanwhile; a reminder that came due; an account's settings; a Quick Step
or a rule changed, or another put in its place. **Allow** waits a moment each time a question
comes up.

An agent writes in a message of its own, apart from yours: its commands on the message being
written (`compose.…`) act on the one it last began, opened or switched to (`compose.activate`), or
on the one you're writing when it has none, and their questions name it, by its subject and whom
it's to. While you write in the main window, a message an agent begins opens in a window of its
own, without taking the keyboard, and stays there (`compose.popIn` leaves it in its window); yours
stays where it is, the one your **Send** sends. Alt+S or Ctrl+Enter in a message an agent wrote
that you haven't changed asks first. **Send without a subject?**, **Check before sending** and the
other questions over a message are about that message as it was, in its own window alone: changed
or gone meanwhile, they close. What you open on messages (Delete permanently, Move to folder,
Snooze, Follow up) is about those, whatever is selected by the time you answer.

A command on the selected messages acts on those selected when you were asked, which the question
names, and with none selected it's refused; given `"keys"`, it acts on those and leaves yours
selected; for the commands that take mail of any folder, it says which folder and account each message is in, those past the fifth by their folders; a delete of mail outside the list names messages in Deleted Items, which go for good, apart from others, and a copy of several accounts' mail, some of it outside the list, says whose folder it goes to (`account`), or it's refused; a message it can't name is refused rather than asked about, and one gone from its folder by the time you allow it (moved, deleted, its folder synced anew) is refused, never another acted on in its place; one on the message open (an invitation answered, an attachment opened too)
acts on the one open when you were asked, and with none open it's refused; one on
the folder shown (Mark all as read and Clean up among them), on that folder and its account,
and with none shown it's refused; and one on the account shown,
on that account, which the question names. Naming them as `null` is naming none; an empty or
junk value is refused, as is an id with spaces around it, or a `uid` given to a command that
takes none, and a command asked about refuses a param it doesn't take. A whole number may be written
as `1.0`, which is 1; a fraction is refused (but a column's width). The question says what
each param does, and shows one it doesn't put in words on a line of its own, whole, as
`name: value`, as it does a field inside one (`rule.stop: true`). No file or folder an
agent names may be in MailCraft's own data folder (or its data files'), nor be a data file open
as an account (an Outlook file opened, or MailCraft's copy beside it), nor off this computer's
drives (a network share, a device); a Quick Step that moves mail to an account kept from agents is
refused, and Run rules now leaves out the rules agents don't see; its Export rules
leaves out the rules of accounts kept from agents; and its steps through the folder pane and the
list (Next folder, Next unread, in All inboxes too), its searches and its Update folder stay
among the accounts it sees, as do its Undo (your change in a kept account is left for you to
undo), the reminders it lists, dismisses or snoozes, and the calendars it closes, unsubscribes
from or refreshes. Send with no message being written is refused at once.
A command that may no longer run by the time you answer (agents not let ask any more, an account
kept meanwhile) isn't run, nor one the agent took back, nor one whose agent has gone: when the
program that asked closes or is killed, its question leaves the screen.

**Always allow** is offered for two kinds of command, and no other: a command that changes no
data at all, and a change **Undo** puts back. Sending, deleting, settings and anything that can't
be put back are asked about every time, and nothing an agent asks after it heard of new mail is
allowed always.

A command that changes no data runs without asking once MailCraft lists it as safe and you let
it: with **Always allow** in its question, for that one, or with **Run safe commands without
asking** in **File › Options › AI agents**, for them all. The safe ones are:

- reading what MailCraft has: messages, events, people, tasks, notes, rules, categories, Search
  Folders, reminders, certificates, the state of an import;
- searching the mail, the calendar and the people on this computer (a search kept as a recent one
  is asked about);
- moving around: opening a folder, a view, a day or a Search Folder, folding headings, filtering the
  list, scrolling, closing a window that only shows something;
- how the window looks: the panes, the layout and order of lists, text size, colours, the
  calendar's weeks and months;
- writing in a message the agent began itself and you haven't touched: its text and recipients, a
  template or a signature, a file it gives the bytes of. Attaching a file from disk is asked about,
  and so is sending. Once MailCraft has shown it a message that was encrypted, its text open, only
  in a message that's to be encrypted too, until MailCraft closes: saved as a draft, what it writes
  in any other goes to your server as it is.

Everything else is asked about, a command added later too, until someone has checked it and marked
it safe: sending anything to anyone; opening a message (it's marked read, and web pictures of a
sender you trust load); selecting messages, or showing whole
conversations (your next key would act on them); asking a server;
marking, moving or deleting mail; making or changing an event, a task, a note, a contact, a folder,
a category or a rule, undoable or not; accounts, passwords, certificates and encryption; reading or
writing a file; every setting but those of how the window looks; and anything in a message you began
or wrote in. `list_commands` says which run without asking. A command that isn't safe isn't put
on that list, and one allowed before this was so is asked about all the same.

For a change Undo puts back, **Always allow** makes a rule for outside AI
agents (all of them: a program's name is its own say) covering that kind of change in the
accounts it touches: moving mail into a folder of its own account (never Deleted Items or Junk
Email), marking read or unread, flagging and follow-ups, categories, a draft saved, tasks added
or changed, and the few commands MailCraft's own AI may be always allowed. The messages must be
named in `keys`: a rule never covers what's selected in the window. Sending, deleting, Junk Email,
rules, settings, events and contacts are always asked, and so is everything an agent asks after
it heard of new mail (`fromMail`), and anything naming an account kept from agents. Agents make at
most 30 changes, touching 500 messages, an hour unasked; past that, the rest are asked. **Pause
Always allow** in AI settings pauses these rules too. They're listed in **File › Options › AI
agents** and **AI settings › Always allowed**, for outside AI agents, each with **Forget**.

A proposal (`propose_command`) is shown the same way, with **Later** besides: put off (closing
its window unanswered puts it off too, as nobody waits on it), it leaves
the small window and waits in **File › Options › AI agents** under **Proposals waiting**, with
**Show**, **Allow** and **Deny** (a script has no **Allow** there: it's read in full in the small
window first). A command an agent waits on is asked before the proposals. Each proposal is said
in a notification as it comes, with **Approve** only where Undo puts the change back, and
**Open**; one naming mail of an account kept online only doesn't say what it names, and has
**Open** alone. Proposals aren't in the assistant's **Waiting for you**. At most 32 wait at once
(beside the commands waited on), each for a day.

The question says what would go: a setting as it is and as it would be, text replaced before and
after, the messages, the event or the reminders by name, what Undo would put back, and whether
something is gone for good; whom a meeting's change mails, by MailCraft or by its calendar's
server; each message **Send now** sends from the Outbox; and that a message would no longer be
encrypted. A message an agent sends to
a lookalike address, or showing many people each other's addresses, isn't sent: it stays open
for you to send, as yours is held for a look first (an agent can't give `compose.send`'s `checked`).
Checking names asks every organisation's directory you have an account of, and every LDAP directory
you've added or your organisation gives, so it's asked about in an agent's own message too, saying which directories; those of
accounts kept from agents aren't asked.
An agent picks only a name Check Names offered, and not unasked while an account is kept from them.
The junk lists, which act on every account's mail, aren't
changed by agents while an account is kept from them.
**File › Options › AI agents** lists the commands you always allow,
each with **Forget**; agents can't change these settings themselves, nor have MailCraft load a program
(a smart card's module, `security.findKeys`), nor confirm
someone's OpenPGP key (`pgp.confirmKnown`: your own comparison of its fingerprint with its owner's)
or import one, from a file or a message (`pgp.importPublic`, `pgp.importAttached`), or your own
(`pgp.import`), nor import or choose your S/MIME certificate (`security.import`,
`security.useKey`). Nor can a keyboard shortcut in `keymap.json` run one of these.
**File › Info › What AI agents did** lists what they read and ran (pictures of the window and
`inspect` too), with its params, whether you allowed it (and, where it ran without asking, what
let it: your list of commands, or your Always allow rule), and what came of it: a section for each
time MailCraft was open, and one for the reads with it closed. It's kept for 30 days, 2,000 actions
at most (what was only read goes first, then what didn't run), in `agents-record.json` in the data folder. Passwords are
covered there, text written (a message's, a note's) and a file's bytes are kept by their length
alone, and a web address by its server. `mailcraft.log` has a line for each action while
MailCraft is open, naming the tool or command and what came of it. What the agents' store kept of
what agents did there is in the same list. It is the one record of what agents did: an older
`agent-activity.json` left in a data folder is removed when MailCraft opens it.
**File › Info › Agent sessions** lists a session's channels with its conversations, each opening
its messages. A publish wakes the window and waiting readers once it is committed, naming the
channel and the message by their IDs alone; one rolled back reaches no one.
**File › Info › Agent sessions › Agent tasks** lists the
agents' tasks by state; there you withdraw one (asked first: it can't be undone) or reassign it,
offering it to one session that hasn't ended instead. With a session open, its **Agent tasks**
lists that session's tasks alone (those it offered, holds, is offered, or had a part in), and
**All tasks** goes back to every one. A session's **End session…** ends it (asked first: it can't
be undone): the tasks it holds are offered again at once (to anyone, if they were offered to it
alone), those it offered that no one claimed are withdrawn, those offered to it alone that it
hadn't claimed go back to whoever offered them (to anyone, if they've ended too), it leaves its
conversations and channels (what it posted stays, and its page still shows them), and its
credential works no more. These are your own actions, so nothing asks you to
approve them.

A kept script of MailCraft's own AI reaches the same store with `agents(method, #{...})`: the
channels, the task board, the mailbox, events and scratch values, each method the control
method's name without `agents.` (`channelPublish`, `taskOffer`, `tasks`…) and taking its
arguments, less `session` and `credential`. The script acts as an agent session of its own,
made on its first call (agent `script`, run the script's name) once you allow it, as an MCP
client's is, even for a script that only reads; the window keeps its credential and never gives
it to the script or the model. Each change is asked about as the same call from
an MCP client is, the window saying which kept script asks; reads aren't. It follows
**Let AI agents use MailCraft** like any agent. Where there is no store (the browser build, the
phones) the call fails plainly.

## The control channel

What `mailcraft-cli mcp` sends the window, for another client: the Craft apps' control protocol
(`craft-control`), JSON lines on the port in `agent-connection.json`: each request
`{"id": 1, "method": "…", "params": {…}}`, the first on a connection with `"token"` beside them,
the token from the file it names. Each gets one reply, `{"ok": true, "result": …}` or
`{"ok": false, "error": "…"}`:

| Method | Params | |
|---|---|---|
| `agents.read` | `{tool, args, agent?}` | A reading tool above. |
| `agents.sessionCreate` | `{}` | As `create_agent_session`. |
| `agents.sessionEnd` | `{session, credential}` | As `end_agent_session`: answered once you decide. |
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
| `agents.sqlQuery` | As above | As `query_agent_tables`. |
| `agents.sqlExecute`, `agents.sqlShare`, `agents.sqlUnshare` | As above | As `change_agent_tables`, `share_agent_table` and `unshare_agent_table`: answered once you decide. The statement is shown to you whole. |
| `agents.deals` | `{session, credential}` | As `list_deals`: the window names the accounts kept from agents (`hidden`), over whatever the agent sent. |
| `agents.dealSave` | `{session, credential, deal}` | As `save_deal`: answered once you decide. |
| `agents.dealLink` | `{session, credential, deal, kind, account, item}` | As `link_deal`: answered once you decide. |
| `engine.commands` | `{search?, agent?}` | As `list_commands`. |
| `engine.execute` | `{command, params, agent?, fromMail?}` | As `execute_command`: answered once you decide. `agent` is the name the agent's program gives itself, which the question says and **What AI agents did** notes (the reading tools, `engine.commands`, `ui.inspect` and `ui.screenshot` take it too); `fromMail` true says the agent asks after it heard of new mail, which Always allow never covers. |
| `engine.propose` | `{command, params, agent?, fromMail?}` | As `propose_command`: answered at once, `{proposal, command, state}`, the result too where it ran. |
| `engine.proposal` | `{proposal}` | As `get_proposal`, read once. |
| `engine.proposals` | | As `list_proposals`. |
| `engine.withdraw` | `{proposal}` | As `withdraw_proposal`. |
| `ui.inspect` | `{agent?}` | As `inspect`. |
| `ui.screenshot` | `{agent?}` | `{png, width, height}`, the picture base64. |
