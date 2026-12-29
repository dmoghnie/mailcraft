# Fuzzing

Every parser that reads network or disk input has a fuzz target here, because MailCraft must never
crash on hostile input (see "Never crash" in [AGENTS.md](../AGENTS.md)). The targets live in a
workspace of their own, so the main build never needs a nightly toolchain.
`.github/workflows/fuzz.yml` runs every target once a week.

That workspace has a `Cargo.lock` of its own. It keeps the versions the main one has, so the
fuzzers test what MailCraft ships: after a dependency moves, run `cargo xtask locks --update`
(`cargo xtask ci` fails while the two differ).

## Run a target

You need Linux, macOS or WSL, a nightly toolchain, and cargo-fuzz (`cargo install cargo-fuzz`).

1. Go to this folder: `cd fuzz`.
2. Run the target with its seeds and dictionary. This runs `imap` for five minutes:

   ```bash
   cargo +nightly fuzz run -O imap corpus/imap seeds/imap -- -dict=dicts/imap.dict -max_total_time=300
   ```

The fuzzer keeps what it finds in `corpus/` and `artifacts/`. Git ignores both folders.

## Add a target

1. List the target in `fuzz/Cargo.toml` and write its source in `fuzz_targets/<target>.rs`. When
   that folder is full, put the source in a subfolder named for its role (for example
   `fuzz_targets/store/`).
2. Add at least one seed file in `seeds/<target>/`.
3. Add a dictionary in `dicts/<target>.dict`. libFuzzer stops when a dictionary is missing.
4. Run `cargo xtask fuzz` (part of `cargo xtask ci`). It checks that every target has all three.

## Fix a crash

1. Find the input that crashed in `artifacts/<target>/`. The weekly run also keeps it as a
   downloadable artifact.
2. Replay it: `cargo +nightly fuzz run -O <target> <file>`.
3. Fix the code.
4. Add a regression test next to the code you fixed.

## What counts as a crash

- Every panic counts, even one that `catch_unwind` would catch.
- `pst` treats every checksum as correct, so damage reaches the code behind the checks.
- `pst_append` does so on half its inputs, and there only a panic counts: such a file can hold
  anything. On the other half a damaged file must give an error, and adding mail must leave the
  earlier messages unchanged.
- Some `pst` and `pst_append` seeds are written by tests run with `MC_PST_SEED` or
  `MC_PST_ANSI_SEED` set. The tests are `pst/tests/pim_written.rs` and `pst_export/tests/ansi.rs`,
  both under `crates/net/src/data_files/`. `level-255` in both (a B-tree page at an impossible
  level) is written by `crates/pst/src/write/btree/tests.rs` with `MC_PST_LEVEL_SEED` set.
  `offline-4k` in `pst` (an offline copy in 4 KiB pages, its blocks compressed, as Outlook 2013
  and later keep them) is written by `crates/pst/src/ndb/tests/relay.rs` with `MC_PST_4K_SEED`
  set to the seeds' folder.
- The `msg` seed holds the sample of `crates/net/src/data_files/msg/tests.rs`, which a test
  checks; that test writes it again with `MAILCRAFT_WRITE_SEED=1` set.

## Targets

