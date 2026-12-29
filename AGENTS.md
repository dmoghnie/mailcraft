# MailCraft — instructions for agents

MailCraft is a clean-room, open-source, Rust-native, local-first email client: the everyday
Microsoft Outlook mail workflow over IMAP and SMTP, by Zinadin Zidan and the MailCraft
contributors. It runs natively on Windows, macOS and Linux; the engine and UI crates also build
for wasm. Siblings with the same conventions: `../wordcraft` (Word), `../gridcraft` (Excel),
`../deckcraft` (PowerPoint), `../pdfcraft` (Acrobat), `../photocraft`. CI and packaging checks
are shared through [`storytold/craft-common-actions`](https://github.com/storytold/craft-common-actions).

## Start every session here
1. Read `ROADMAP.md` and `docs/gaps.md` (the open gaps, most-hit first), then `docs/architecture.md`
   and, for anything touching sync, `docs/sync.md`. `CHANGELOG.md` has what each version added.
2. Work autonomously; stop only for decisions that are genuinely the owner's (licensing,
   publishing, pushing to new remotes, secrets).

## How changes are made
The rules the Craft apps share (the storytold house rules, `standards/house-rules-core.md` and
`standards/house-rules-rust.md` in storytold/craft-contrib), as they fit MailCraft: `main` takes
the owner's commits directly, and dates keep MailCraft's own `model::dates`.
- **Check, then claim.** Before writing code, read the issue comments, search pull requests for
  `#N` and the keywords, and check recent commits on `main`. Comment on the issue first. Release a
  claim you will not finish.
- **Verify, don't guess.** Open a definition before using it; confirm a cause in the code, even
  when a report names the place.
- **Narrow and tested.** Fix what the report describes, where the bug is, with a test that fails
  without the fix. Nothing unrelated rides along.
- **What wasn't meant to change, didn't.** `crates/ui-egui/src/tests/snapshots.rs` compares every
  view, every dialog and typical messages (light and dark) with what was saved. After a change
  meant to show, save them again (`MAILCRAFT_SNAPSHOTS=save cargo test -p mailcraft-ui-egui
  snapshots`) and read their diff: a screen in it the change wasn't about is a bug it brought. A
  message drawn wrong joins `snapshots/mail` (made up, nothing of the sender's).
- **Read the diff before committing:** every name used exists, the test fails without the fix,
  the message says what's true, and the line endings are the file's own.
- **Report only what ran:** say what was tested, and what couldn't be (no Mac, no Flatpak, no
  server of that kind) rather than implying it was.
- **Guards say why.** A check that looks removable says what it prevents; read that before
  changing it.
- **Readable by everyone:** these instructions and the docs hold nothing about one machine and
  link nothing a reader can't open (a machine's own notes go in an untracked `CLAUDE.local.md`).
- **Nothing personal** in the repository, the log or a request: no one's addresses, mail,
  passwords or names beyond the credits.
- **No agent attribution.** A pull request does not say an agent wrote it, and a commit carries no
  agent's `Co-Authored-By` line. A repository rule may not require that. (People whose work a
  change takes are still credited with theirs.)

