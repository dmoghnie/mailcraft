# Architecture

This page explains how MailCraft's crates fit together and why they are split this way. It is for
contributors. The rules every change follows are in [`AGENTS.md`](../AGENTS.md); what each version
added is in the [changelog](../CHANGELOG.md).

## How a click becomes network work

On the desktop (`apps/mailcraft`, built on eframe), one user action travels through the layers
like this:

1. `ui-egui` (L6) turns the input into a command.
2. `engine::Session` (L4) runs the command and queues `Job`s.
3. `net::Pool` (L3) takes the jobs and talks to the server over IMAP, SMTP, JMAP, Microsoft Graph,
   EWS, CalDAV/CardDAV or LDAP.
4. The pool writes the results into the local cache (`store`, L1) and sends `Event`s back to the
   session.
5. The UI draws from the session's state.

The app itself supplies the keychain, file dialogs, the system font and the clock.

In the browser (`apps/mailcraft-web`), the same `ui-egui` and engine run over JMAP. See
[The browser](#the-browser-appsmailcraft-web).

## Layers

| Layer | Crate | Depends on | Job |
|---|---|---|---|
| L0 | `mailcraft-model` | — | Pure data and algorithms. `Job` and `Event` live here, so `net` and `engine` agree without depending on each other |
| L0 | `mailcraft-mapi` | — | The DLL Word, Excel and other Windows programs load to send a file with MailCraft (Simple MAPI): starts `mailcraft --attach` with the message; native only |
| L1 | `mailcraft-mime` | model | Parse and build MIME (`mail-parser`, `mail-builder`); turn HTML into text (`html2text`, `html5ever`); read news feeds (`quick-xml`, `serde_json`) and lists of them (OPML) |
| L1 | `mailcraft-store` | model | The local cache: one redb data file per account, or plain files plus JSON; atomic writes; the search index |
| L1 | `mailcraft-print` | — | Messages as PDF pages, laid out as they're read (tables, backgrounds, pictures, links), with an embedded TrueType font |
| L1 | `mailcraft-pst` | — | Outlook data files (MS-PST): read them (wasm-safe), add to them and write new ones |
| L1 | `mailcraft-smime` | — | S/MIME (RFC 8551) on RustCrypto, with keys behind a `PrivateKey` trait; wasm-safe |
| L1 | `mailcraft-pgp` | model | OpenPGP (RFC 9580) on rPGP: keys and their self-signatures, signing, encrypting, decrypting, verifying; Autocrypt headers; inline PGP blocks; wasm-safe |
| L2 | `mailcraft-keys` | smime | Keys on smart cards (PKCS #11), in the macOS Keychain and in the Windows certificate store; native only |
| L2 | `mailcraft-jmap` | model, mime, store | JMAP, async over a two-method `Http` trait; wasm-safe |
| L3 | `mailcraft-net` | model, mime, store, pst, smime, pgp, keys, jmap | All network and `.pst` I/O; native only; TLS through `rustls` |
| L4 | `mailcraft-engine` | model, mime, store, print, smime, pgp | The sans-I/O `Session` and the command registry; wasm-safe |
| L5 | `mailcraft-mobile` | engine | The phone apps' core: a [Crux](https://github.com/redbadger/crux) app over the `Session`, whose view model the Android and iOS shells draw; wasm-safe |
| L6 | `mailcraft-ui-egui` | engine | The egui interface; platform services behind traits; interface languages |

- `cargo xtask layers` enforces this table: `egui` appears only in L6, and network crates only in
  `net`.
- `cargo xtask wasm` builds every crate except `net`, `keys` and `mapi`, plus the web app, for `wasm32`.
- `jmap`'s `Http` trait is served by `net`'s HTTP client on the desktop and by `fetch` in the
  browser.
- `net` covers IMAP, POP3, SMTP, JMAP push, Microsoft Graph, EWS with NTLM (Windows sign-in over
  HTTP, and over IMAP, POP3 and SMTP when an account asks for it), CalDAV/CardDAV, ManageSieve,
  LDAP (looking people up), HTTP, DNS and OAuth. It also holds the log file (`logfile.rs`,
  `mailcraft.log` in the data folder), which the desktop app and the phone library both write.
- The mail protocols' clients are MailCraft's own (IMAP with `imap-proto`'s parser), over one
  connection layer, `net/src/stream.rs`: TLS through rustls, and one check of a server's
  certificate, in the handshake, for every protocol. SMTP used `lettre` until 0.43: its strict
  reading of replies (#309) couldn't be fixed from outside it, and it checked certificates only
  after its own handshake.
- `keys` and the phone library `apps/mailcraft-mobile` are the crates with `unsafe`. Each denies
  it; in `keys` only `windows/cng.rs` and `macos/sec.rs` allow it, in the phone library only
  `android.rs` and `ios.rs` (the exported entry points, and the C strings iOS hands over). `mapi`
  has only its two exported names marked so, and no `unsafe` block.
- News feeds are read by MailCraft's own small parsers (`mime/src/feed.rs`) over `quick-xml`, not
  `feed-rs`: a feed is hostile input, and `feed-rs` has no limits on items, text or nesting to set,
  reads into its own model that would be copied into messages, and brings `jiff`, `uuid`,
  `siphasher`, `mediatype` and an older `quick-xml`, where MailCraft keeps its own dates.
- `.pst` files (Outlook data files) go through MailCraft's own crate, `pst`, written from
  Microsoft's published [MS-PST](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-pst/)
  specification. It reads both formats (Unicode and the older ANSI), adds to files and makes new
  ones, and holds only what MailCraft uses.
- **Portable crates start no threads.** Slow window work, such as decoding pictures and video
  frames or parsing the open message, goes through `Services::background` to a *lane*: a named
  queue of background jobs. The desktop runs one thread per lane
  (`apps/mailcraft/src/desktop/lanes.rs`) and runs each job under `catch_unwind`. The browser and
  the tests run a lane one step per frame.

## Source layout

Code is split by topic. `foo.rs` sits beside a `foo/` folder and declares its pieces; there is no
`mod.rs`. A big type keeps one `impl`, continued across files. The size limits are in `AGENTS.md`,
and `cargo xtask sizes` enforces them.

| Where | What |
|---|---|
| `engine/src/session.rs` + `session/` | `Session`'s state, with its `impl` continued per area (`opening`, `changing`, `writing`, `searching`, `accounts`, `organize/`…) |
| `engine/src/cmd.rs` + `cmd/` | The command registry; each area returns its own commands |
| `ui-egui/src/app.rs` + `app/` | `MailApp`, the window |
| `ui-egui/src/panes/`, `dialogs/`, `reading/`, `rich_edit/`, `look/` | Panes; dialogs; the reading pane and compose; the editor; theme and icons |
| `net/src/protocols/`, `exchange/`, `data_files/`, `fakes/`, `worker/` | Protocols; Graph, EWS and NTLM; `.pst` files; test servers; the worker pool |

## Transports

- Mail syncs over IMAP with SMTP, POP, JMAP, Microsoft Graph or EWS. All of them use the same
  `Job`s and `Event`s.
- JMAP, Graph and EWS name messages with strings. `jmap::State` maps those to IMAP-style numbers,
  so the engine and the local cache only ever see IMAP-style keys.
- Calendars and contacts sync over CalDAV and CardDAV. Automatic replies use ManageSieve.
- An LDAP directory is no account: people are looked up in it, never synced or kept, through the
  same lookup as Exchange's and Microsoft 365's directories (`session/pim/directory.rs`). Its
  client is MailCraft's own (`net/src/protocols/ldap.rs`): `ldap3` brings an async runtime and a
  TLS set-up of its own, and panics on some malformed answers. It shares Kerberos and NTLM with
  Exchange's client, tied to the TLS connection, or signing and sealing what follows where there's
  none. The servers a directory names are asked only once the user, or the organisation's
  profile, allows each.
- Some accounts have no server, such as the sample mailbox, an opened `.pst` file or the news
  feeds followed. These are *local* accounts: the pool applies their changes straight to the
  local cache.

## MailCraft's own AI

- **Where it lives.** The session's `ai` module (`engine/src/session/ai.rs`) keeps what the
  person set up (`Prefs::ai`: model profiles, which one does each kind of work, how far each
  account's mail may go, the local-only switch), words each question and records it. It queues
  `Job::Ai`; `net/src/worker/ai.rs` reads the profile's key from the keychain and asks on a
  thread of its own, at most four at once; `net/src/protocols/ai.rs` speaks the three wire
  formats, with the tools a model may call, and reads an answer whole or streamed as it's
  written (`ai/streamed.rs`: the server-sent events OpenAI's and Anthropic's formats stream, or
  Ollama's JSON lines, its growth sent on as `AiDone::Part` every 80 ms at most). A question
  whose server was busy (429, Anthropic's 529 or its `overloaded_error` in the stream), failed
  on its side (5xx), or timed out or cut
  the connection is asked again, up to three times (`ai/again.rs`), unless some of its answer
  came: after as long as the server asked (`retry-after`, OpenAI's `retry-after-ms`, or when the
  rate limit it ran out of fills again: `ai/again/wait.rs`), or else 2, 4 and 8 seconds, each a
  quarter more or less by a hash of the question (no clock), never past a minute of waiting in
  all; a server that says not to (`x-should-retry`), or a 429 for credit or a spending limit
  used up, isn't asked again. Still failing, it goes to the profile's fallback, then to the
  person (`assistant.retry`, Retry answer: an answer stopped as it came is kept as a version).
- **Three formats cover the servers.** OpenAI's Chat Completions is spoken by OpenAI, xAI, Mistral,
  OpenRouter, Groq, DeepSeek, Gemini's compatible address and the local servers (Ollama, LM
  Studio, llama.cpp); Anthropic's Messages is the second. Ollama's own (`/api/chat`) is the
  third, because only there is the server told how much the model takes in (`num_ctx`, from the
  profile's context): through its OpenAI-compatible address Ollama keeps to the server's own
  (4096 tokens in some versions, unless set) and can drop the start of a longer question without
  a word. It's asked to refuse one still too long (`truncate` and `shift` off) rather than cut it.
- **Prompt caching.** Each step of an assistant's reply sends the whole chat again. Anthropic's
  format marks the instructions, and a chat that goes on at its last turn (`cache_control`, two
  of the four marks the API takes; `ai/anthropic/caching.rs`), so a step reads the last one's
  question from the provider's cache; OpenAI caches a question's start by itself, and its own
  server is given a key for it. The chat's start is sent byte for byte the same from a step to
  the next (no clock in the instructions, what compaction left out kept out), or nothing is
  read back. What each answer read from the cache and wrote to it is counted apart
  (`AiAnswer::cache_read_tokens`, `cache_write_tokens`), for the budgets and prices.
- **Why not the `genai` crate.** It is async on tokio and reqwest, with TLS of its own: it would
  bring a second HTTP stack that bypasses MailCraft's certificate rules (`net/src/stream`), and a
  runtime the worker threads don't need. The three formats, tools and streaming are under a
  thousand lines over `net::http`.
- **MCP servers** the person adds, whose tools MailCraft's AI calls, are reached by
  `net/src/protocols/mcp.rs`: a program MailCraft starts (JSON-RPC over its input and output, a
  message a line, each way on a thread of its own so a wait ends) or a server on the web
  (Streamable HTTP: each message posted, its answer JSON or server-sent events; https, or http
  to this computer). `Job::Mcp` lists a server's tools, calls one or closes its connection;
  `net/src/worker/mcp.rs` keeps one connection for each server (a program left running between
  calls, ended as its connection goes), does at most four pieces of work at once, and reads a
  server's key from the keychain. A server on the web that asks for a sign-in is signed in to
  by `mcp/sign_in.rs` (MCP's authorization): its 401's challenge names its metadata (RFC
  9728), which names its authorization server, whose metadata (RFC 8414) must name itself and
  take PKCE's S256; MailCraft registers there for its redirect (RFC 7591, no secret of its
  own) and signs in through `oauth.rs`, the tokens asked for the server alone (`resource`,
  RFC 8707) and the redirect's `iss` checked (RFC 9207). The keychain keeps the tokens under the
  server's key; the server's settings keep how to renew them (`McpOAuth`), and the pool renews
  the access token as it runs out, keeping the refresh token it turns over to. Written by
  hand, as the model formats are: the `rmcp` crate is async on tokio. The engine keeps the servers (`AiPrefs::mcp`, `session/ai/servers.rs`) and
  what each listed (`mcp-tools.json`, read when first wanted), so tools are found without
  starting every server; `mcpServer.*` adds, changes, turns on and off, lists again and removes
  them, and `mcpServer.signIn` signs in to one. Adding or changing a server, or turning one on,
  starts a program, and signing in uses the person's own account: the person's to do alone,
  never an AI agent's, even one let to ask to run commands (`agents::PERSON_ONLY`).
  A script calls them
  (`script/mcp.rs`): `find_tools` ranks what was listed for a query's words by BM25F, as the
  mail search ranks messages (`mcp/found.rs`: a tool's name and title weigh more than what it
  does), and `mcp(server, tool, args)` calls a
  tool the person always allows (`mcp/trust.rs`: an Always allow rule for that tool of that
  server as it stood, `Allowable::McpTool`; what the server says of it, `readOnlyHint`, grants
  nothing), the script waiting for its answer as for
  a message (`Wait::Mcp`); any other is proposed, as a script's changes are, and called once
  approved (`mcp_approve`). A kept script waits at the proposed MCP call, then resumes with the server’s answer. It
  calls only a server every account the model reads lets its mail go to
  (`AiPrefs::allows_server`: one elsewhere than this computer or its network only where mail
  may go to any model). Each call is recorded as a question is: `MCP tool`, the server, the
  tool and the sizes. A model that may not run scripts reaches them too (`mcp/direct.rs`):
  `find_tools` and `call_mcp_tool` are tools of the chat wherever a server may be called, under
  the same rules; a call the person always allows waits for its server's answer (`mcp_reads`),
  and any other is proposed (one the server says may change something, never under a skill
  that only reads). A run arriving mail started calls none.
  While a tool runs, a server may ask MailCraft in turn, as far as the person lets it
  (`McpLets`, told to it as the connection is made, so one let nothing hears of neither):
  `net/src/protocols/mcp/asks.rs` reads what it asks into an `McpAsk` within caps (at most 32
  text turns and 128 KB, an answer of at most 4096 tokens; a flat form of at most 16 plain
  fields and a message of 2,000 characters, never one that opens an address) and refuses the
  rest. A web server's events are read as they come (`mcp/web.rs`), so one that waits for the
  reply before it answers the call is replied to by a post of its own. The pool sends the
  question to the engine as `McpDone::Asked` and the call's thread waits for `McpWork::Answer`
  by the ask's id, outside the server's lock (2 minutes for a model, 10 for the person; then a
  refusal, or the form put aside), the call's own wait made longer by that time. The engine
  (`script/mcp/asks.rs`) answers a model's question only for a server let ask (`McpSampling`:
  off at first, local models, any model), with the model for quick decisions or the first of
  its fallbacks every account in the chat lets the mail go to, and every account whose mail may
  go to that server at all (it may have kept what another chat gave it), a local one alone for
  a server let ask those (its fallbacks too); counted against the model's budgets and the chat's reply,
  recorded as `MCP sampling for <server>` with its sizes, and given back to that server alone.
  A form a server asks the person to fill in (`script/mcp/forms.rs`) waits only in a chat the
  person began, for a server they haven't stopped asking them (`McpServer::ask_person`, on at
  first): never in an automation's run, one arriving mail started or a loop woke, nor in the
  background process (`Session::assistant_unattended`), where it's put aside at once. The window
  opens it in a dialog as it waits (`dialogs/ai/elicit.rs`, through `dialogs/frame.rs`) and closes
  it once the server stops waiting; Send, Decline and Cancel (or Escape) answer through
  `assistant.mcpAnswer`, the person's alone (`agents::PERSON_ONLY`), which checks what was typed
  against the form (`mcp_form_checked`) before it goes back to that server. A chat stopped or
  deleted lets go of both: its forms put aside, its servers' questions to models stopped and
  refused (`mcp_asks_let_go`).
- **The tools told.** A question carries a small core of the assistant's tools (finding and
  reading mail, the plan, recall, skills, the MCP servers' own search and scripts) and
  `load_tools`, whose description lists the others by name with a line on each
  (`assistant/tools/deferred.rs`, as harnesses with a tool search defer tools). One the model
  loads, or calls by its name, is told from its next step on, for the rest of the chat; what's
  loaded is read from the chat's calls. Loaded tools come after the core, in the order they
  were loaded, so the start of each question stays what a provider cached. `change_rule` is
  loaded with `add_rule`, whose schema says the conditions and actions both take.
- **Files it makes.** `make_file` (`assistant/tools/made.rs`) writes a CSV file or a workbook
  from sheets of rows, a Word document or a PDF from a title and blocks (`mime/src/outgoing/made/`;
  the PDF through `mailcraft-print`, `cmd/printing/made.rs`), within caps on cells, blocks and
  bytes, and never with a formula from what it's given. It runs at once: the file is kept in the
  chat (`Chat::files`, base64 in its sealed file, at most 20 files and 20 MB), deleted with it,
  and leaves only as the person saves it (`assistant.saveFile`) or approves a message carrying it
  (`write_message`'s `files`; `forward_files` copies a file of mail the chat may read from its
  source). A loop's message with files is always asked (the gate's `Why::Attachments`).
- **The record.** Each question is recorded before it goes (`ai-log.json`, saved as the jobs are
  taken): when, what for, which profile and server, whose mail, and its sizes; never what it
  said. The newest 500 are kept.
- **A model's settings and budget.** A profile's temperature and how much it thinks go with each
  question, told each server in its own words (`net/src/protocols/ai/`): a Claude model as its
  generation takes it, read from its name (`ai/anthropic/thinking.rs`: the newest refuse to be
  told not to think, and are asked for a summary of their thinking, which they'd send empty),
  and never a temperature, which no model takes in Anthropic's API since version 2026-10-21. A
  Claude model's thinking comes signed; it's kept with its turn (`AiTurn::thoughts`) and sent
  back unchanged where it came among what was said, as the API asks of a model that thinks
  between its tool calls. It's bound to the chat's start as it was sent then: once a compaction
  sends that start otherwise, the thinking from before is forgotten (`exchange.rs`, `compacted`),
  as the newest models refuse it; thinking a server refuses all the same (a 400 naming a
  thinking block) is left out and the question asked once more (`net/src/protocols/ai.rs`).
  Its budgets, for a
  calendar month and for a day, are in tokens, as its server counts them, or a token for every
  three bytes where it doesn't (`session/ai/budget.rs`, `ai-usage.json`); what it read from its
  provider's cache and wrote to it is kept apart, and counted at the cache's prices beside the
  price read (a token from a cache that costs a tenth counts a tenth). Where the person gave
  its prices (never looked up; a cache's left out is the price read), what its answers cost is kept beside its tokens, in millionths of
  their currency so sums don't drift (`budget/money.rs`), against limits for a month and a day; a
  profile that has used any is passed over in routing (`AiPrefs::route` takes the ones spent, and
  which limit each used) for its fallback, and the assistant's chat that names it is refused. A
  reply of the assistant also stops at what its model's profile allows one reply to cost, as at
  its steps (`assistant/trace.rs`). Each answer is also kept in a history by day, profile and
  feature (what its question was for: chat, automations, triage, spam check, rules, writing…),
  with its tokens, those its server read from its cache, and its cost, for 13 months
  (`budget/history.rs`, `ai.spending`, AI settings › Spending).
- **Standing instructions** (`settings/instructions.rs`): what the person writes once, for every
  account and for one account's mail, goes first in what the assistant (its automations too),
  drafted replies and rewriting are told, the same each time so a server's cache of what it
  read keeps it; an account's own go only to a model allowed its mail. Kept in
  `ai-instructions.json`, sealed with the chats' key; the assistant proposes a change with
  `change_instructions` (`assistant/changes/instructions.rs`).
- **Needs me** (`session/ai/triage/needs_me.rs`): once turned on, mail arriving in an Inbox
  (`note_new_mail`, past blocking and rules; never bulk mail) waits its turn for the decision
  model, four questions at a time, and is marked by its YES or NO (`ai-needs-me.json`, the
  newest 2,000). A message answered no longer needs the person; nothing goes to the server.
- **The spam check** (`session/ai/triage/spam_check.rs`): a long job the engine keeps, not the
  model, since a mailbox is bigger than any model's context and a script keeps nothing between
  runs. The mail in the folders chosen (every Inbox whose mail may go to the decision model;
  never Junk, Trash, Sent or Drafts) goes newest first, ten messages a question to the decision
  model, which answers to a JSON schema; two questions at a time. Mail from people the person
  knows, has written to or answered, and flagged mail, is passed over without asking. Where it
  got to, and each message checked by its Message-ID, is kept in `ai-spam-check.json`, so it
  goes on after a restart (while it runs, every half minute at most: what it checked can number
  a hundred thousand; what it found and a change of state at once). The messages still to look
  at are listed once and taken from in turn, not looked for again each question; a failed
  question or a model's limit pauses it, saying why. What looks like spam waits with the
  model's reason, nothing moved until the person chooses (`ai.spamFound`). With search by
  meaning on, the messages likest the account's Junk go first (`spam_check/likeness.rs`): Junk
  isn't embedded by the pass, so its newest two dozen are, once a check, and the mean of their
  vectors is searched for.
- **The digest** (`session/ai/digest.rs`): the Inboxes' mail of the last hours (a line each:
  sender, subject, its marks, its preview) and the sent mail nobody answered go to the chat
  model, for the accounts it may read. Asked for, or made from `tick` on work days at the
  work hours' start (and end), once, up to four hours late; the last one is kept
  (`ai-digest.json`) and one made by itself is announced (`take_digest_ready`).
- **Keys stay out of errors.** What a server says is quoted with the key blanked out, before it's
  cut short; an error of the network layer that quotes a server's words (a status line it
  couldn't read) and holds the key, or the start of it, says less instead.
- **The assistant** (`session/ai/assistant/`) chats with a model that has tools. Those that read
  run at once; finding goes through `rank_aside` (`session/searching/aside/ranked.rs`): a query's
  plain words ranked by BM25F (a message needn't have every word; the subject, the names and the
  files' names weigh more than the text; how rare a word is counted over every message searched;
  the best 200 weighed again by the index's kept text, how often each word is in it against its
  length), the rest of the query filtering with the window's matching (`aside.rs`: over the
  summaries, each account's index and the sources downloaded), without its list, selection or
  search. A query with no plain words lists the newest first. `grep_messages` goes through
  `grep_aside` (`aside/grep.rs`): a regular expression (the `regex` crate, whose time grows only
  with the text, its compiled size capped) over each message's subject, people, kept text and
  files' names (the source, read as the index reads it, for one not indexed yet), the newest
  first, at most 64 MB of text a call, saying where the next goes on from (a `cursor`, how many it looked through, or `before:`). `find_messages` pages the same way, its `cursor` how many it gave before, up to the thousandth (by words and meaning together, only as far as the two are ranked), past which it says to narrow the search. `read_thread` (`looking/thread.rs`) reads the conversation a message is in, oldest first, worked out as the list works one out over its account's mail that could be in it (not Junk or Deleted Items, so the person's replies in Sent Items are in it), the newest messages while 40,000 characters hold them; `read_file` (`tools/files.rs`, loaded when wanted) reads one of a message's files by the number `read_message` lists, through `mime::file_text` (`FileCaps::TOOL`: 64 MB, 300 pages), a PDF by its pages each after a `--- page N ---` line, a long text a piece at a time (`offset`, `next_offset`); it's mail as its message is (the account's setting, the chat holding its account, fenced as data, the message counted for an open loop's own-conversation check), and a picture or a scan says it has no text; `everything_with` (`looking/person.rs`) gives what MailCraft's MCP server's tool of that name gives agents (`Session::person_activity_in`), from the accounts the chat's model may read, as capped text. A change is a proposal: made only once the person approves it, checked
  again then, on the messages it names (never the selection), and undone with Undo; a message it
  writes opens to be sent. One proposed beside a find or a read is put off (`RunState::PutOff`,
  no card), for the model to propose again with the rest, so a request's changes are approved
  together.
- **Always allow.** `engine/src/allowing.rs` holds, with no I/O, which changes MailCraft's own AI
  may make unasked: rules the person makes (`assistant.allow`, in `PERSON_ONLY`), each one kind of
  change Undo puts back, its accounts, and chats or one automation by name, and the verdict in a
  fixed order (paused, started by arriving mail, reversible, permitted, within the run's caps,
  covered). `allowing/reach.rs` says which commands the assistant could ever reach
  (`CommandSpec::reach`: reads, undoable or lasting, kept honest by guard tests over the whole
  registry). After the put-off step, `make_calls` makes what a rule covers
  (`assistant/changes/allowing.rs`); every change made, approved or not, is kept in the chat's
  changesets with its serialized Undo records (`changes/changeset.rs`), sealed with the chat, so
  `assistant.undoMade` and `assistant.undoRun` put it back after a restart too, best effort:
  mail moved on since isn't forced back, and is said. Those made unasked stay off the window's
  Undo list. An event, a contact, a task or a note it adds or changes
  (`session/ai/assistant/pim_changes/`) is made as the window's forms make one
  (`cmd::event_from`, `card_from`, `task_from`), in an account its model may read; what it
  changes or deletes is named as the chat found it. It invites and tells no one: a meeting with
  others is left to the calendar (but for its reminder, the person's own), as is the time of an
  event that repeats. A model asked about a chat must be allowed every account whose mail
  is in it (`AiPrefs::allows_all`), its fallbacks too. What a model takes in
  (`AiProfile::takes_in`) is the person's number, else what its server said when the profile
  was saved, tested or first asked in a run (`asking/limits.rs`: Ollama's `api/show`, llama.cpp's
  `props`), never past what the server takes. A chat that fills the share of its
  profile's context it's compacted at (`AiProfile::compacts_at`, 80% unless set; a token for
  every three bytes and a few for each message, raised up to threefold when the server counted
  more of the last question, `Chat::counted`) loses what tools read early on, what they found
  still named, then its oldest turns, what those asked, found and decided said in a ledger made
  from the chat (`ledger.rs`), down to 30 points below that share. What it left out is kept
  (`Chat::compacted`) until the chat fills the share again, so the start of what its model is
  sent stays the same and a server that reuses what it read before reads only what's new
  (`context/compaction.rs`). Turns newly left out are first summed up by a model
  (`context/summary.rs`): the decision model, or along its fallbacks the first every account
  whose mail is in the chat lets it go to (the chat's own when no decision model is chosen), is
  asked, recorded as `assistant summary`, with what each turn said (the model's own answers,
  totals and plans the ledger can't keep), the summary before them and their ledger; the
  chat's question waits for it (Stop lets it go), and what it reads and costs is the reply's. The summary is kept with the chat
  (`Chat::summary`, with a fingerprint of the turns it covers, so an edit before them leaves it
  aside) and told in the ledger's place, in the same room, the same each time. With no model
  allowed, or when the question fails, the ledger is told, and those turns aren't asked about
  again that run. One reply to what the person says
  takes at most 24 steps, 2,000,000 tokens, and the minutes its model's profile allows since
  they last said or decided something (`AiProfile::reply_seconds`: as set, else 30 for a model
  on this computer or its network, 15 for a cloud provider's); the same search twice in one
  reply isn't run again (`Chat::searched_before`). The model is told these limits in its system
  prompt (the same each time), and once one nears (four steps left, or three quarters of its
  tokens, time or cost used) what its tools give back ends with how much is left
  (`exchange/limits.rs`). At its steps, tokens or time the calls past it aren't made and it's
  asked once more, its tools still offered so what was read before is read again as it was, to
  sum up what it found and did and what's left; that answer ends the reply (a tool it calls then
  isn't made). At its cost it stops at once, as summing up would cost more. The model is told to go through many
  messages with one script, or without scripts to say that one could; how each went (its questions, steps, tools by name and outcome, tokens, how it
  ended), and each step (its question's model, time, tokens read, cached and written, cost and
  outcome; each tool's arguments by name, kind and size and the size of what it gave back,
  `trace/steps.rs`), never what was said, is kept 30 days in `ai-trace.json` (`trace.rs`,
  `assistant.trace`). Stopped as it's written, what came of an answer is kept
  (`ChatTurn::stopped`) until it's asked again. The model keeps a plan of a task of several
  steps with `update_plan` (`exchange/plan.rs`): a checklist of at most 12 items, each pending,
  in progress or done, each update in place of the last. It changes nothing of the person's, so
  it's never a proposal, nor a find that puts a change beside it off; it's kept on the chat
  (`Chat::plan`, with the turn that wrote it), shown above that reply, and never in the record
  or the log. Each tool's contract is tight as the model is told it (`tools/contract.rs`): no
  field past those its schema names, and a call as an example; `run_script` tells of a kept
  script's HTTPS requests and its browser only where the person turned them on.
- **The web** (owner decision 11): `web_search` and `fetch_page` (`assistant/tools/web.rs`),
  told once the person turns them on (`ai.webSearch`, `ai.webFetch`, `settings/web.rs`) and
  loaded when wanted, their descriptions fixed so the cached start of a question changes only
  with a switch. A search goes to Brave Search or Tavily (`net/src/http/web.rs`), its key read in
  the worker from the keychain under the provider's own name (`web-brave`, `web-tavily`), so a
  search never sends another's key; the answer is read as hostile JSON, at most 20 results of
  1000 characters each, and a key never shows in an error. A page is fetched over HTTPS alone
  (an `http` link tried as `https`), every hop through `stream::tcp_public` and against the
  domains blocked for scripts, at most 5 redirects and 5 MB; HTML comes back as text with its
  links, plain text in its character set, a PDF through `pdf_text`. The engine refuses a call in
  a run arriving mail started (`mail_started.rs` withholds both), in a chat holding mail of an
  account not let go to any model (any mail while only local models may be asked; none, it
  may), for a link not word for word in the chat (the person's words, or what a tool reading
  mail, the calendar, people or the web gave unasked: never a script's output or a tool
  repeating its input), and past 10 searches or 20 pages a reply.
  What comes back is fenced off as data, a page given 20,000 characters at a time (the rest by
  `offset`, from the last 8 pages kept while MailCraft runs). The record keeps the host,
  purpose, sizes and outcome, never the query, path or page.
- **Scripts** (code mode, `session/ai/assistant/script/`): a model the person lets
  (`AiProfile::scripts`) gets `run_script`, a script in Rhai (MIT or Apache-2.0, through a fork
  pinned in `[patch.crates-io]`: `compact_str` in place of `smartstring`, and a limit on how deep
  arrays and maps nest) whose functions are the tools that find and read, giving data rather than
  text. Each call is the tool's own, with its checks, and shows under the script's card
  (`ToolRun::part_of`). A run is replayed: the script runs from its start against what its calls
  were answered so far; at the first call not answered it stops (a non-catchable error), the call
  is made, and it runs again, so a read of a message still to download pauses it
  (`Assistant::scripts`) until `Event::Body`. Only the run that ends is heard. Bounded in calls,
  operations, sizes, variables, and depth of calls, expressions and data (measured on a 1 MiB
  stack); no `eval`, modules, clock or custom syntax; each run in `catch_unwind`. A change it
  calls for is proposed (at most 20), the script told so: the run keeps what it was called with
  (`ToolRun::input`), kept with the chat, to make it from once approved after the script
  ended (a script that fails withdraws them), and the model is told what became of each with
  what the script came to. `ask(question, text)` (`script/asking.rs`) asks the chat's model a
  question of its own, without tools or the rest of the chat, its text cut to what the model
  takes in, recorded as `assistant script`; at most 20 a script. `ask(question, text, schema)` asks with a
  JSON Schema (`asking/schema.rs`): made one each server's structured output takes (every object
  closed and each property required, no `$ref`; one that isn't an object's asked as its `answer`),
  and the answer read as JSON and checked against it before the script gets it as data. The script waits for the
  answer as for a download, and a chat stopped or deleted lets the question go. The model's
  call ids never hold a `#`; the script's calls are `{script}#{n}`. Kept scripts
  (`script/kept.rs`, `ai-scripts.json`, starting with MailCraft's own) are each a function's
  body taking the map `params` (each thing it takes with its JSON type and whether it's needed, `script/contracts.rs`: its tool's schema, checked as it's called): every script gets them as functions (compiled apart, their
  functions alone merged in, so nothing outside one runs), and a model that may run scripts as
  tools of their own, run as `run_script` is. The assistant proposes a new script with `keep_script` and a free name.
  In a new chat, `inspect-script` reads one saved definition and its revision by name. The assistant
  supplies that revision, the updated definition and `replace: true`. A stale revision requires a fresh read,
  but for a script the chat kept itself: while what's kept is what its own last approved `keep_script` gave
  (`kept/proposing.rs`), no one else changed it, and the edit needs no revision.
  Both paths check that the code compiles and require approval. An edit preserves the script’s
  pin and enabled state. Options and the `script.*` commands also support pinning, editing,
  disabling and deleting scripts. A pinned script must be unpinned before deletion. `script.run`
  (`script/agents.rs`) runs one at once for the CLI, reading every account
  (`AiProfile::agent`) and changing nothing. `check_script` (`script/check.rs`) compiles a script
  and runs none of it. Rhai's compiler stops at its first error, so the check also reads the
  script by its words and marks for the habits of other languages (`check/scan.rs`: `null`, `?:`,
  `=>`, named arguments, types, escapes), each said with its line, column and what to write
  instead, and compiles it once more with those mended for the first error past them. A script
  that doesn't compile as it's run or kept is told the same places. The examples `run_script`
  shows are constants that tests run.
- **A model per kind of work in a chat** (`assistant/exchange/switching.rs`, `AiTask::Scripting`):
  where a model is chosen for scripts and the browser, a reply's first step that calls
  `run_script`, `check_script`, `keep_script`, a kept script or a `chrome_` tool hands the reply
  to it: that step's calls are made for it, their first card says so (`ToolRun::next_model`, its
  name and its server), and it's asked from then on, until the model answers without calling a
  tool or a reply begins again (`Assistant::scripting`, cleared with the steps' count). It's
  chosen as any task's model is: along its fallbacks, the first within its budget that the
  chat's mail may go to, else the chat's own goes on. The chat reads the same accounts either
  way: the model takes over only where every account the chat's own model may read may go to
  it too, and it reads no other (`AiProfile::only_accounts`). A script hands over only to a
  model that may run scripts. A helper keeps its model.
- **Helpers** (`assistant/exchange/helpers/`, owner decisions 9 and 13): `delegate`, a deferred
  tool, hands a self-contained part of a reply to a helper, a chat of its own (`Chat::helper`,
  `HelperOf`) linked to the call that started it, hidden from the chat list and deleted with its
  parent. It asks the model for quick decisions unless the chat model names another, along its
  fallbacks to the first that may have the mail it needs. It reads the accounts its parent may
  read, narrowed as asked, that its own model may have (`AiProfile::only_accounts`, checked
  in `AiPrefs::allows` like a plugin's narrowing), and calls only the tools fixed as it starts:
  never `delegate` (depth 1), a loop's tools, commands, scripts, skills or writes to memory
  (`tool_call` refuses any other by name). Two work at once in all chats, six a reply, started
  from a pump outside the parent's calls while fewer than three questions wait (the network
  takes four). Its answer comes back to the call cut to 6,000 characters, fenced as mail, with
  the messages it read, so links open in the parent. What it proposes moves to the parent as
  part of the call (`helpers/lifting.rs`), where it's approved, always allowed and undone as the
  parent's own. Its tokens, time and cost count in its parent's reply and are held to that
  reply's limits (`helpers/spending.rs`); its own limit is 12 steps. Its questions are recorded
  as `assistant helper` (`automation helper`) and counted in Spending with its parent's
  feature; each reply's record names its parent and its helpers. Its chat is read-only to the
  person (`assistant.send`, `edit`, `regenerate`, `retry`, `model`, `branch` and `browser`
  refuse it). Never offered in a run arriving mail started; `ai.helpers` turns them off.
- **The person's Chrome** (owner decisions of 20 December 2026, macOS only): MailCraft's
  extension (`packaging/chrome-tab/`, MV3, `tabs`, `scripting`, `nativeMessaging` and the
  optional HTTPS host permission it asks for on Connect) holds one native port per Chrome
  profile to `mailcraft-chrome-host` (`apps/mailcraft-cli/src/bin/chrome_host/`), which
  connects to the window's socket in the data folder (`net::worker::chrome_socket`:
  `chrome/chrome.sock`, its folder 0700; found as MailCraft finds its data folder by default, so
  `MAILCRAFT_DATA` or the per-user one) and says hello. `net/src/worker/ai/chrome/` listens there
  (`door.rs`: a stale socket replaced, a live one left alone; started by the window alone, never
  for the sample mailbox), takes only a peer of the same user running MailCraft's own host
  (`peer.rs`: `getpeereid`, `LOCAL_PEERPID` and `proc_pidpath` through `libproc`), caps lines
  and connections, and tells the engine Chrome asks (`AiDone::ChromeAsked`); the person allows
  it in a chat on Chrome (`AiWork::ChromeAccept`) or denies it (`ChromeRefuse`) within two
  minutes, one request at a time, a newer one replacing it. Allowed, the connection sends
  `ChromeOp`s (`model/src/job/ai/chrome.rs`): list
  the HTTPS tabs, open a tab, and in one tab read its title, address or an element's text, take
  its page map, click, type, choose an option, press a key, wait, navigate, download a file (the
  host reads the file Chrome saved, at most 25 MB, and Chrome deletes it) or upload one (sent to
  Chrome in parts of 512 KB, put into a file field or dropped, never submitted), each naming the
  site it's approved for. An action names its element by a `ChromeTarget`
  (`chrome/page.rs`): a ref from the map, a text with a role, or a CSS selector; a wait, by a
  `ChromeWait`. The extension uses Chrome's `scripting` API alone (owner decision, 21 December
  2026: never the debugger). Its page code (`page-map.js`, `page-act.js`, `page-run.js`,
  standard DOM, injected from the package before each operation) checks the site in the page
  itself before acting, lists what a person can act on (roles, controls, and boxes the page made
  clickable: a pointer cursor, an inline handler, three or more rows alike), keeps refs per
  document, clicks with the full pointer sequence at the element's centre and refuses one
  something covers, types through the field's own setter, keeps the click guards (a form
  submitted only as the `ChromeFormPolicy` sent with the operation says: the person's
  Submitting forms setting and the chat's approved sites; asked about, it names the button and
  the site it sends to, and the engine asks on a card), waits on a
  MutationObserver, and after an action settles reports the map's delta; the worker (`tabs.js`)
  adds the tab's address and title, new tabs and a download started. `api.js` is its one
  adapter for `chrome.*` and `browser.*`. Its tests run under Node on a small DOM
  (`packaging/tests/chrome-tab/`), outside the Rust gate. The host maps the extension's reasons
  to MailCraft's own words and waits as long as each operation takes (`ChromeOp::answer_within_ms`);
  the net layer refuses a page's answer over 1 MB. In the engine one
  chat holds a connection (`assistant/window/chrome.rs`, `assistant.moveChrome` moves it,
  forgetting its sites) with the sites approved there and each tab's site as last seen; the
  chat's tools (`assistant/tools/chrome.rs`) are offered, and told at once, only while it holds
  one, Chrome is its browser, and neither a skill that only reads, a helper nor a run arriving
  mail started keeps them from it; a site not approved is a proposal (never an Always allow
  rule), one approved is sent at once, one call at a time per connection. A page map counts as
  reading the site. What an action changed moves the tab to the site it went to, so the next
  action there asks for that site, and notes the tabs it opened (`chrome/came.rs`); what's said
  of it (`chrome/said.rs`) gives an address or title only on an approved site, and matches that
  were several as page data, fenced. Downloads and
  uploads (`assistant/tools/chrome/files.rs`) follow AI settings (`settings/chrome.rs`:
  `ai.chromeDownloads`, `ai.chromeUploads`, each approved, ask or off, the person's alone); a
  download becomes one of the chat's `MadeFile`s, an upload takes only a file the chat holds. What a page holds
  comes back fenced as data; the record keeps the site and sizes (`chrome tab`). A kept
  script's `browser()` reaches the same connection on approved sites only (`script/web.rs`),
  `snapshot`, `click_label`, `click_role`, `replace_label`, `replace_role`, `wait_for` and a
  click by a map's ref mapped onto Chrome's operations. The extension's store packages are built
  by `packaging/chrome-tab-store/package.sh` (no `key`; the store's ID, once given, built into the
  host as `MAILCRAFT_CHROME_STORE_ID`, which then accepts and registers both).
- **Skills** (`assistant/skills.rs`, `ai-skills.json`, starting with MailCraft's own, kept in
  English and shown in the window's language): a name, what it does, instructions, its tools
  (every one, or those that read) and its model. `assistant.send {"skill"}` begins a chat with
  one (`Chat::skill`); each question about that chat, its fallback's too, is told the skill's
  instructions after the rest and given only its tools. The model finds them itself too
  (`skills/switch.rs`): `use_skill` names each skill that's on, with what it does in a line, and
  a skill's instructions are told only once the chat switches to it (`Chat::skill_switched`),
  keeping the chat's model. From a skill that only reads, a switch to one that may propose
  changes is proposed, for the person to approve as a change is; a plugin's chat keeps its own.
  `skill.*` lists, changes, turns off and deletes them, as Options' Skills card does.
- **Agents are the blueprints, chats are agents in operation** (`engine/src/blueprints.rs`, the
  record alone, with no session: `Agent`, what one read back from its file may hold, and which
  agents the automations are given; the session's part is `assistant/kept/agents.rs`, which
  depends on it and never the reverse). An agent is a named, standing definition (what it's
  for, its instructions, model, tools, the accounts it may read, its grants); one is built in,
  the Assistant, made from code each time. The others are kept in `ai-agents.json`, sealed as
  the chats are, read when first wanted. That first read is the migration: each automation is
  given an agent of its name and names it (`Automation::agent`), and nothing else is written.
  Conversations point at their agent, never the reverse: a chat names it (`Chat::agent`) or,
  kept before there were agents, has it found each time (`kept/agents/resolving.rs`: a chat
  naming none is the Assistant's, a run its automation's, a helper its parent's, a loop's chat
  its loop's). A run and a chat keep the `rev` their agent had (`AutomationRun::rev`,
  `Chat::agent_rev`). A damaged file is set aside and the agents made again with nothing
  granted, which the person is told; one locked or unreadable is shown from the automations
  and never written over, and a chat naming an agent that couldn't be read is held to nothing
  granted. `agent.list` reads each agent as the Agents board shows it
  (`kept/agents/reading.rs`).
- **An agent proposed in a chat** (`assistant/changes/new_agent.rs`, the `propose_agent`
  tool): a change like any other, checked as it's proposed and again as it's made, whose card
  says all of it (the window draws it part by part from `Chat::proposed_agent`, a read model of
  the call, in `panes/assistant/turns/agent_card.rs`). Made, the agent has nothing granted and
  reads at most the accounts whose mail
  the chat held (`Chat::accounts`), so a chat can't hand an agent mail its own model was never
  given; a schedule proposed with it is kept as its one trigger. It's approved alone
  (`DecidedAlone::NewAgent` in `exchange/together.rs`: never by Approve all, several ticked in
  the review inbox, Always allow, or an outside agent's `assistant.decide`; declined with
  others, it is), and is withheld from runs arriving mail
  started and from helpers. **Review first** opens the agent's editor filled in; `agent.save`
  naming the proposal makes the agent from it, keeps its schedule, and settles the card
  (`Session::agent_proposal_reviewed`, `assistant_settle`), so the model hears the person made
  it.
- **Triggers on the clock** (`assistant/automations/schedule.rs`, `place.rs`): an automation
  runs each day at a time, on a schedule written as cron's five fields, or once at a moment.
  The schedule's reader is MailCraft's own, pure and in the model
  (`model/src/dates/cron.rs`: its fields as bit sets, its next run in a time zone, itself said
  as a `Phrase` the window translates), so the browser has it too; a daily time is one of
  those schedules, so both come due the same way. A time the clocks skip runs at the next
  minute once, one that happens twice runs the first time. Whatever came while MailCraft was
  closed, a trigger runs **once**, for the latest of its times, and keeps how many were missed
  (`AutomationRun::missed`); `Automation::after` moves to the time handled. A run is a chat of
  its own, or said in its agent's standing conversation (`Agent::standing_chat`,
  `kept/agents/standing.rs`): queued behind what that's answering, and skipped while it waits
  on the person, since saying it there would decline what waits. How a run ended is kept with
  it (`RunEnd`: answered, proposed, failed, skipped and why), never what it answered, which
  stays in its sealed chat.
- **An agent at work in its conversations** (`kept/agents/applying.rs`): instances pick up a
  change to their blueprint. What a reply goes by (the agent's instructions, model, tools and
  accounts) is read as the reply begins and kept for its steps, for this run of MailCraft: one
  reply stays one thing, and what its model is sent first doesn't change between its steps. An
  edit that changes any of it raises the agent's `rev` and applies at each conversation's next
  reply, whose first turn is marked (`ChatTurn::agent_changed`) for the chat to say so. The
  accounts and the MCP servers go on the transient profile a chat asks
  (`AiProfile::blueprint`, set in `exchange/scope.rs`), which every read and every call to a
  server already goes through; an agent that only reads is refused any other tool as it's
  called. A conversation holding mail of an account its agent no longer reads takes no more
  replies. Nothing of an agent is copied into a chat.
- **Grants per agent** (`kept/agents/granting.rs`): settings say what exists, an agent's grants
  say which of it that agent may use, and both must allow a use, so a grant never widens a
  setting. They're read as they are at every use, so one taken away stops the next tool call:
  the folders to save into (`tools/saving.rs`), the secrets a script names and the network
  layer is handed (`script/secrets.rs`), the web's search and pages (`tools/web.rs`) and a
  script's request (`script/web.rs`), the MCP servers (`script/mcp.rs`), and Always allow,
  whose rules have an agent for a scope (`AllowSource::Agent`; a run of a trigger keeps its
  automation's rules too, `changes/allowing.rs`). A refusal names the agent and what it
  lacks. The Assistant and an agent made for an automation are granted whatever the settings
  allow, so nothing runs differently for them; one the person makes starts with nothing.
- **Documents as a source** (`tools/documents.rs`): the files in the folders granted for saving,
  indexed so the assistant finds them with the tools it finds mail with. `book.rs` keeps each
  document's record and text with MailCraft's data; `pass.rs` looks through a folder a step a
  tick (a folder's own files only where the person turned that on, what changed read again,
  what's gone forgotten); `disk.rs` reads nothing outside the folder; `rank.rs` ranks them for
  a search's words (BM25F) and by the item's id at its source; `found.rs` is what
  `find_messages`, `grep_messages`, `everything_with`, `read_file` and `look_at_files` give of
  them, and who may be given them (a document counts as mail of every account); `mirror.rs`
  copies the records, never the text, to the agents' store (`documents.records`), a batch a
  frame through the window, as the hub's deals go. Text is read by `mailcraft_mime`'s readers
  (`loose_file_text`), the ones a message's files are read with.
  Chrome and standing grants to send aren't per agent yet.
- **Only the person makes or widens an agent** (`kept/agents/editing.rs`): `agent.save`
  (made, or changed whole), `agent.grant`, `agent.delete` and resuming with `agent.turn` are
  refused to outside agents (`agents::PERSON_ONLY`, and by their params in
  `Session::agent_may_run`, as making an automation a trigger of an agent is) and never
  offered to MailCraft's own assistant or its scripts (`allowing/reach.rs`). What only
  narrows or stops isn't: `agent.revoke`, and pausing. A grant taken away is on Undo's list
  (`Undo::AgentGrant`), put back as it was by the person's Undo alone. Deleting an agent
  takes its triggers and its rules; its chats name an agent there no longer is, so they're
  the Assistant's.
- **Chats stay on this computer**: `assistant.json` lists them, each in `assistant-<id>.json`
  (read when first wanted, its file removed when it's deleted); never in the record or the log.
  Where the app gives the session the system keychain (`Session::lock_chats_with`), each file is
  sealed (`engine/src/chat_seal.rs`: AES-256-GCM, a fresh nonce per write, the header and file
  name authenticated) with one key made at first need and kept only in the keychain; plain ones
  are read as they are and sealed at start. One sealed with a key the keychain hasn't is listed
  as locked (`ChatHead::locked`), never read as empty nor written over.
  They're written on the store's thread (`store/src/docs_later.rs`, read back as handed over,
  waited for at closing); a card keeps the first thousand characters of what a tool gave, the
  turn keeps it whole; a chat takes no more past 8 MB.
- **The pane** (`ui-egui/src/panes/assistant/`) shows the chat from the session, never a copy:
  what the person says and decides goes through `assistant.*` commands. An answer is Markdown
  (`egui_commonmark`) with each picture made a link, so nothing is fetched; its links open as a
  message's do. Text selected in a message is read as its runs are laid out, so its Ask AI
  button takes it a frame after it's pressed (`reading/text_selection/asking.rs`).
- **About a message** (`session/ai/about.rs`): a conversation summed up (`about/summary.rs`,
  `mail.summarize`) or a message translated (`about/translation.rs`, `mail.translate`), each
  asked of the chat model as one streamed question with no tools, its purpose (`summary`,
  `translation`) in the record. A summary takes the conversation as the reading pane shows it
  (or works it out from the list, with the person's own replies), its newest messages while
  48 KB hold them. What's written is kept by message and kind (the newest 16), and one asked
  for again or closed drops the answer still on its way. The cards are
  `ui-egui/src/panes/assistant/about.rs`, at the top of the reading pane. What's to act on in
  a message (`about/facts.rs`, `mail.facts`) is asked for as JSON; the answer is read as
  hostile input (`facts_from`, fuzzed as `ai_facts`): dates checked, lists and texts capped.
  Its card (`panes/assistant/facts.rs`) opens a New event or New task filled in from what was
  found, so nothing is made until the person saves it. What's in a file
  (`about/attachment.rs`, `mail.summarizeAttachment`, kept by the file's index): a picture goes
  as one (`AiImage`, in each server's own format) to the model for pictures (`AiTask::Vision`,
  else the one for questions), at most 30 MB; a text file's text to the chat model, as a PDF's
  (`mime::pdf_text`: hayro's interpreter with a device that keeps each glyph's text, words and
  lines from where they're drawn; the standard fonts built in) and an Office file's (the
  preview's, `office::Preview::text`). A PDF with no text, as a scan is, goes whole to the model
  for pictures, marked `AI_PDF`; `net` draws its first five pages (or those `AiImage.pages`
  names) as JPEGs as the question is sent (`protocols/ai/pages.rs`: hayro's rasterizer, the
  longer side 1,568 pixels), so no server's format ever holds a PDF; a turn says how many pages
  were left out. A picture over 1,568 pixels on a side or 5 MB is drawn smaller there too
  (`protocols/ai/fitting.rs`, read within the reading pane's limits, `model::job::PICTURE_*`),
  and a question carries at most 20 pictures (`PICTURES_MOST`, a PDF's pages each counted) and
  16 MB of them, whatever it's given (owner decision 10): what's left out is said in its turn.
  The assistant has pictures and PDFs' pages looked at the same way (`look_at_files`,
  `assistant/tools/seeing.rs`, loaded when wanted): a question of its own to the model for
  pictures that the message's account, and every account already in the chat, may send to;
  its answer comes back to the call as text (fenced as mail, the message counted for an open
  loop's own-conversation check), its cost counted with the reply, so pictures stay out of the
  chat's history. A run arriving mail started looks only at that mail's files.
- **Rewriting** (`session/ai/rewriting.rs`, `compose.rewrite`, `compose.writeFrom`): only the
  person's own text of the message being written goes (`own_text`: above the quoted original's
  rule and the signature's `-- `), and, written from a few words, the message it answers. One
  rewrite at a time, for one message; it's a proposal until Replace splices it in place of the
  own text (`rich::splice`, its look plain), and Undo puts the text back while it's still as it
  was put in. A follow-up to sent mail nobody answered (`mail.noAnswerFollowUp` with `write`)
  is the same, written from fixed words and the person's own message, as is a reply written
  from nothing (`compose.rewrite` with `reply`: it answers what the message asks, with gaps in
  brackets for what only the person knows), and meeting times proposed (`times`,
  `session/ai/scheduling.rs`): the person's free times over the next week, in their work hours
  and around everything in their own calendars (never a colleague's), go with what's asked,
  only when they ask. The menu and the card
  are `ui-egui/src/reading/compose/rewriting.rs`. Writing (not rewriting), the model is given
  the person's style (`session/ai/memory/style.rs`, `style_said`): a few lines learned by the chat
  model from the newest sent mail of the accounts that may lend it (`ai.learnStyle`, what each
  message quotes left out, at most 30 of them), kept with the settings (`AiPrefs::style`, at
  most 2,000 characters) and theirs to change (`ai.setStyle`).
- **Memory** (`session/ai/memory/`): facts kept for the person in one book, `memory.json`,
  sealed with the chats' key where there's a keychain and plain where there's none (`kept.rs`).
  The book is pure (`book.rs`, `writing.rs`): each write returns a new book and a journal entry
  that undoes it while the fact is still as it left it. Each fact keeps the accounts whose mail
  it came from, and a model is given it only where `AiPrefs::allows_all` lets it have all of
  them (`privacy.rs`). A run an arriving message started writes "To review", never pinned. Each
  write reads the file again and merges with it by fact revision, keeping deletions, so a copy
  the login agent wrote meanwhile isn't lost (`merging.rs`). A locked or newer book is never
  written over; a damaged one is set aside (`reading.rs` reads it entry by entry).
  The model reads it with `recall` (BM25 over folded words, `recall.rs`) and writes it with
  `remember`, `update_memory` and `forget_memory` (`tools.rs`), at once and journaled with the
  chat and call, so the chat's card undoes it; a write knows only the facts its model may read,
  at most 8 a reply, and its sources are the chat's accounts and those of what it links; a fact
  recalled adds its accounts to the chat, so a fallback is checked against them. Each chat's
  instructions hold a summary of the pinned, kept facts its model may read (`summary.rs`), taken
  at its first question to that model and kept byte for byte, for prompt caching, until the
  book's epoch moves (the person's own edits, undo, review, deleting all, a removed account) or
  what that model may read changes; the chat then holds the mail of the accounts its facts came
  from, as one that recalled them does.
  An answer keeps the ids of the facts its model was given (`given.rs`, `ChatTurn::memory`): the
  summary's, as last told the model its question went to, then those kept of the people its
  turn was about and those its recalls gave back, read from the chat's own turns; the window
  lists them under the answer as given, never as its cause. A chat may leave memory out
  (`Chat::memory_out`, `memory.leaveOut`): it's told no summary and no facts of people, has none
  of memory's tools (a call made anyway is refused), holds none of its facts' mail, and its
  helpers go by it.
- **Why a proposal says what it says** (`session/ai/assistant/exchange/why.rs`,
  `Session::proposal_why`, `assistant.why`): each text and number of a proposal's input (each
  address of a field of addresses) is looked for, whole words folded as search folds them and
  an amount whatever its digit grouping, in what the chat held before the turn that proposed
  it: what the person typed, what they pointed at, what each tool gave back (the message told
  by the tool's only one, or by whose part of a search's result has it), then the facts memory
  gave. Found nowhere, prose (a subject, a text, five words or more) is the model's wording and
  anything else is unsupported. A tool's own words (`"drafts"`), the chat's files and its
  accounts aren't looked for; something the chat found is named by its link. Read only: it says
  where a value is, not that the model took it from there.
- **Drafted replies** (`session/ai/drafting.rs`, `ai.autoDrafts`): in an account the person
  turned it on for, a message Needs me marks gets a reply written as above (the message it
  answers, the person's style, gaps in brackets for what only they know), built as Reply
  builds one (`Session::reply_to`, not opened) and filed in Drafts (`file_draft`): never sent.
  A server's message is downloaded first; one answered, the person's own or encrypted is
  passed over; each message gets one draft.
- **Links** (`session/ai/assistant/links.rs`): the tools name each message by `m` and ten hex
  digits of its id's FNV-1a hash, since an id holds its folder's name (spaces and all) and a
  Markdown link can't; events (`e`, `find_events`), people (`p`, `find_people`), tasks (`t`)
  and notes (`n`) the same way (`session/ai/assistant/pim.rs`), of what finds them again. The
  model links what it names as `[subject](mailcraft:m…)`, and `assistant.open` goes to it: a
  message opened in its folder; the calendar on an event's day, People, Tasks or Notes, with
  what the window opens (the event, the person's card, the task, the note). A name is looked up
  only among what the chat has found or seen, and names are kept in saved chats, so how one is
  made never changes. An answer keeps its sources as it comes (`ChatTurn::sources`,
  `Chat::sources_of`): its links to what the chat had seen, and to web pages, each once; the
  window lists them under it. The model is told to say as fact only what the tools showed and
  to cite it. **Ask AI who this is** (a person's menu) and **Research with AI** (a message's More
  actions) are chats begun at once (`Action::AskAiNow`), the box left as it was; research uses
  whatever web tools the person's MCP servers give.
- **Search by meaning** (`session/ai/meaning.rs` + `meaning/`): the profile chosen for
  `AiTask::Meaning` (none by default, no fallback: another model's vectors can't be compared)
  embeds each account's mail whose mail may go to it. The engine starts a pass per account
  (`AiWork::Meaning`) ten minutes after the last ended, stops it when the model changes, is
  taken off or uses its budget, and keeps its progress; the pass runs in `net`
  (`worker/ai/meaning.rs`): it lists the folders (not Junk or Deleted Items), embeds each message
  without a vector, newest first, 32 a request (`protocols/ai/embed.rs`, OpenAI's `embeddings`
  or Ollama's `api/embed`), its subject, sender and files' names and the start of the text the
  word index kept, with the words its model reads before a document
  (`model::search::meaning::prefixes`), and keeps the vectors. What it sends is estimated against
  the budget, a line a pass in the record. Where the vectors are kept is the pool's
  `MeaningVectors` (`worker/ai/meaning/vectors.rs`): files beside the word index
  (`FileMeanings`) in the CLI, the phones and the browser; on the desktop, the agents' store
  (`AgentMeanings`, `desktop/agents/meanings.rs`, set with `Pool::set_meanings` once the store's
  worker has started), each call through the window's store worker to the helper's
  `local.meaning…` methods, which agents can't call. A pass there first takes what the old files
  hold of the same model (`meaning/import.rs`), so moving costs no model calls, and leaves the
  files as they are; a vector there no model could make (`could_be_quantized`) isn't taken, and
  its message is embedded anew. A removed account's vectors go with it, and those the store
  couldn't let go then go as it next opens (every set but the accounts the cache keeps). `find_messages` asks for its question's vector (`AiWork::Embed`; the call
  waits, as a read waits for a download, in a chat or a script), then for the 200 likest
  messages an account (`AiWork::MeaningNearest`, a second wait; answers kept a while,
  `meaning/hits.rs`), and merges them with the newest 200 its words find by reciprocal rank
  fusion (k = 60), what meaning alone found marked; a vector the model couldn't make, or vectors
  that couldn't be searched, leave the words alone, and say why. The question goes to the model
  only where every account the chat holds mail of may go to it.
- **Not yet:** the browser and the phones; the window's own search by meaning; the assistant's
  tools for rules, and inviting people or telling them of a change.
  A question waits up to five minutes for its answer to start.

## Open loops

An open loop is a piece of work that owns one email conversation until its goal is met: the
agent writes and chases by mail, inside what the person approved. How people use them is
[Open loops](open-loops.md).

- **Pure part** (`model/src/job/ai/loops.rs`, portable): the record (`LoopItem`: goal, account, the
  conversations it follows, the people, its state, its next wake, its thread approval, its sends
  with each recipient's delivery and read state, a timeline of at most 200 events), every field cut
  to its cap as it's read back (`LoopItem::sound`). How a loop moves is one function, `next`
  (`loops/state.rs`), of the loop, what happened (`Trigger`) and the time; whether the agent may
  send without asking is another, `gate` (`loops/gate.rs`). What a wake is told (`wake.rs`), the
  tools and their schemas (`tools.rs`), the commitments a model finds and how its answer is read
  (`commitments.rs`, fuzzed as `ai_commitments`), and which commitment question goes next
  (`ledger.rs`) are there too. What a loop says in MailCraft's own words is `reasons.rs`: fixed
  reasons, and templates filled by name, so the window translates a reason by reading it back
  (`panes/loops/words.rs`).
- **The session's part** (`engine/src/loops/`): the loops kept in `loops.json` and the
  commitments in `ai-commitments.json`, sealed with the chats' key where there's a keychain and
  plain where there isn't, read as hostile (a damaged file set aside, one sealed with another key
  left alone and not written over); at most 200 open and 500 in all, closed ones dropped after 90
  days. The person's commands (`commands.rs`, table in `cmd/tasks/loops.rs`), what `loops.open`
  answers (`open.rs`), approving, declining and cancelling (`approving.rs`), a loop the agent
  proposed started on approval with its terms (`starting.rs`, `loop.approveStart`), and what the
  window is told of those that need the person (`attention.rs`).
- **Thread approval** (owner decision 1): the person approves a conversation's first message, its
  recipients, a count of follow-ups (0 to 10) and days (1 to 90). `gate` lets a later message go
  only from the same account and address, to approved recipients, answering the approved
  conversation, with no Bcc or attachments, within the count and the days, with nothing found by
  the checks before sending, and within 20 an hour and 100 a day from the account and 3 a day to
  one recipient, counted from the loops' own sends so a restart forgets nothing. A run woken by
  mail sends unasked only if it read nothing outside the conversation (decision 5). Anything
  else is a proposal in the loop's chat (`Change::LoopSend`). Always allow never covers sending.
- **Sending** (`sending.rs`, `session/writing/sending/tracked.rs`): through the Outbox, never an
  opened compose, held 5 minutes (1 to 60, `options.agentSendHold`) for **Cancel send**, with a
  delivery status request (RFC 3461: `RET=HDRS`, an `ENVID` of the loop's id and a random
  number, `NOTIFY` and `ORCPT` per recipient; `net/src/protocols/smtp/dsn.rs`) where the SMTP
  server offers DSN, and a read receipt request only when the person asked (decision 8). JMAP,
  Graph and EWS sends carry no delivery status request.
- **What sets them moving** (`triggers.rs`): beside the follow-ups' reply watch, a reply in a
  followed conversation from someone the loop waits on (the follow-ups' matching by
  `In-Reply-To`, `References` and subject), anyone else writing there (asks the person, never
  wakes the agent), the person's own message in it, the tick for wake times (chasers moved to the
  person's work hours, a day after the last send at the soonest), the Outbox's `Sent`,
  `SendFailed` and `Queued` events, and at start the sends a restart left unknown (looked for in
  Sent by Message-ID).
- **Reports** (`reports.rs`): a delivery report (RFC 3464, 6533) or read receipt (RFC 8098)
  arriving for an account with a tracked send is downloaded, read by `mime/src/parts/reports.rs`
  (capped, fuzzed as `reports`), matched by `ENVID` or the reported Message-ID, recorded per
  recipient, and filed to the account's Archive (`loop.reportToInbox` moves it back). Reports
  and replies are unauthenticated: they only change a loop's state or ask the person.
- **Waking the agent** (`waking.rs`): each wake begins a chat of its own (`Chat.loop_id`,
  `AutomationOrigin::Loop`), told the loop's state and pointed at the new mail, its model one the
  loop's account's mail may go to; `started_by_mail` follows what woke it, so Always allow and a
  script's `http()` stay off. Two at once, one a loop, 12 a day a loop and 100 in all; a wake that
  fails asks the person and is tried again, three in a row and it waits for them. Loop chats are
  left out of the chat list (`Assistant::listed`); each opens from its loop.
- **Commitments** (`commitments.rs`, `commitments/extract.rs`): for accounts the person turned it
  on for (`options.commitments`), and only where the account's mail may go to the model for
  quick decisions, new Inbox and Sent mail is read for promises and requests (two at a time, 200
  a day), each linked to its message; a later message in the conversation is asked whether it
  fulfils one. A chat reads only those of accounts its model may read
  (`Session::commitments_for`).
- **The window** (`ui-egui/src/panes/loops/`): Open loops in place of the message list, the
  loops by what they wait for, the mail waited on, the commitments; a message's approval card
  (`approval.rs`), shared with the assistant's card for it, and a proposed loop's card with its
  count and days (`start.rs`). A loop that comes to need the person is a notification with Open
  alone (`NoticeFor::Loop`, `Opens::Loop`), which shows it in Open loops, or starts the window
  there (`--cmd ui.openLoop`) from work in the background.
- **Outside agents** (`loops/agents.rs`): MCP's `open_loops` reads the loops, the mail waited on
  and the commitments of the accounts agents read (owner decision 12); a loop or commitment of an
  account kept from them isn't listed or found, and a command naming one by id is refused as if
  there were none. Approving, declining, reopening and resuming, and the sending settings, are
  `agents::PERSON_ONLY`, and `assistant.decide` approving a loop tool's call is refused to them
  (`agents.rs`, `Session::agent_decides_loop_send`): `loops::APPROVED_ALONE`'s calls are approved on their
  card alone, never with others nor from Waiting for you; declined, they go with the rest
  (`exchange/together.rs`, which says for every proposal whether it may be decided with others).
- **Not yet:** delivery status over JMAP, Graph and EWS; a window switch for commitments and the
  hold time (commands only); a loop's notification on Windows opens the window, not the loop.

## The session

`Session` (`crates/engine`) holds everything the window shows:

- the accounts;
- the view: one folder, or one role across accounts, such as All Inboxes;
- the filter and the search;
- the message list and the selection;
- the open message (`Reading`) and the draft (`Compose`);
- preferences and notices.

How it works:

- **Everything is a command.** `run(id, params)` looks the command up in the registry (`cmd.rs`),
  checks that it is `enabled`, and turns an escaped panic into an error. Commands never open
  dialogs; the UI asks first, then runs the command.
- **The session does no I/O.** `take_jobs()` hands work to the network layer, and `apply(event)`
  folds the results in. The session has no clock, no network and no threads.
- **Changes show at once.** `apply_op` updates the list in memory. The worker then applies the
  change to the local cache and the server and reports `FolderChanged`. That reloads the list from
  the local cache, which is the single source of truth. A change's *echo* (the `FolderChanged`
  that reports the session's own change) doesn't reload (`session/mailboxes/echo.rs`).
- **The message list** is indexed as it is built (`ListNav`). Flag and category changes are
  patched into it in place (`patch_list`). The proptest `patched_list_equals_refresh` checks that
  a patched list always equals a full rebuild. Summaries are shared as `SharedSummary`
  (`Arc<Summary>`).
- **The open message** can be parsed on the reading lane (`session/opening/prepare.rs`). A command
  that acts on it finishes parsing the body first. The CLI and the tests always parse straight
  away.
- **Tasks** live in each account's `pim.json`; an on-premises Exchange account's also in its
  mailbox's Tasks folder, synced as its notes are (`net/src/exchange/ews_pim/tasks.rs`), a
  Microsoft 365 account's in its Microsoft To Do lists
  (`net/src/exchange/graph_pim/tasks.rs`); a
  CalDAV account's also in its server's task lists, the calendar collections that take `VTODO`s,
  read in the same pass as the calendars (a collection holding both read once,
  `net/src/protocols/dav/syncing/reading.rs`) and merged per list as events are per calendar
  (`engine/src/session/pim/sync.rs`).
- **Sending:** `Session::send_block` says why an account can't send. `Session::deliver`, which
  every way of sending goes through, refuses to send from such an account.

## Work in the background

On a Mac, **File › Options › General › Work in the background when MailCraft is closed** (off
at first) has MailCraft check mail, run automations and wake waiting work (snoozes, mail sent
later, open loops' chasers, follow-ups) with its window closed. Nothing of it runs anywhere but
this Mac, and it talks only to your own mail servers and the models you added.

- **The login agent.** Turning it on writes a launch agent,
  `~/Library/LaunchAgents/io.github.zidan44.MailCraft.background.plist`, and loads it at once
  (`launchctl bootstrap`); macOS then says MailCraft added a background item, and starts it again
  at each sign-in (`apps/mailcraft/src/platform/background_agent.rs`). It starts the app's own
  program with `--background` (and `--data` when the data folder was chosen): the same signed
  program, so it reads the keychain as the window does, without asking. It has no window, Dock
  icon or menu bar and draws nothing. The agent runs as a background process (macOS may slow its
  timers and disk use), only in your own graphical session, and is started again only when it
  crashed, at most once a minute.
- **Turning it off:** the same switch; `mailcraft --background off` in a terminal
  (`--background on` and `status` too); or **System Settings › General › Login Items**, where
  MailCraft can be turned off among the apps allowed in the background (Options then says so).
  Turning it off asks the running process to end, lets the agent go (`launchctl bootout`) and
  deletes its file. An app moved or deleted leaves the file naming a program that's gone: macOS
  then fails to start it once at each sign-in, until `mailcraft --background off`, from the app
  where it is now, takes it away (or the switch there turns it on again, for that copy).
- **What runs with the window closed:** the window's own logic, pass after pass, with nothing
  drawn (`apps/mailcraft/src/background/run.rs` calls `MailApp::logic` on a bare egui context):
  mail taken in and announced, `Session::tick`'s timers, automations, open loops, backups and
  compaction while left alone, and the agents' store. AI agents' reads are answered there too,
  while agents are let in (`mailcraft-cli mcp` reads through it); what needs you starts the
  window ([docs/mcp.md](mcp.md#where-a-call-goes)). What it's doing is in `background.json` in
  the data folder (mode, since when, the last pass and the last automation's time, never what
  they were about), which Options shows under the switch; its log is
  `mailcraft-background.log` there.
- **Where approvals go:** to notifications (owner decision 7). An automation's run that proposed
  only low-risk changes (what Undo puts back, and an open loop's reply inside the conversation
  you approved, within its count and date) is told with **Approve** and **Open**; anything else
  (a first message, anyone new, deleting, rules, settings, more than five changes) and an open
  loop that came to need you with **Open** alone. Open, and a click on a notification, start the
  window there (`open -n` on the app, `background_agent/opening.rs`), which takes over. Something
  only the window can ask (a password, a certificate, signing in again) is said once a kind in a
  notification, **MailCraft needs you**. What was proposed meanwhile waits in its chat and is
  said once as the window opens (`background-proposals.json`: chats and counts only).
- **One writer at a time.** The window and the background process never both have the data
  folder (`crates/net/src/instance/presence.rs`): each takes a system file lock in
  `<data folder>/.locks` (`foreground.lock` for the window and any `mailcraft-cli` command that
  opens the data files, `background.lock` for the background process). A window starting asks
  the background process over the single-instance socket to let go, and waits up to 30 s. It
  lets go within that: the agents' store stopped (10 s at most; one still closing past that is
  waited for as the window opens it), an import paused and a backup stopped, messages being
  sent waited for (until 20 s after it began), its data files sealed;
  then it replaces itself (`exec`, which keeps the process launchd started and closes every
  file it had) with a waiting process that holds nothing (`--standby`). That one waits on the
  window's lock; once it's free and stays free for 15 s, it becomes the working process again.
  Signing out (`SIGTERM`) ends it the same way, within launchd's 30 s.
- **Energy:** between passes it sleeps on a condition variable: woken by mail coming, its socket
  or a signal, at most once a second however often it's asked, and otherwise every 20 s for what
  comes due by the clock (`background/waking.rs`); a test finds at most one pass in five
  seconds once it has settled, left alone. On battery or in Low Power Mode (`pmset`, looked at every five minutes,
  `background/power.rs`), what's done only ahead of need waits (`Session::set_low_power`):
  summaries' texts and search indexes made ready before any search, and search by meaning's
  passes.
- **Not offered:** on Linux, the BSDs and Windows yet (their entries, a systemd user unit and a
  `Run` value, are written and checked as text only), in a portable copy, with the sample
  mailbox, in the Flatpak or a Snap, or on a data folder whose file system can't lock files
  ([gap 45](gaps.md#45-work-in-the-background-what-isnt-done-yet)).

## Storage

`crates/store` keeps the local cache.

- **Data files.** Each account's local cache is one crash-safe redb file, its *data file*, named
  `<address>.mailcraft`, in **Documents\MailCraft Files** (`packed.rs`). The account list and app
  state stay in the app folder (`%APPDATA%\MailCraft` on Windows). The sample mailbox uses plain
  files, and the browser keeps everything in memory.
- **An opened `.pst` file is never written.** It gets its own `.mailcraft` data file beside it,
  listed in `datafiles.json` (`beside.rs`). MailCraft writes `.pst` files only when it exports one.
- **Old folder layouts** are brought into data files when the store opens. This needs the store to
  itself, so it holds `<root>/.locks/folders.lock`.
- **Moving the data folder** (`location.rs`): a requested move runs at the next start, before
  anything opens the files.
- **Commits** (`packed/commit.rs`):
  - Writes from the window reach the disk at once.
  - Background writers, such as imports, compress off the file and commit in batches without
    waiting for the disk.
  - A data file is *sealed* (marked consistent on disk) after two quiet seconds, at the end of an
    import and on exit. After a crash, a sealed file reopens at once; an unsealed one gets one full
    check first.
- **Opening** one data file locks no others. The desktop opens them on a `data-open` thread while
  the window shows `BootCard`.
- **Health and compaction** (`packed/health.rs`, `compact.rs`, `shrink.rs`):
  - Health is measured without reading any mail.
  - Compaction runs in place when it fits the time allowed. Otherwise it copies the file, if the
    drive has room (`mailcraft_model::job::plan`).
  - The pool compacts on a `mail-compact` thread, never while an import runs.
  - The engine measures health after ten idle minutes. While a data file is being compacted,
    commands on its account are refused.
  - `dataFile.compact` compacts by hand. Compacting on close is off by default
    (`prefs.compactOnClose`).
- **Work kept off the window thread:**
  - On local accounts, read marks, flags and categories go to the `mail-marks` thread
    (`Store::mark_later`). Loading a folder waits for its pending marks (`Session::load_cached`
    defers it).
  - `ui.json` and `mailcraft.log` are written on threads of their own.

## Importing .pst files

- The session tracks imports in `Imports` and `imports.json` (`session/accounts/importing.rs`,
  `cmd/data_files.rs`). `account.inspectDataFile` looks inside a file before `account.importPst`
  imports it.
- **Resuming.** Each import keeps a note in the account's data file (`import.json`). The note is
  committed with each batch, at least every 10 seconds. An interrupted import resumes at the next
  start. If the source file changed, went missing or is locked, the import waits for the user.
- **While an import runs,** the account's folders can't be reorganised, and new Inbox mail isn't
  treated as new. The import pauses when free disk space drops below 1 GiB plus the data file's
  next growth (`Blocked::DiskFull`).
- **The importer** (`pst/` in `net`):
  1. A planner hands out numbered jobs.
  2. Lanes build items, within a byte budget.
  3. One writer applies the items in order.

  A panic in a lane costs only the item it was building. The `.pst` file is opened read-only.
  Sent Items is read last, so replies can find the messages they answer by Message-ID. Mail is
  indexed for search while it imports.
- **Stopping.** `pst::Stop` steps from pause to cancel to discard. Closing the app pauses an
  import.

## The browser (`apps/mailcraft-web`)

- The local cache is `Store::memory()`. It is loaded from IndexedDB at start, or from local
  storage if IndexedDB is missing. Each frame writes the changes (`Store::take_changes`) back.
- Settings go in local storage. Passwords never do.
- `WebBackend` runs each account's jobs in order over `fetch`. It keeps the JMAP push stream open
  and polls when push isn't available.
- Browser accounts are JMAP only (`Session::jmap_only`).

## The phones (`apps/mailcraft-mobile`)

- `crates/mobile` is a Crux app: `update` runs engine commands on the `Session` for each of the
  person's actions (`Action`, JSON) and asks for two effects, `Render` and `Engine` (the jobs
  the commands queued). `view` builds one `ViewModel` (JSON) from the commands' own answers
  (`account.list`, `list.messages`, `message.read`), kept in the model after each update.
- The native library (`apps/mailcraft-mobile/src`) runs the Crux core and `net`'s worker pool on
  one thread of their own (`driver.rs`). It does the `Engine` effects itself, so jobs and
  passwords never cross into Kotlin or Swift that way; the shells see only the view model.
- The shells talk to it through six calls (`start`, `send`, `poll`, `view`, `zone`, `background`), in JSON:
  JNI for Kotlin (`android.rs`), C for Swift (`ios.rs`). A shell polls from a thread of its own.
  No UniFFI or generated types: the view model is read as JSON on both sides.
- Passwords are kept by the phone's keystore (the Android Keystore, the iOS Keychain). They're
  handed to the library at start, and each one the pool keeps or drops comes back to the shell
  as a `secret` or `forget` message (`credentials.rs`), named as the desktop's keychain names
  them.
- The cache is the desktop's: a data file per account (`Store::packed`, then
  `open_data_files`), in `Data Files` inside the app's own folder.
- The view model is the drawer's too (`drawer.rs`): each account's folders in the desktop folder
  pane's order (`Session::pane_folders`), as a tree, the special folders at the top wherever the
  server keeps them, and what's collapsed (`view.collapse`, the desktop's own) left out. Avatars
  are initials and a hue from the address (`avatar.rs`), so both shells draw the same.
- Certificates: Android lists no system roots, so a server whose issuer Mozilla's roots don't
  know is asked of Android's trust store (`net/src/stream/trust/android.rs`, through
  `rustls-platform-verifier`; the phone library hands it the app's context first). The app's
  network security config trusts the system's CAs alone, never those a person, an app or a VPN
  installed (the owner's decision).
- Icons: Google's Material Symbols, kept in `assets/icons/material-symbols.json` (pinned upstream)
  and turned into each shell's code by `cargo xtask symbols`.
- The shells: `android/` (Kotlin, Jetpack Compose, Gradle; `build.sh` builds the Rust library
  with `cargo ndk` first) and `ios/` (SwiftUI; `build.sh` makes an XCFramework and the Xcode
  project with XcodeGen).

## Search

### Queries

- `model::search` parses the query language (`search/parse.rs`). Dates are resolved with a clock
  the caller passes in, because portable code can't read one.
- Words are folded on both sides before they are compared (`search/fold.rs`): lower case, accents
  removed, ß becomes ss. `cargo xtask fold` generates the folding table.
- `Query::eval` answers yes, no or unknown for a message.

### Running a search

- The session searches in small units (`session/searching/run.rs`: `start_search`,
  `search_step`).
- A message's summary answers questions about flags, dates, senders and subjects. The index
  answers questions about text.
- In the window, a search runs for 6 ms each frame. Results join the list by date as they are
  found.
- A search that waits for its answer (the CLI, the tests) reads mail that isn't indexed yet from
  its source. In the window, such mail may be missing from the results, and the list says so.

### The index

The index lives with the account's mail, under `<account>/search/v1/`
(`store/src/search.rs` + `search/`).

- It is a series of *generations*. Each holds immutable word segments plus each message's kept
  text.
- `meta.bin` names the current generation. It is written last, in one sealed transaction, so a
  crash leaves the previous generation in place.
- Each account has one index writer, even across processes. The writer holds a lease in
  `<root>/.locks/`.
- Every index file is decoded with checks, and the `search_index` fuzz target tests that decoding.
  A damaged index is set aside and rebuilt.
- **Keeping the index current:** `search::plan` compares each folder with the index and adds,
  removes or moves entries. Nothing hooks into each change.
- **What a message gives the index:** its text and files' names, walked without decoding its
  files (`mime::index_doc`), then what its files say (`mime::index_doc_with_files`, through
  `files_text`): a text file's, a PDF's (`pdf_text_pages`) and a Word, Excel, PowerPoint or
  OpenDocument file's (`office::preview`), each after a `[File: <name>]` line, as the message's
  own text, so words, phrases, `grep_messages` and search by meaning all find them. Pictures and
  scans add nothing. Only sources kept on this computer are read, never one downloaded for it;
  capped for hostile files (`FileCaps::INDEX`: 20 MB, 50 pages and 100,000 characters a file, 10
  files and 400,000 characters a message; an Office file's parts unpacked to 96 MB at most). A
  data file's import keeps the cheap walk, to stay fast, and leaves a folder with such files
  unmarked; docs without `FILES_READ`, as those and the ones written before, are read again by
  the next pass when they have files.
- Building the index is `Job::Index`. It starts after 1.5 seconds of quiet. On the desktop it runs
  on a `mail-index` thread, never during an import; in the browser it runs in small steps.
- **Search by meaning's vectors** are beside it, under `<account>/meaning/v1/`
  (`store/src/search/meaning.rs`): a vector a message, a unit vector kept as bytes (each part
  times 127), in pages of 512 with a meta naming the model, written after them. A message is
  known by its Message-ID and size, so a move keeps its vector. Another model's start anew; a
  damaged file is set aside; once a quarter are of mail gone, those go. A search reads them all
  and compares each (a dot product): no approximate index. On the desktop they are kept in the
  agents' store instead (`agent-store/src/mail/`): a `mail` schema no agent's role can reach,
  one set an account, each vector's parts in a `halfvec`, searched exactly by inner product (equal
  to the files' likeness), and left out of the store's own backup, `agent-store-backup.json`
  (they can be made again); a copy of the store's database files, as `backup-agent-store` makes
  on macOS, holds them. The files there are only read, to move what they hold into the store,
  and again should the store lose its vectors.

## Conversations

`model::thread` groups messages into conversations with JWZ threading, the same method as IMAP
`THREAD=REFERENCES` (RFC 5256):

- A message's parent comes from its `References` and `In-Reply-To` headers, with loops removed.
- A message whose parent is missing is placed by its conversation index (`Thread-Index`).
- Replies that lost their references are grouped by base subject (the subject without "Re:" and
  similar prefixes).

Every message is in exactly one conversation. Everything sorts by `Summary::when`.

## Interface languages

- Interface text is written in English in the code and translated through `tl!` and `tf!` from
  `crates/ui-egui/src/i18n/*.tsv`. Command ids, the CLI and mail stay in English.
- The interface follows the system language unless the user picks one in Settings.
- Release builds can embed fallback fonts from
  [storytold/craft-fonts](https://github.com/storytold/craft-fonts) through `CRAFT_FONTS_DIR`. The
  fonts are never a Cargo dependency.
- egui and winit are the Craft forks (storytold/egui, storytold/winit), pinned in the root
  `Cargo.toml` under `[patch.crates-io]`. That egui lays out right-to-left text itself.

## The Craft apps' shared libraries and services

MailCraft uses what the other Craft apps share where it fits, so the suite's fixes reach it.

| Shared piece | Used | Why, or why not |
|---|---|---|
| `craft-atomic` (craft-libs) | yes: `crates/store/src/files/atomic.rs` | The cache's file writes: a new scratch file never written through one at its name, a plain flush where a Mac's network share refuses a full one, renames tried again while Windows holds a file |
| `craft-docpath` (craft-libs) | yes: `.pst` linked files | Whether a path a data file names is a local file: device names, Windows' file streams and `\\?\` forms refused |
| `craft-heif` (craft-libs) | yes: `crates/ui-egui/src/reading/attachments/heif.rs` | HEIF photos (an iPhone's or a Mac's `.heic`) shown and previewed: heic-rs, pure Rust, its panics caught, as FigCraft takes them (9c73a6bf) |
| `craft-odf` (craft-libs) | yes: `crates/mime/src/attachments/office/odf.rs` | OpenDocument attachments' packages for their preview (#292): the zip, read a part at a time within the preview's limits, its CRCs checked and its manifest read for encryption |
| `craft-ods` (craft-libs) | not yet | It reads a whole spreadsheet into memory, every cell of every sheet, or refuses one past its limits: on a 20,000-row sheet 360 ms and 200,000 cells kept, where the preview shows 500 rows and reads them in 117 ms. Taken once it can stop after the rows a preview shows |
| `craft-xlsx` (craft-libs) | yes: `crates/mime/src/attachments/office.rs`, `crates/mime/src/outgoing/made/xlsx.rs` | The workbooks MailCraft's AI makes, their text as inline strings, never a formula. Excel attachments' previews: the workbook and its strings, and a sheet as a stream of rows stopped past the 500 shown, within the preview's limits (`craft-opc`'s and `craft-xml`'s). The same grid as MailCraft's own reader gave; 31 ms for a 20,000-row sheet where that took 14 |
| `craft-docx`, `craft-wordmodel` (craft-libs) | to write: `crates/mime/src/outgoing/made/docx.rs` | The Word documents MailCraft's AI makes: a text built on the word model, with Word's built-in styles and a bulleted list's numbering, and written as a package. Not to read: it builds the whole document from every part of the file, under limits a caller can't lower, for the paragraphs a preview shows, and a document whose main part is damaged has no preview. MailCraft's own reader takes just those parts |
| `craft-pptx` (craft-libs) | no | It builds the whole deck (its masters, animations, media and fonts) for the slide text a preview shows. MailCraft's own reader takes just those parts |
| `craft-proof` (craft-libs) | yes: `crates/ui-egui/src/rich_edit/spelling.rs` | Spelling as you type (#174), in the text and the subject, and the Spelling window (F7): the words it knows, its suggestions, the user's words. English is SCOWL (American, British, Canadian and Australian), from `craft-i18n`'s `language-data/` embedded at build time from `CRAFT_I18N_DIR` at the commit in `craft-i18n.rev` (CI and `release.yml` check it out and require it); English alone, as `.cargo/config.toml`'s `CRAFT_PROOF_EMBED=en` says, never a language pack. Built without it, English is craft-proof's built-in word list. Other languages are the system's Hunspell dictionaries |
| craft-fonts, craft-common-actions | yes | The fonts in releases; CI, packaging lint and the FreeBSD and Windows ARM64 builds |
| Dependabot, `SECURITY.md` | yes | Weekly grouped dependency updates; private vulnerability reports |
| `craft-update` (craft-libs) | no | Built for signed suite releases: it refuses unsigned builds on Windows and macOS (an Apple team of the suite's), skips pre-releases, and wants an asset's version to equal its tag's. MailCraft's own updater (`docs/updates.md`) takes its ways of telling installs apart instead |
| `craft-quit` (craft-libs) | yes: `apps/mailcraft/src/main.rs` | A close of the window quits a Mac through `terminate:` (`on_close_request`, last in `logic`), unless a question held it; nothing on the other systems. Its app menu isn't taken: MailCraft's own menu's Quit ends MailCraft even when a close only puts it in the tray, beside its Edit menu |
| `craft-dialogs` (craft-libs) | not yet | File dialogs that don't block the window (a macOS crash with a blocking one); every file picker would become ask-then-answer, and no Craft app uses it yet |
| `craft-i18n` | its English Language data only (see `craft-proof`) | Its catalogs are storytold's repository, for its apps; MailCraft's would move there by a PR to it. Its rule that a missing translation never fails is the opposite of MailCraft's |
| Flatpak OCI publishing (`flatpak-oci.sh`) | no | Publishes to storytold's registry from the shared release, which MailCraft's releases don't use; a Flatpak updates through the software installer |
| SonarCloud | no | Needs a SonarCloud project and token for ZIDAN44, and its coverage builds run on every push |
| Contributor credits (`contributors/`) | no | The generator is shared, but the About page credits are each app's own code, for one maintainer |
| Other craft-libs crates | no | Nothing to replace (audio, PDF, raster, fonts for documents), or a larger rewrite than they'd save (`craft-ui`, `craft-menu`, `craft-print`) |

## Crash safety

MailCraft must never crash; the rules are in `AGENTS.md`. `Session::run` (a command),
`Session::apply` (an event), lanes and the importer's lanes catch escaped panics. A damaged cache file or index is set aside, never fatal.

## Tests

- `model`, `mime`, `store`: unit tests, including hostile input.
- `net`: in-memory IMAP, JMAP, Graph, EWS, CalDAV/CardDAV, ManageSieve and LDAP servers (`fakes/`)
  drive accounts through the real pool. Local stubs stand in for SMTP, HTTP, DNS and OAuth.
  `serve_for_the_browser` (ignored by default) runs a JMAP server with CORS for the web app.
- `.pst` export and import round trips, including calendars, contacts, notes and tasks.
- Fuzz targets for every parser of network and disk input; see [Fuzzing](../fuzz/README.md).
- `engine`: commands against the sample mailbox and scripted events, plus every command with junk
  params.
- `ui-egui`: headless frames of every layout and dialog, and a check that every language catalog
  covers every interface string.