| Target | What it reads |
|---|---|
| `mime_parse` | A message source: parse, summary, search text, HTML, attachments, the headers rules name |
| `reports` | A delivery status notification or a read receipt, whole or as a report's status part: read without a crash, its recipients and fields capped |
| `msg` | An Outlook message file (`.msg`): properties, recipients, files, attached messages, named properties |
| `index_text` | A message source read for the search index |
| `html` | An HTML body: text, layout, CSS, links, pictures, trackers, read as Outlook reads it (conditional comments, VML) |
| `ical` | iCalendar, written and read back; WebDAV `multistatus` replies, a `PROPPATCH`'s among them |
| `vcard` | vCard, written and read back |
| `ai_facts` | What a language model answered when asked what's to act on in a message: read without a crash, its lists capped |
| `ai_commitments` | What the model for quick decisions answered when asked for the commitments in a message, or whether later mail fulfils one: read without a crash, at most five kept, each text capped |
| `file_text` | A PDF (whole or by its pages), or a Word, Excel or PowerPoint file, read as text for MailCraft's AI: no crash, its text capped |
| `files_index` | A message's files read as text for search (within the index's caps), and one read by its pages for MailCraft's AI: no crash, its text capped |
| `pdf_pages` | A scanned PDF's first pages drawn as JPEG pictures for MailCraft's AI: no crash, no more pages than asked |
| `picture_fit` | A picture drawn smaller to send to MailCraft's AI (too wide, or too big for a model): no crash, a JPEG a model takes |
| `ai_script` | A script MailCraft's AI wrote, its calls answered by made-up data: it ends, bounded, without a crash |
| `ai_credentials` | What's said to MailCraft's AI, or a kept script's code (a plugin's too), looked through for a key or a password, each found replaced by `secret("name")`: without a crash |
| `ai_script_answer` | A language model's answer to a script's question asked with a JSON Schema, and the schema: read and checked against it without a crash |
| `ai_web_answer` | What the web gives MailCraft's AI: Brave Search's or Tavily's answer to a search, or a page fetched (HTML, text or PDF, by its `Content-Type` or first bytes): read without a crash, its results, text and links capped |
| `ai_chat_file` | A chat with MailCraft's AI as it's kept, sealed or plain: read with its key, another or none, without a crash; a sealed one opens only with its key, and anything sealed reads back the same |
| `ai_memory_file` | What MailCraft's AI remembers, as it's kept: read without a crash, entry by entry within its caps, and written and read back the same |
| `ai_agents_file` | MailCraft's agents, as they're kept: read without a crash, each within its caps and none of an id twice, written and read back the same; the automations given their agents from it without two of one id |
| `cron` | A schedule as cron's five fields, typed for an automation or kept with one: read without a crash; one that reads is written and read back the same, says itself in words, and its next runs come one after another in zones whose clocks change; one that doesn't says why |
| `ai_memory_vectors` | The vectors MailCraft's AI recalls memory by, as they're kept: read without a crash, entry by entry within its caps, each one a model could have made, and written and read back the same |
| `backup` | A backup file of what the browser keeps: read, written and read back |
| `backup_locked` | A file of a backup locked with a password: read in chunks without a panic, sealed and read back the same, and refused cut short, changed, made longer or read as another file |
| `backup_manifest` | A folder backup's `backup.json` read, written and read back, every file it lists inside the backup, and a locked one's header (its key's costs capped); dated backups' folder names read back; a restore's record beside a data folder naming only the folders a restore makes |
| `backup_schedule` | A data folder's backup schedule (`backups.json`): read, written and read back |
| `agent_open_marker` | What the agents' store reads beside its folder as it opens: the open marker (which path, computer and folder had it open) and this computer's id file |
| `feed` | A news feed (RSS, Atom), and its items as messages |
| `feed_json` | A news feed in JSON (JSON Feed), and its items as messages |
| `feed_page` | A web page looked through for the feeds its site has |
| `http` | HTTP answers, whole and streamed; `Content-Range`; release data and `SHA256SUMS.txt`; a language model's reply, whole or streamed as events with its tool calls, whose errors never show its key; a model's embeddings |
| `imap` | A whole IMAP session, including a folder sync |
| `smtp` | A whole SMTP submission: replies of one line or several, in any character set, each sign-in, the message sent |
| `jmap` | JMAP sign-in, sync, push events and URLs |
| `ldap` | A search filter as it's typed, then an LDAP directory's side of a session: its sign-ins, its root entry, searches and their pages, the servers it names |
| `mcp` | What an MCP server on the web sends MailCraft's AI, as JSON or events: its tools, a tool call's answer, and what it asks of MailCraft (a model's answer, the person's) |
| `mcp_sign_in` | What an MCP server on the web and its sign-in server say of signing in: a 401's challenge, and their metadata |
| `ews` | Exchange Web Services answers: an Exchange mailbox's Inbox rules (their exceptions and forwards too), read, written and read back, what MailCraft doesn't show of them kept; colleagues' free/busy times; which folders changed; the work time Outlook keeps for a mailbox (and Microsoft Graph's), read and written back |
| `graph_rules` | Microsoft Graph's Inbox rules: read, written and read back, their exceptions and forwards too, what MailCraft doesn't show of them kept |
| `login_items` | What a Mac's `sfltool dumpbtm` prints of the items that start at sign-in, read for whether Login Items allow MailCraft's launch agent |
| `window_backup` | What MailCraft's window answers `mailcraft-cli backup` over its socket, and the backup a request asks for: no crash, an answer's texts and lists capped and read back the same, an ask only for a full path |
| `search` | The query language, dates, the **Advanced** form, JMAP filters, modified UTF-7 |
| `data_file` | A damaged account data file |
| `data_folder` | A damaged data folder's own files |
| `search_index` | A damaged search index |
| `search_meaning` | Search by meaning's damaged vectors: opened, searched, thinned and added to |
| `photo` | A JPEG or PNG with its location removed |
| `opml` | A list of news feeds from another reader (OPML) |
| `pdf` | A message printed: a picture read from any bytes and embedded, tables laid out on pages |
| `smime` | BER, signatures, encrypted mail, certificates, `.p12` files |
| `pgp` | OpenPGP keys (one's own as the browser keeps them too), encrypted and signed messages, detached and cleartext signatures; PGP/MIME, inline PGP, Autocrypt headers and attached keys |
| `pst` | A `.pst` file (Outlook data file), patched or whole |
| `pst_append` | Mail added to a `.pst` file and removed; other messages stay unchanged |
| `import_checkpoint` | An import checkpoint, read and written back |
| `pst_item` | A `.pst` mail item built from hostile property values |
| `pst_props` | HTML bodies and 8-bit strings in their code pages |
| `pst_recurrence` | A recurrence pattern, read and written |
| `pst_pim_text` | Contact and task text, exported and read back |
| `sieve` | Another program's Sieve script, read for the automatic reply it sends |
| `signature` | A signature as HTML code or a saved web page |
| `signature_details` | A message's text read for the phone numbers and web addresses in its signature, and for the addresses the reading pane makes links of |
| `tls_hello` | A server's answer to the hello asking what older encryption it takes: records, its hello, certificates, a DHE key |
| `tnef` | `winmail.dat` (TNEF): files, body, attached messages, compressed RTF |
| `uuencode` | Files written into a message's text with uuencode, alone and as a message's text |
| `office` | A Word, Excel, PowerPoint or OpenDocument attachment read for its preview: as the whole file, and its XML parts in a zip |