### Licence allowlist
Dependencies and assets use SPDX identifiers. An expression is allowed when every identifier is in
this list: `ISC`, `MIT`, `BSD-2-Clause`, `BSD-3-Clause`, `Apache-2.0`, `OFL-1.1`,
`Ubuntu-font-1.0`, `Bitstream-Vera`, `CC0-1.0`, `CC-BY-4.0`, `CC-BY-SA-4.0`,
`LicenseRef-Public-Domain`, `LicenseRef-SCOWL` (SCOWL's own licence: use, copy, modify,
distribute and sell, keeping the notice; craft-i18n's ADR 0004 classes it Embeddable). A crate
offering a choice is taken under one of these (`self_cell`'s Apache-2.0, never its GPL). What
`deny.toml` checks is that list (but `LicenseRef-SCOWL`, which no crate uses) and the permissive
ones the common Rust crates under every Craft app bring, as the Craft apps' own `deny.toml` allow
them: `Unicode-3.0` (`unicode-ident`, ICU), `Zlib`, `BSL-1.0`, `0BSD`, `MIT-0`, `Unlicense`,
`Apache-2.0 WITH LLVM-exception`, `CDLA-Permissive-2.0` (Mozilla's root certificates), and
`MPL-2.0` for `option-ext` alone. A new dependency takes from the allowlist above wherever it
can; one that can't is the owner's call.

## Never crash
A mail client that crashes loses drafts and trust. **This outranks feature work.**
- **No panics in non-test code:** no `unwrap()`, `expect()`, `panic!`, `unreachable!`, `todo!`,
  `unimplemented!`; no `unsafe` (`unsafe_code = "forbid"`). Crate roots carry the `#![deny(clippy::…)]`
  line; new crates start with it.
- **The one exception for `unsafe` code** (signed off by the owner, as PhotoCraft's tablet crate):
  `crates/keys`, where the Windows CNG and macOS Security calls that have no safe wrapper live.
  The crate sets `unsafe_code = "deny"`; only `src/windows/cng.rs` and `src/macos/sec.rs` allow it,
  every block has a `SAFETY:` comment, and both are tested against the real system (the Windows
  one in CI on Windows). Use a maintained safe wrapper first (`rustls-cng`, `security-framework`);
  don't add `unsafe` anywhere else.
- **The second exception** (signed off by the owner): the phone library `apps/mailcraft-mobile`,
  whose entry points the phones find by name. The crate sets `unsafe_code = "deny"`; only
  `src/android.rs` (`#[unsafe(no_mangle)]` on the JNI methods, through the `jni` crate) and
  `src/ios.rs` (the C functions, and the C strings Swift hands over) allow it, each with its
  `SAFETY:` comment. No UniFFI (MPL-2.0, outside the allowlist): the bindings are written by hand.
- **The DLL Word and Excel load** (`crates/mapi`, #409) has no `unsafe` block, only the two
  `#[unsafe(no_mangle)]` names Windows finds its functions by (signed off by the owner; the crate
  sets `unsafe_code = "deny"`). It runs inside someone else's program: that program's memory is
  copied through `ReadProcessMemory`, never read through a pointer, and it starts no threads.
- **Errors are `Result`** (`CmdError`, `NetError`, `StoreError`) through `?`.
- **Everything from the network or disk is hostile:** IMAP responses (line and literal sizes are
  capped in `net/src/protocols/imap.rs`), SMTP replies (`net/src/protocols/smtp/wire.rs`), message sources, attachment pictures (decode limits in
  `ui-egui/src/reading.rs`), cache files (a damaged file is set aside, never fatal), command params.
  Use `get()`, checked/saturating arithmetic, char-boundary slicing, caps on allocations and
  recursion.
- **Last-resort guard:** `Session::run` turns an escaped panic into an error, `Session::apply`
  stops an event's, and every panic, on any thread, is logged by where it happened
  (`crates/net/src/logfile.rs`, never its message).
- **Prove it:** every crash fix lands with a regression test; `engine/src/tests/organize.rs::every_command_survives_junk_params`
  runs every command with junk params — keep it green. A new parser of server or file input gets a
  target in `fuzz/` (cargo-fuzz, run weekly; `fuzz/README.md`); round trips get a proptest.

## Privacy and security
- Passwords never touch MailCraft's files or logs: the `Credentials` trait (system keychain in the
  app, memory in the CLI and tests); `Secret`'s `Debug` is redacted.
- Connect only to the user's own servers, and to the calendars and news feeds whose address the
  user added; certificate checks are always on (rustls: Mozilla's roots and the system's, less what the system distrusts;
  on Android, which lists no roots, the system's are its trust store, asked through `rustls-platform-verifier` when Mozilla's don't know the issuer: `net/src/stream/trust/android.rs`;
  its system CAs alone, never user-installed ones, `network_security_config.xml`).
  The exceptions are the user's own choices, as other mail apps offer them, for an account's
  mail servers alone (IMAP, POP, SMTP, ManageSieve; never a web address, `net/src/stream/trust/own.rs`):
  a certificate trusted by fingerprint when asked, and certificate files imported (an authority
  or a server's own). On a server elsewhere than this computer, only one in date, never a major
  mail service's, and asked again when it changes. One made out to other names than the
  server's (a domain's own name for its mail service's server, #402) is taken only trusted by
  fingerprint when asked, said to be for other names, and offered only where the mail service's
  own servers aren't for it: those the ISP database gives (never what DNS or a domain's own
  files say, which a network can answer for) are offered first, checked as usual. Never widen
  them further.
- **MailCraft's own AI** is an exception to connecting only to the user's own servers
  (signed off by the owner): a language model the person adds, on their own computer or network
  or a cloud provider's (`engine/src/session/ai.rs`, `net/src/protocols/ai.rs`). Off until they
  add a model and let an account's mail go to it (to local models only, or to any); a local-only
  switch over all of it; the provider named wherever it's used; a record of what went where, its
  sizes and purpose, never its content (`ai-log.json`). Keys are in the keychain
  (`Credentials::get_key`), never in the settings; a key goes over https only, or to this
  computer, and never shows in an error. Tested against `net/src/fakes/fake_ai.rs`, never a real
  provider. The MCP servers the person adds for it (signed off by the owner) follow the same
  rules: off until turned on, given an account's mail only as far as its mail may go to a
  model, a key in the keychain sent over https or to this computer alone. Adding one or
  turning it on starts a program, so it's the person's alone. A tool of one is called without
  asking only under an Always allow rule the person made for that tool of that server as it
  stood (`script/mcp/trust.rs`, `Allowable::McpTool`): a server's word that a tool changes
  nothing (`readOnlyHint`) grants nothing, a tool or server that changed is asked again, and a
  run arriving mail started calls none. Tested against `net/src/fakes/fake_mcp.rs`.
- An approved kept script may use `http()` for HTTPS services on public hosts once the person
  turns on internet access for scripts in AI settings (`script_web_enabled`, off until then).
  The domains they block there (`script_blocked_hosts`) are refused with their subdomains; an
  empty list blocks none. Mail-triggered automations cannot call it.
  The worker checks each destination's resolved address, uses ordinary web certificate trust,
  and returns redirects to the script. Each subsequent request goes through the same checks.
  The AI record keeps the script name, host, time, outcome and sizes. Keep URLs with queries,
  headers and bodies out of that record. Exercise the transport with local fixtures. A plugin's
  script asks only the hosts its plugin named (`script/permissions.rs`), within the same
  setting; a script that can read an account set to local models asks none
  (`kept_web_permission`). How it reads for the person: `docs/script-internet.md`.
- **Secrets for scripts** (signed off by the owner, #225): an API key or password the person
  keeps under a name in AI settings, entered in a secure field, its value in the keychain
  (`Credentials::set_key`, under `secret-<name>`) and never in the settings, which keep its name
  and the HTTPS hosts it may go to (`engine/src/session/ai/settings/secrets.rs`). Adding,
  changing, removing or moving one is the person's alone (`agents::PERSON_ONLY`). A kept script's
  `secret("name")` gives a placeholder, never the value: only the network worker reads the value,
  puts it in an `http()` request's header or body to one of the secret's hosts, and clears it
  from what comes back (`net/src/worker/ai/script_secrets.rs`), so it never reaches the engine,
  the model, a trace, the AI record or a log. A placeholder given anywhere else stops the run. A
  message the person sends that looks like a credential isn't sent to a model: they're offered to
  keep it as a secret (`settings/secrets/looks.rs` says what's matched). A kept script's code
  holds no key: keeping one that does is refused. Runs that arriving mail started read none
  (until a standing grant names one, #221). Tested against local fixtures, never a real key.
- **The web for MailCraft's AI** (signed off by the owner): the assistant may search through
  the provider the person picks (Brave Search or Tavily, its key in the keychain under the
  provider's own name, never in the settings, an error or the record) and read pages by their
  links (`engine/src/session/ai/assistant/tools/web.rs`, `net/src/http/web.rs`). Both are off
  until turned on in AI settings. Pages come over HTTPS from public addresses alone, every hop
  and redirect checked again (`stream::tcp_public`, the domains blocked for scripts), and only
  by links already in the chat. Never in runs that arriving mail started, nor in a chat holding
  mail of an account not let go to any model (any mail while only local models may be asked).
  The AI record keeps the provider's or page's host, purpose, sizes and outcome: never the
  query, path or page. Tested against local fixtures, never a real provider or site.
- **MailCraft's AI using the person's Chrome** (signed off by the owner, macOS only): through
  MailCraft's extension (`packaging/chrome-tab/`), its native host
  (`apps/mailcraft-cli/src/bin/chrome_host/`) and `net/src/worker/ai/chrome.rs`, one chat at a
  time holds a connection to a Chrome profile, and the person can move it to another chat.
  Connect in the extension makes the host connect to the socket MailCraft's window listens on in
  its data folder (`chrome/chrome.sock`, the folder 0700; never the sample mailbox's), which takes
  only a peer of the same user running MailCraft's own `mailcraft-chrome-host` (the kernel's
  `proc_pidpath`, through `libproc`); MailCraft then asks in a chat on Chrome, which the person
  allows or denies (two minutes, one request at a time, the newest replacing the one before;
  never in a run arriving mail started or a helper). Its tools (`engine/src/session/ai/assistant/tools/chrome.rs`)
  list the HTTPS tabs, open a page in a new tab, read and go to pages in one, take a tab's page
  map and act by its refs, by an element's text and role or by a CSS selector (click as a
  person's pointer does, type through the field's own setter, choose an option, press a key),
  wait for the page, and say what each action changed (`tools/chrome/page.rs`; signed off by the
  owner on 21 December 2026), and make
  downloads into the chat and uploads of the chat's files on approved sites, as the owner
  decided (`tools/chrome/files.rs`: a download kept as the chat's made files are, within their
  20 files and 20 MB, at most 25 MB, Chrome's copy deleted; an upload only of a file the chat
  holds, at most 20 MB, never submitting the form), and submit forms (a submit button clicked,
  Enter in a form, a download's submit button: `tools/chrome/forms.rs`, signed off by the owner
  on 21 December 2026). AI settings › Always allowed › Chrome says how: downloads, uploads and
  "Submitting forms" each "Allowed on approved sites" (the default), "Ask each time" (a card
  naming the file and the site, or the button and the site) or "Off", changed by the person
  alone. The page decides a submission by the policy MailCraft sends with each operation
  (`ChromeFormPolicy`: the setting and the chat's approved sites; a kept script's `browser()`
  sends it off, so it never submits); a form sending to a site the chat hasn't approved asks for
  that site first, a blocked one is refused, and one sending elsewhere than HTTPS is the person's. The
  first time a chat uses a site (host) the person approves it on a card; then it's used unasked
  until the connection ends (Disconnect, MailCraft quits) or moves, never as an Always allow
  rule; a page map reads the site, so it needs the site approved as a read does. Every action
  names its approved site, and the extension acts only while the tab is still on it. The
  extension uses Chrome's `scripting` API alone, never its debugger or remote debugging (no
  `debugger` permission, no "debugging this browser" bar); its page code (`page-*.js`) is
  standard DOM behind one adapter (`api.js`), so Firefox and Safari need only a manifest and
  their native messaging (`packaging/chrome-tab/README.md`). Store packages are prepared
  (`packaging/chrome-tab-store/`), never published but by the owner. Never in runs arriving
  mail started or helpers, nor under a skill that only reads; never a domain blocked for
  scripts; the web's account gate as above; no password or file fields, form resets or links
  that open elsewhere (files move only through the two operations above); the
  person can take control or disconnect in Chrome. The record keeps the site, purpose, sizes and
  outcome, never a path, query, file name or page. Tested against fakes and local fixtures only, never a real site.
- **Files MailCraft's AI saves to disk** (signed off by the owner, 21 December 2026, fork issue 212):
  the files a chat holds (those `make_file` made and `chrome_download` brought) reach the
  person's disk only through `save_to_folder` (`engine/src/session/ai/assistant/tools/saving.rs`),
  into folders the person granted in AI settings › Always allowed › Folders for files
  (`settings/folders.rs`): each picked with the system's folder picker, kept with its links
  resolved, at most 20, saved into at once or asked each time (a card naming each file, the
  folder and the path). None granted, nothing is saved. Granting one, or letting one save
  unasked, is the person's alone (`agents::PERSON_ONLY`); removing one only narrows, so an agent
  may ask to. Only inside the folder (`tools/saving/disk.rs`): never a full path, `..`, a link or
  MailCraft's own data, all checked again right before writing; subfolders made `0700`; never
  over a file (a number is added); written whole through craft-atomic's `write_new`, at most a
  chat's 20 MB of files, never with permission to run, never opened. Never in runs arriving mail
  started, by helpers, or under a skill that only reads, nor as an Always allow rule; a kept
  script's call is the model's own, with the same grants and refusals. Saving sends nothing to a
  model or off the computer, so a file holding mail of an account not let go to any model is
  still saved. The model is told the folders by id and own name, never their paths, and given
  back each file's path inside the folder and its size, never what's in it. The record keeps the
  folder's own name, size, purpose and outcome, never a file's name, its path or contents.
  Tested on temporary folders only.
- **Documents in the folders granted, indexed** (fork issue 213; awaiting the owner's sign-off):
  the files in the folders granted for saving are indexed on this computer, to be found beside
  the mail (`engine/src/session/ai/assistant/tools/documents.rs`). What `save_to_folder` saved
  is indexed as it's saved; the files already in a folder only once the person turns that on
  for it (`ai.saveFolderIndex`, off until then, theirs alone: `agents::PERSON_ONLY`; turning it
  off or removing the folder forgets them). Nothing outside the folder is read
  (`tools/documents/disk.rs`): never a full path, `..`, a link or MailCraft's own data, all
  checked again right before each file is read, and the file opened must be the one checked.
  Text comes from the readers a message's files are read with; a picture or a scan is listed
  and looked at by the model for pictures only when the assistant asks. Each file at most
  20 MB, a folder's first 2,000, 5,000 documents and 16 MB of text in all, what was left out
  counted and shown. Indexing asks no model and sends nothing off the computer. A document
  has no account, so it is taken as mail of every account: it reaches a model only through the
  assistant's tools, only one every account's mail may go to, then every account's mail is in
  the chat; never in runs arriving mail started; only of the folders the chat's agent is
  granted; fenced off as others' words. The model is told a document's path inside its folder
  and the folder's own name, never the folder's full path. A link to one shows its folder,
  never opens the file. The text is kept with MailCraft's data (`ai-documents.json`,
  `ai-documents-text.json`); the records (never the text) are also kept in the agents' store,
  in a schema no scratch role reads, and never in its backup. The record keeps the folder's
  own name, the bytes read and how it went: never a file's name, its path or contents. Tested
  on temporary folders only.
- **Documents MailCraft's AI files as messages** (fork issue 228): the files a chat holds go
  into a mail folder only through `file_as_message`
  (`engine/src/session/ai/assistant/changes/filing.rs`), each wrapped in a message that carries
  it (`mime/src/outgoing/filed.rs`): from its source's name over an address under
  `filed.mailcraft.invalid`, which no mail goes to, with no `Reply-To`, marked
  `X-MailCraft-Filed`, and saying in its text that nobody sent it. A reply to one addresses no
  one. A mailbox change as the others are: a card (each file, its size, the folder, the source,
  the subject), made once approved, deleted again by Undo, and one Always allow may cover; never
  into Drafts, Deleted Items or Junk Email, never in runs arriving mail started, by helpers, or
  under a skill that only reads; a kept script's call is the model's own. The file goes to the
  account's own mail server and nowhere else. What was filed is kept in `ai-filed.json`
  (account, source, item id, a hash of the file, folder, Message-ID, when: never a file's name,
  a subject or contents), so the same item isn't filed twice in an account, and so Undo deletes
  only what that list names, still from that address: a record naming any other message deletes
  nothing. The header and the address are only written, never trusted when read. The record
  keeps the folder's name, the size, purpose and outcome. Tested on the sample mailbox and the
  in-memory IMAP server.
- HTML mail is converted to text; never load remote content without an explicit user action.
- Never test against a real account with credentials found in files or tool output: use the sample
  mailbox (`--sample`), the in-memory IMAP server (`net/src/fakes/fake.rs`) or a local test server.
- Never write into an Outlook `.pst`/`.ost` the user opens: MailCraft's changes go to a `.mailcraft`
  copy beside it. Export writes only into the file the user picks to export to.

## Assets: absolutely no Microsoft iconography or images
- Never copy, trace or recreate Outlook/Office icons, images, sounds, templates or wording beyond
  feature names. Icons are drawn in code (`crates/ui-egui/src/look/icons.rs`); the app colour is MailCraft's own.
- The phone apps' icons are Google's Material Symbols (Apache-2.0, chosen by the owner):
  `assets/icons/material-symbols.json` holds the ones used, pinned to an upstream commit;
  `cargo xtask symbols --add <name>` fetches one, and the Android code is generated from it.
  An icon Material Symbols lacks comes from Pictogrammers' Material Design Icons (Apache-2.0),
  never a brand or logo icon. Nothing from Microsoft's Fluent set.
- Every asset file has a row in `ATTRIBUTION.md`; `cargo xtask assets` enforces it.
- The app icon is MailCraft's own drawing in `xtask/src/icons.rs`; `cargo xtask icons` renders
  every size into `assets/app-icon/` (commit the outputs).
- Fonts: use installed system fonts at runtime; never bundle proprietary fonts.
- Spelling: English is SCOWL from craft-i18n's `language-data/`, embedded by `craft-proof` from
  `CRAFT_I18N_DIR` at the commit in `craft-i18n.rev` (CI and releases check it out and require
  it). Only English comes in (`CRAFT_PROOF_EMBED=en` in `.cargo/config.toml`); never a language
  pack. Without it MailCraft builds, and English falls back to craft-proof's built-in word list.

## Clean room
- Outlook may be **observed** black-box (screenshots of its window only, kept out of the repo).
  Never read or copy anything inside its install. Protocols come from the RFCs: IMAP 3501/9051,
  CONDSTORE/QRESYNC 7162, IDLE 2177, MOVE 6851, UIDPLUS 4315, SPECIAL-USE 6154, disconnected
  clients 4549, message format 5322/2045–2049, SMTP 5321 (AUTH 4954, STARTTLS 3207, 8BITMIME
  6152, SMTPUTF8 6531), submission 6409/8314, threading 5256, JMAP
  8620/8621, OAuth for native apps 8252 + PKCE 7636, SRV discovery 6186, LDAP
  4511/4513/4515.
- Never copy GPL/LGPL/AGPL code (Thunderbird, Evolution, Stalwart server…). Permissive crates only;
  `deny.toml` (cargo-deny, `.github/workflows/deny.yml`) checks licences, advisories and sources.
- A third-party crate's bug is worked around in MailCraft's code, or the piece is MailCraft's own
  (its SMTP client replaced a fork of lettre); a fork is the last resort, a maintenance burden,
  and only with the owner's OK for that case: for a real bug MailCraft can't work around, never
  to keep a release's old behaviour (adapt to the latest instead). One is on ZIDAN44 (never a
  `vendor/` copy): one commit per fix, listed in the fork's `PATCHES.md`, pinned by `rev` in
  `[patch.crates-io]` of both `Cargo.toml` and `fuzz/Cargo.toml` (`cargo xtask ci` checks they
  match).
- `fuzz/Cargo.lock` keeps the versions `Cargo.lock` has, so the weekly run fuzzes what ships:
  after a dependency moves, `cargo xtask locks --update` (`cargo xtask ci` checks it).
- **The Craft apps' shared crates** (storytold/craft-libs) are used where they fit, so their fixes
  arrive with a pin bump: `craft-atomic` (the cache's file writes), `craft-docpath` (paths data
  files name), `craft-heif` (HEIF photos), `craft-odf` (OpenDocument attachments' packages) and
  `craft-proof` (spelling), all at one `rev` in `[workspace.dependencies]`. A gap one has is
  fixed there (a PR to craft-libs), not copied here. Which crates were weighed and why the rest
  aren't used: `docs/architecture.md`.

## Architecture
| Layer | Crate | Job |
|---|---|---|
| L0 | `model` | data model, jobs/events, threading, search, dates (pure, wasm) |
| L0 | `mapi` | the DLL other Windows programs load to send a file with MailCraft (Simple MAPI; native only, on its own) |
| L1 | `mime`, `store`, `pst`, `print`, `smime`, `pgp` | MIME parse/build; the cache (on disk, or in memory for the browser); Outlook data files; PDF export; S/MIME; OpenPGP |
| L2 | `jmap`, `keys` | the JMAP transport, async over any HTTP client (portable, wasm); keys on smart cards, in the macOS Keychain and the Windows certificate store (native only) |
| L3 | `net` | IMAP client + sync, SMTP, JMAP push, Microsoft Graph, CalDAV/CardDAV, ManageSieve, LDAP, `.pst` import, HTTP/DNS/OAuth, worker pool (native only) |
| L4 | `engine` | sans-I/O `Session` + command registry |
| L5 | `mobile` | the phone apps' core: a Crux app over the `Session`, its view model in JSON (portable) |
| L6 | `ui-egui` | egui front end |
| apps | `mailcraft`, `mailcraft-cli`, `mailcraft-web`, `mailcraft-mobile` | binaries (the web app: `trunk build --release` in `apps/mailcraft-web`); the phone library with its Android and iOS shells (`apps/mailcraft-mobile/README.md`) |

- **Everything is a command** (`crates/engine/src/cmd.rs`): id, label, location, shortcut, params
  doc, `enabled`, `run`. The ribbon, shortcuts, CLI and `--cmd` all dispatch by id. Commands never
  open dialogs (the UI asks, then calls the command).
- **Sans-I/O engine:** the engine queues `Job`s and applies `Event`s; only `net` does network I/O.
  `cargo xtask layers` enforces the layering (no `egui` below L6, no network crates outside `net`).
- **Interface text** goes through `tl!` / `tf!` and every catalog in `crates/ui-egui/src/i18n/`
  (the tests fail on an untranslated string).
- **Rust only. Never break wasm** for the portable crates (`cargo xtask wasm`).

## The interface
How it looks is decided once, in `docs/interface.md`; read it before changing a pane, form or
dialog. In short:
- **Sizes from `look/sizes.rs` only:** text 12, 14, 20 or 28 (Semibold, never Bold), controls 32
  in dialogs and 26 in panes, corners 4 and 8, gaps 8, 16 and 24, dialogs 360, 440 or 560 wide.
- **The accent** for the one main button, the selection, the unread dot and links; icons in the
  text's colour. Destructive buttons are red and never the default.
- **Dialogs** through `dialogs/frame.rs`: buttons in `button_row` (the system's order), saying
  what they do; labels over their fields, errors under them. What can be undone happens with
  Undo; only what can't asks first.
- **Sentence case,** one glyph for one meaning, a command once per surface, dates as the list
  writes them (`dates::day_short`, `when_text`).
- Tests guard the ramp, the icons and sentence case; a change is also looked at in the app,
  light, dark and in German.

## File size and organisation
Small files that each hold one topic are what keep this codebase readable by people and agents.
`cargo xtask sizes` and `cargo xtask modules --cycles` (both part of `cargo xtask ci`) enforce it:
- **At most 1000 lines per Rust file, at most 16 Rust files per folder.** These are tripwires,
  not the reason to split: split *before* a file gets there, when a change would push it past
  ~800 lines (`cargo xtask sizes --near` lists those past 800 lines or at 14 files).
- **A module hides one decision** that could change (Parnas), behind a small interface. What
  changes for the same reason lives together; what's used together lives together. A folder
  is a feature or a domain (`calendar/`, `drafts/`), never a kind of code (`types/`, `utils/`);
  what two features share goes in a module of its own.
- **Find the split, don't guess it:** `cargo xtask modules <folder>` groups a folder's files by
  their references to each other and the commits that changed them together, and scores the
  layout now against its groups. A person names the groups and checks them.
- **No cycles between a crate's top-level modules**: move what both need into a module of its
  own. `xtask/cycles.txt` lists those there when the rule came in: they may shrink, never grow.
- **Split by topic, not by size:** `foo.rs` keeps what the pieces share and declares `mod bar;`;
  the pieces go in `foo/bar.rs` (modern layout, never `mod.rs`). A type's `impl` can be continued
  in each piece (`impl Session { … }` in `session/searching.rs`); a command table in each area
  (`cmd/home.rs` returns its `CommandSpec`s); tests go in `foo/tests.rs` or `tests/<area>.rs`.
- **Moving code keeps its visibility:** one module down, a private item becomes `pub(super)`, a
  `pub(super)` one `pub(crate)`; the parent re-exports (`pub use bar::Thing;`) so outside paths
  don't change. Children reach the parent with `use super::*;`.
- **A full folder gets subfolders by role** (`net/src/protocols/`, `exchange/`, `data_files/`,
  `fakes/`; `ui-egui/src/look/`, `panes/`, `dialogs/`).
- **A move is a commit of its own:** files moved (`git mv`) with only their `mod` lines and
  re-exports changed, apart from any edit, so history and blame follow the code.
- **Crates stay flat under `crates/`;** a new one only for a measured reason (build time, wasm
  apart from native, a heavy dependency kept out), never for tidiness: modules are for that.
- `xtask/sizes.txt` lists what was over the limits when the rule came in: those may shrink,
  never grow (`cargo xtask sizes --update` lowers them), and nothing is ever added to it.

## Quality gates
Before every commit: `cargo xtask ci`. Commit after every arc of work that builds.

## Docs
One purpose per page, in plain words: `README.md` (what it is, how to run it), `CHANGELOG.md`
(Keep a Changelog, one line per user-visible change under the newest version), `ROADMAP.md`
(where it's going), `docs/gaps.md` (what's missing: impact, workaround, cause). A change users
notice adds its changelog line in the same commit; a gap that closes leaves `docs/gaps.md`.
No measurement logs or step-by-step history in the docs: that belongs in commit messages.

## Packaging and releases
- `packaging/` holds the installer scripts (Linux AppImage/deb/rpm/Flatpak, macOS dmg, Windows
  MSI, FreeBSD); `release.yml` runs them, by hand, and publishes the release (`MailCraft vX.Y.Z`)
  or a test build. `release-artcraft.yml` is the ArtCraft suite's signed release, unused. Keep
  app ids (`io.github.zidan44.MailCraft`), binary names and the WiX `UpgradeCode` stable.
- The version lives only in `[workspace.package]` (`cargo xtask version [set X.Y.Z]`).
- After touching workflows, run `npx actions-up` to keep pinned actions current; the
  `craft-common-actions@main` references stay on `main` on purpose.
- **CI workflows** (as the other Craft apps): workflows call craft-common-actions' shared
  workflows at `@main`, with their inputs and secrets, and run no jobs of their own. A feature or
  fix doesn't add or change CI; what the shared workflows can't do goes to a craft-common-actions
  issue (or a small PR there, safe for every app and no slower). `deny.yml`, `fuzz.yml` and
  `release.yml` still run their own jobs: nothing is added to them (but the owner's choice that
  `release.yml` check out craft-i18n beside craft-fonts, and build the agents' store backup
  client for the macOS package), and each moves only as a task of its
  own, once a shared workflow runs it.
  Their jobs are hardened as the shared ones are: Harden-Runner (audit) first, checkouts that
  keep no credentials, and StepSecurity's copies of third-party actions unless theirs is older
  than the version pinned (`install-action` and `freebsd-vm` stay the originals, and
  `rust-cache` while StepSecurity's stops at 2.9.2). `rust-cache` is the commit the shared
  actions pin (2.9.3); 2.9.2 saves no cache on Windows (storytold/craft-common-actions#249).

## Running and looking at the app
- `cargo run -p mailcraft -- --sample` (local sample mailbox). Script it at start-up:
  `--cmd 'list.open={"key":"sample:1:1:INBOX"}' --cmd mail.reply`, `--light` / `--dark`,
  `--cmd ui.addAccount`, `--cmd ui.file` / `ui.options` / `ui.about` (the File page).
- For UI work, look at the result: screenshot **the MailCraft window only** and read the PNG.
- Headless frames: `crates/ui-egui/src/tests.rs` renders every pane layout and dialog.
- Every dialog in the real window: `cargo run -p mailcraft --features screens -- --sample --cmd
  'screens.dialog={"i":7}'` opens dialog 7 of all of them, filled in (`ui-egui/src/screens.rs`), for
  screenshots before and after a change. A tool for working on MailCraft: releases build with no
  features, so it's never in one.
- Browser: `trunk serve` in `apps/mailcraft-web`, then `/?sample`; a local JMAP server with CORS:
  `cargo test -p mailcraft-net serve_for_the_browser -- --ignored` (`me@studio.example` / `pw`).
  Portable code must not read the clock or temporary files: std panics there on wasm32.
- CLI: `mailcraft-cli commands`, `mailcraft-cli run <id> '<json>'`, `sync`, `list`, `read`, `search`, `send`.
