# Known gaps

This page lists what MailCraft still lacks against the everyday Outlook mail workflow, most-hit
first. Each item says who it affects, what to do meanwhile and why it happens.

See [what comes next](../ROADMAP.md) and [what each version added](../CHANGELOG.md); a gap that gets
fixed moves to the changelog. Some things are left out on purpose; they are listed under
[Not planned](#not-planned).

## Open

### 1. Dragging attachments out on a Wayland-only desktop

- **Impact:** You can't drag an attachment out of MailCraft on a Wayland-only desktop, or when
  `MAILCRAFT_WAYLAND=1` is set, nor a message from the list onto a message being written in a
  window of its own (#270). Dragging works on Windows, macOS and X11.
- **Workaround:** Run under X11 or XWayland (the default), or use **Save**.
- **Cause:** winit 0.30 can't start a drag on Wayland. winit 0.31 can, with
  `ActiveEventLoop::start_drag` (rust-windowing/winit#4571), once egui and the Craft forks move
  to it. Wayland doesn't tell an app where its windows are, so a message let go over another of
  its windows can't be told from one let go anywhere else.

### 2. Signed updates and releases

Test builds update themselves ([how test builds update](updates.md)). These parts are missing:

- **Impact:**
  - The builds aren't code-signed (Windows SmartScreen, macOS notarization): an update is
    checked by the project's own signature on the release's checksums
    ([signed updates](updates.md#signed-updates)), not by a certificate the system knows.
  - On a standard (non-administrator) macOS account, a copy in `/Applications` isn't replaced.
  - Every tester gets a new build within the hour. There is no staged rollout.
  - Each update downloads the whole installer. There are no delta downloads.
  - On macOS, after each update the system asks once whether MailCraft may read its passwords
    from the keychain.
- **Workaround:** On a standard macOS account, keep MailCraft in `~/Applications`. On macOS,
  choose **Always Allow** when asked (it lasts until the next update).
- **Cause:** Code-signing certificates (Windows, Apple) are paid for and in a person's or a
  company's name. The keychain
  ties an app's passwords to its Apple developer team, and a build signed without an Apple
  certificate has none, so each build is a new app to it; a designated requirement by bundle id
  doesn't change that.

### 3. OpenPGP: what isn't done yet

- **Impact:** In the browser, your own OpenPGP key is kept locked with its passphrase, which is
  asked again each time the page is opened (Unlock… in File › Info › Security): there's no "keep
  unlocked in this browser" for it, as there is for a certificate. Someone else's key is
  imported from a file in the desktop app only; in the browser theirs come with their mail
  (Autocrypt headers and attached keys), and one that carries more withdrawals than a read
  checks holds the page up while every one is checked. Inline PGP is read in a message that is
  one text (plain, HTML, or both versions of it), alone or with attachments beside it; files
  encrypted on their own (`.pgp` and `.gpg` attachments) aren't decrypted, and a block in HTML
  sent with its pictures (`multipart/related`) isn't read. A cleartext signature in an HTML
  message is checked against the text read back from the HTML, so one whose text the HTML didn't
  keep exactly can't be checked. A message whose encryption follows its recipients (S/MIME's
  too) goes in plain text once one of them can't receive it encrypted, and so does its draft on
  the server. MailCraft encrypts with version 4 keys (SEIPDv1), so a correspondent with only a
  version 6 key can't be encrypted to. A key's trust comes from where it came from (their own
  mail, or a file you imported): there's no web of trust and no key servers.
- **Workaround:** Give the passphrase after opening the page, or use the desktop app, which
  keeps the key in the system's keychain; import someone's key file there. Save an encrypted
  attachment and decrypt it with GnuPG. Ask for version 4 keys.
- **Cause:** Keeping the key unlocked between visits would seal its passphrase with the
  browser's own key, as a certificate's password is (gap 7), and that isn't done for OpenPGP
  keys yet. The browser's file picker is wired for your own key, not yet for someone else's, and
  a page has no other thread to check a key on away from the window. An attachment encrypted on
  its own needs a way to show what it held. Only a text with nothing but attachments beside it
  is looked into, so a block placed among content of an attacker's own, such as HTML and its
  pictures, is never decrypted into it (EFAIL). The rest is left for later.

### 4. Newsletters nested past what's read

- **Impact:** A newsletter whose copy for Outlook has more than 200,000 elements shows the copy it
  gives other programs (as a browser shows it), not Outlook's. Past four dozen tables one in
  another, any message is shown as text, its columns in it, rather than laid out with its
  colours and widths; and a style sheet's rules don't reach elements more than 256 deep, which
  keep only the styles written on them.
- **Workaround:** None needed for most: newsletters have a few thousand elements and nest far
  fewer tables. Most newsletters also have a link at the top to see them in a browser.
- **Cause:** The cap on elements bounds the time and memory hostile mail takes to read. The
  layout's work grows with each table nested, and each element's style rules are matched against
  all those around it.

### 5. EteSync

- **Impact:** MailCraft can't sign in to an EteSync account itself. EteSync encrypts contacts,
  calendars, tasks and notes end to end, with its own protocol (Etebase).
- **Workaround:** Run EteSync's own bridge, `etesync-dav`, which offers the account as a calendar
  and contacts server on this computer. In MailCraft, add an account and, under its form, click
  **Add a CalDAV and CardDAV account**: the address `http://localhost:37358/`, the EteSync user
  name, and the password the bridge shows (not the EteSync password). Calendars and
  contacts sync both ways, and task lists the bridge offers as a CalDAV server's (not tried
  through the bridge); it doesn't offer notes.
- **Cause:** It needs an Etebase client of MailCraft's own: the Rust library EteSync publishes
  brings C libraries with it (OpenSSL and libsodium), which MailCraft doesn't build with.

### 6. Spelling: what isn't checked yet

- **Impact:** Spelling (as you type, in the Spelling window and before sending) is checked in
  the interface's language only: a message written in another language has its words marked as
  misspelled, and nothing is checked when there's no dictionary for the interface's language
  here. In the browser, only English is checked.
- **Workaround:** Install a Hunspell dictionary for your language (Linux: the `hunspell-xx`
  package; macOS: `.aff` and `.dic` files in `~/Library/Spelling`; any system: LibreOffice and its
  language's dictionary), and use MailCraft in that language. Add to dictionary keeps a word for
  good.
- **Cause:** The checker is the Craft apps' shared `craft-proof`, whose English is SCOWL from
  storytold's `craft-i18n`. The other languages' dictionaries there are download packs, mostly
  under GPL, LGPL or MPL, which MailCraft doesn't ship; it brings no dictionaries of its own for
  them. A message's own language isn't worked out, so the interface's is the one checked.

### 7. Screen readers: what isn't read yet

- **Impact:** In a message's text, a quoted block (the earlier message under a reply) isn't told
  as a quote, a table's header cells are told as cells, not as its columns' or rows' headers,
  and a link in a line of right-to-left text is read as text. Beside the calendar, a calendar's
  tick is read as "Shown: click to hide it", without saying which calendar or that it's a tick
  box; and in an event's form, its title, dates and times are among the boxes read by what's in
  them alone.
- **Workaround:** A table's first row and first column usually name its columns and rows.
- **Cause:** The text a message is drawn from doesn't mark which of its lines are quoted or which
  of a table's cells are headers. A line of right-to-left text is laid out whole, for egui to put
  it in order, so its links aren't parts of their own. The calendars' ticks are drawn without
  saying what they are, and those boxes aren't tied to the words by them.

### 8. Archiving: what isn't done yet

- **Impact:** The calendar and tasks have no AutoArchive settings of their own: their old items
  follow AutoArchive's default settings, and **Clean up old items** takes them only with **All
  folders**. A series that never ends, has an occurrence after the day, or has more than 2,000
  occurrences stays whole, and notes aren't archived. Events in a calendar only read (someone else's, one subscribed to by its link)
  and tasks in a list that can't be changed here stay. On an Exchange or Microsoft 365 account,
  **Do not AutoArchive** is kept on this computer alone, and a message's expiry is known only once
  its source is here; an IMAP folder that can't keep keywords refuses the mark.
- **Workaround:** Delete or export such items by hand, or give a folder that holds what must stay
  **Don't archive this folder** in its **Properties**.
- **Cause:** In MailCraft the calendar and tasks aren't folders, so they have no **Properties** to
  hold settings. A series is one item, so its past occurrences can't leave without the ones to
  come; one whose rule Outlook's pattern can't say goes into the file as its occurrences, 2,000
  at most, so a longer one isn't taken whatever its rule. The archive takes events and tasks, not notes. The mark is a message keyword, which only
  IMAP keeps; Exchange's and Microsoft 365's listings don't carry the `Expires` header.

### 9. The first day of the week off a Mac

- **Impact:** Until a first day of the week is chosen, it's the one a Mac is set to, and elsewhere
  the one the system's region starts weeks on, not the first day Windows or a Linux desktop may
  be set to apart from it.
- **Workaround:** Choose the first day of the week in **File › Options › Calendar**, on Windows
  or Linux as the system's.
- **Cause:** Off a Mac, a system's own first day is kept in its own settings (Windows' region
  settings, a desktop's locale), which MailCraft doesn't read: it takes the region from the
  system's language and region (the `sys-locale` crate) alone.

### 10. Finding a time: what isn't done yet

- **Impact:** The Scheduling Assistant's days start with the meeting's: its band is dragged
  among them, not to a day before. A guest is made optional by their name in the assistant
  alone, not in the guests' box. Exchange's own suggested times aren't asked for. **Rooms…**
  lists no rooms on Exchange Online (Microsoft 365) or SOGo, and shows no room's size or what's
  in it; on Exchange it lists the rooms of the organisation's room lists alone, as Outlook's Room
  Finder does. A room SOGo turns down (booked at that time) leaves the meeting unsaved on the
  server, the sync saying why each time, until its time or its room is changed. Where MailCraft
  mails a meeting's invitations, a room invited by its address alone (not picked from
  **Rooms…**) gets one by mail too, as a person does.
- **Workaround:** For days before the meeting's, change its date. Open the Scheduling
  Assistant to make a guest optional. Invite a room **Rooms…** doesn't list by its address: its
  server answers for it all the same, and its times show in the assistant.
- **Cause:** The assistant draws the days its form asks the guests' times for, from the
  meeting's on; the guests' box holds addresses alone, with no place for a guest's role. The
  search goes over the times MailCraft has (the calendar's, and the guests' free/busy times),
  which works for every kind of account, where the servers' own suggestions (Exchange's
  `SuggestionsViewOptions`, Microsoft Graph's `findMeetingTimes`) come from those servers alone.
  Microsoft Graph lists rooms only to an app allowed to read the organisation's places
  (`Place.Read.All`), which MailCraft isn't; SOGo names its rooms as people (`INDIVIDUAL`) to the
  calendar apps, and refuses a booking
  that clashes as the meeting is stored, where other servers have the room decline it.

### 12. People's photos: what isn't shown yet

- **Impact:**
  - On Gmail (Google Workspace), colleagues show their initials, not the photos their
    organisation has, and your account shows its initials too.
  - On Exchange Online (Microsoft 365), colleagues' photos and your own show only once
    **Allow searching the directory…** has been given in the address book, unless your
    organisation lets MailCraft's mail sign-in read photos. Until then, initials.
  - A contact's picture can't be taken away in an Exchange Online account's contacts.
  - The phone apps show initials everywhere: they show no photos yet.
- **Workaround:** Save the photo in the person's contact (here, or in Outlook or on a phone):
  a contact's own picture is shown wherever the person is. On Exchange Online, take a
  contact's picture away in Outlook.
- **Cause:** Google gives an organisation's people and their photos through its People API's
  directory permission (`directory.readonly`). MailCraft asks Google only for mail, calendars
  and CardDAV contacts, and none of those covers the directory. Microsoft lets an app read
  people's photos with `User.Read` or `User.ReadBasic.All`. MailCraft's mail sign-in doesn't
  ask for either (asking would make every account sign in again); the directory's own sign-in
  has `User.ReadBasic.All`. Microsoft's API deletes users' and groups' photos, but not a
  contact's. The phone apps' view of the session carries initials and colours, not photos.

### 13. Meetings: what isn't done yet

- **Impact:** A new time for one occurrence of a series can't be proposed from its invitation. An
  account with calendars only (no mail) can't delegate a meeting. Invitations already in the
  Inbox aren't offered as an account is added: Invitations in the Inbox… in the calendar finds
  them.
- **Workaround:** Suggest the occurrence's new time in a reply to the organizer. Delegate from an
  account with mail, or in the server's web calendar.
- **Cause:** A proposal is made for the meeting as a whole; one for an occurrence would have to
  name it. A delegate is told by the account's mail: without mail, the server would have to tell
  them, and Nextcloud and Stalwart don't (Nextcloud doesn't tell the organizer whom either).

### 14. Tasks on CalDAV servers: what isn't done yet

- **Impact:** Microsoft To Do's checklist items aren't synced. There is no board nor timeline of
  tasks (Outlook's Tasks has neither): the list arranged by status, with tasks dragged between
  its headings, is what there is. A task's files (`ATTACH`) are kept as they are, not shown. In
  Microsoft To Do a repeating task made, moved or done here starts on the day it's due, and one
  moved to a day its repeat hasn't (a Friday, for every Monday and Wednesday) goes to the next
  it has. To Do gives a day back as a time in UTC alone: one set 11 hours behind UTC (American
  Samoa) is a day late on a computer elsewhere, as that's New Zealand's summer midnight too. A
  task made from a message in an Exchange account doesn't link to it, as one in a CalDAV task
  list does. A calendar that holds events as well as tasks (SOGo's, Radicale's) can be renamed
  from Tasks but not deleted there. Times of day and subtasks are a CalDAV task list's alone:
  tasks kept on this computer, in Exchange or in Microsoft To Do are by day, with no subtasks.
- **Workaround:** See a task's files or Microsoft To Do's checklist items, and delete a calendar
  that holds tasks, in the server's own web page (Nextcloud's Tasks, Microsoft To Do) or in
  Thunderbird.
- **Cause:** A collection is taken for a task list only when it says it takes `VTODO`s: one
  that says nothing (SOGo's calendars' `.ics` and `.xml` views) isn't, so tasks don't go where
  they'd be lost; deleting one that holds events would delete them too. Outlook keeps tasks by
  day with no subtasks, and a task's message as a file in it: Exchange's tasks are written field
  by field, files aside. Microsoft To Do's checklist items aren't separate task resources, and
  it counts a repeat from the start day, moving the due day.

### 15. Everything with one person: what isn't done yet

- **Impact:** Its files and links come from the newest 300 of the messages with them on this
  computer; mail not downloaded yet (an account kept online only) isn't counted, and it says how
  many. Its search reads the text of all their downloaded mail, through the index the mail
  search uses, but a message not indexed yet is read from its source, and one search reads 200
  such messages at most; mail not downloaded is searched by its subject, names and first lines.
- **Workaround:** Open a message to download it; let indexing finish for an older message to be
  found.
- **Cause:** It's made from what's on this computer, nothing asked of a server. Each message
  read for files and links is read and parsed as the window opens it, so more would hold the
  window up.
- **Impact:** The numbers and web addresses offered for their contact come from the newest five
  of their messages with a signature. Each kind comes from the newest signature that has any of
  it, so a second number that only an older signature gives isn't offered.
- **Workaround:** Type the other number into their contact.
- **Cause:** Signatures don't say what kind a number is, so an older number can't be told from
  one they've changed.
- **Impact:** Someone writing from an address their contact doesn't have is pointed out only
  when their mail gives the contact's full name, no other contact has it, and MailCraft doesn't
  warn that the sender may be impersonating them (a contact's name from a free-mail address or
  an unrelated domain); their contact's own
  view doesn't list the other addresses they write from.
- **Workaround:** Add their other addresses to their contact to see them as one person (only
  once you know the address is really theirs).
- **Cause:** Anyone can write under a name, so a name alone is never taken for the person, and
  finding every sender under a contact's name means reading every folder's list each time the
  view opens.

### 16. AI agents: what isn't done yet

- **Impact:** With MailCraft closed, and not working in the background (on a Mac,
  [gap 45](#45-work-in-the-background-what-isnt-done-yet), which keeps the mail and the index
  current and answers agents' reads), what agents read is what's on this computer: a message not
  downloaded yet is listed without its text. A search finds words through the search index
  MailCraft keeps while it's open, so mail that came after it last ran, and every message of an
  account it hasn't indexed yet, is searched by its text, 1,000 messages at most, as the answer
  says. Working in the background or not, a command, a change to the agents' store or renewing a
  claim on a task starts the window. A command starts MailCraft only where the CLI can: not from inside a Flatpak, nor on
  Windows or Linux from a `mailcraft-cli` with no MailCraft beside it; and a MailCraft that takes
  more than a minute to open (a big data file being checked) fails the call, nothing run.
- **Workaround:** Open MailCraft for the agent, and a folder to download its mail; try a call
  that timed out again once MailCraft is open.
- **Cause:** Only the open window asks you about a command and keeps the index up to date. The
  Flatpak sandbox can't start another program, the CLI looks for MailCraft beside itself (on a
  Mac, through macOS too), and an MCP client gives a call about a minute.
- **Impact:** An organisation's profile that lets agents reach only its own domains' accounts
  (`agents`) knows an account by its own address alone: one whose address is of another domain
  is kept from agents even when its server is the organisation's, and one of its domains
  reaches them whatever server it's on.
- **Workaround:** The profile names that other domain too; or the person turns an account off
  under **File › Options › AI agents**.
- **Cause:** The profile names mail domains, not accounts or servers, and an account's domain is
  its address's.
- **Impact:** Agents' scratch tables are on macOS and Linux only, and kept scripts can't reach
  them. Every session can read, in the catalogue, other sessions' table, column, index and view
  names, their views' queries, columns' defaults, constraints and indexes' expressions, and their
  tables' size and estimated row count (never the rows). An ended run's tables stay 30 days,
  unless the person keeps them, drops them sooner in File › Info, or restores a backup.
- **Workaround:** Agents on Windows keep working data as scratch values. Name tables for what
  they are, not for what's in them, and keep what's private in rows, not in a view's query or a
  default.
- **Cause:** An agent's statements run on a connection that logs in as its session's own role,
  which needs the desktop store's PostgreSQL server; Windows' and the phones' stores run inside a
  helper with no such socket. PostgreSQL
  lets every role read the catalogue.
- **Impact:** An agent's session can read, in the catalogue, the size and estimated row count
  of search by meaning's tables in the agents' store, and so about how many messages and
  accounts are embedded; never a vector, a message's identity, an account or a model.
- **Workaround:** None needed for the vectors themselves, which no agent's role can read.
- **Cause:** PostgreSQL lets every role read the catalogue, and the store's quota needs an
  agent's connection to measure tables by size; hiding the catalogue from it would break
  PostgreSQL's own tools on that connection. Search by meaning's tables are in a schema no
  agent's role can use.
- **Impact:** A script run on its own (`script.run`, an agent's draft run) reaches no agents'
  store. A kept script's agent session lasts past a restart only where the keychain keeps it:
  a portable copy gives the script a new session at each start, so it no longer owns the
  channels it made or the tasks it offered.
  MailCraft's own scripts, a plugin's, and those kept before 0.46 get a new session when they're
  renamed, and a plugin's scripts get new ones when it's turned off and on again. A script taken
  away from the command line (deleted, one of those renamed, its plugin turned off or an earlier
  revision restored) leaves its old session's credential in the keychain, unused.
- **Workaround:** A kept script whose work should outlast a portable copy's restart offers its
  tasks to anyone and publishes on a channel open to everyone. Delete, rename and restore
  scripts, and turn plugins off, in MailCraft's window.
- **Cause:** A script run on its own can't wait for the person to allow a change. A portable
  copy keeps in this computer's keychain only the sign-ins the person asks it to. A session is
  kept under the script's own id; those scripts' ids come from their names (a plugin's from its
  plugin's too, so its scripts stay its own), and a plugin's scripts leaving with it forget their
  sessions. The command line holds credentials in memory, so it can't reach the keychain.
- **Impact:** The task board follows the session selected in **File › Info › Agent sessions**,
  not the assistant's conversation switcher. The phone apps can't end a session: one a phone's
  agent is done with stays a member of its conversations.
- **Workaround:** Select the session in File › Info to see its tasks alone. A phone's agent that
  is done stops using its session; the phones have no task board, so it holds no tasks.
- **Cause:** The assistant's conversations aren't agent sessions in the store, so there's no
  session to follow there. The phones' agent tools have no end yet.
- **Impact:** Agents are told of new mail (`wait_for_mail`, `mailcraft://mail/arrivals`, the
  channel push) only while MailCraft or its background agent runs; with neither running (always
  on Windows and Linux with the window closed), mail that came meanwhile is found only by asking
  what came since a time (`since`), which goes by the messages' dates. Only Inboxes are told of.
- **Workaround:** Keep MailCraft open, or (on a Mac) working in the background; an agent catches
  up with `since` after MailCraft starts again (`reset`).
- **Cause:** The feed of new mail is in the memory of the MailCraft that downloads the mail.

### 17. An organisation's profile: what isn't done yet

- **Impact:** The browser build reads no profile: none of its settings, locks or rules apply
  there. Locks hold in MailCraft on this computer, not for someone with an administrator's
  rights or another mail program.
- **Workaround:** What must hold everywhere (a disclaimer, encryption) is set on the mail server
  too.
- **Cause:** A web page can't read the computer's policy files, Group Policy or a configuration
  profile. Locks are a program's own, which its user's system can override.

### 18. Work and school accounts: Need admin approval

- **Impact:** Where an organisation doesn't let its people approve apps that read mail, **Sign in
  with Microsoft** stops at **Need admin approval**, and the account can't be added.
- **Workaround:** An administrator approves MailCraft once for everyone, or the organisation
  gives its own app in its profile ([how](oauth.md#your-organisation-needs-to-approve-mailcraft)).
- **Cause:** The organisation's own setting. Microsoft's default leaves apps that read mail to an
  administrator, but for a few mail apps it names, and MailCraft isn't one. MailCraft's Microsoft
  app has a verified publisher, which is enough only where the organisation lets people approve
  such apps for mail.

### 19. Starting at sign-in: a portable copy, Flatpak and Snap, a Mac's Login Items

- **Impact:** **File › Options › General › Start MailCraft when you sign in** isn't offered in a
  portable copy, nor in the Flatpak or a Snap.
- **Workaround:** A portable copy on Windows: a shortcut to `mailcraft.exe` in the Startup folder
  (type `shell:startup` in Explorer's address bar). The Flatpak: the desktop's own list of apps
  started at sign-in (GNOME Tweaks' Startup Applications, KDE's Autostart).
- **Cause:** A portable copy leaves nothing on the computer, and the path it would name changes
  with the USB stick's drive letter. A sandbox starts an app at sign-in only through its Background
  portal, which MailCraft doesn't ask yet.
- **Impact:** On a Mac, the option shows MailCraft turned off among the apps allowed in the
  background (**System Settings › General › Login Items**, **Login Items & Extensions** from
  macOS 15) only some seconds after MailCraft starts or the option is turned on (from 1 to 41
  seconds were seen); it shows on meanwhile. A change made there shows as long after Options
  open, or the window comes back to them.
- **Workaround:** Give it a moment: the option follows Login Items by itself, and says where to
  allow MailCraft.
- **Cause:** An app reads its own Login Items switch through Apple's ServiceManagement framework,
  which Rust reaches only with `unsafe` code, kept out of the app. MailCraft reads the list
  `sfltool dumpbtm` prints instead: every user's items, slow to come.

### 20. Backups: what isn't done yet

- **Impact:** A backup restored from the window (**Restore a backup…**) is brought back only when
  MailCraft is next opened: MailCraft offers to quit, but doesn't open itself again. The folders
  it sets aside stay beside the new ones, taking as much room again, until you delete them
  (**Delete…** beside each in **File › Options › Data files › Backups**); one set aside by a
  test build before that was offered isn't listed there. `mailcraft-cli restore` still restores
  only into a data folder that has nothing in it yet.
- **Workaround:** Open MailCraft again after quitting; delete a `… before restore …` folder that
  isn't listed yourself once the restored mail is as you want it. For the command, quit
  MailCraft and rename its two folders first, or restore from the window.
- **Cause:** Opening MailCraft again after it ends needs a helper of each system's that waits for
  it to close (as updates have), which restores don't have yet. The folders set aside are kept as
  they were, in case the backup wasn't the one wanted; only those a restore marked as it finished
  are offered to be deleted, so a folder named like one by hand never is. The command is a second
  process: it can't tell that MailCraft has its folders open, so it never replaces what's there.
- **Impact:** A restore at the start waits while another program has the mail open, but sees
  only a data file or the folder layout held open: a program that starts on the same mail during
  the few seconds the restore takes, or one that has only read the settings, isn't seen, and its
  writes can go into the folder set aside or over the restored settings.
- **Workaround:** Quit `mailcraft-cli` and agents' MCP servers before opening MailCraft to
  restore.
- **Cause:** No lock is held on the data folder as a whole by every program that uses it; the
  restore asks the data files' and the folder layout's own.
- **Impact:** A data file kept outside MailCraft's data files' folder isn't in a backup:
  MailCraft's copy of an Outlook data file opened as a mailbox, kept beside that file, and a POP
  account's data file taken where it was. The backup names each one it left out (in its
  `backup.json`, and as the window and `mailcraft-cli` say after it's made and restored).
- **Workaround:** Back those files up with a backup program of your own, and open the Outlook
  data file again after a restore on another computer.
- **Cause:** A backup copies the data folder and the data files' folder. A file elsewhere is
  named by its own path, which another computer doesn't have.
- **Impact:** Backups locked with a password (**Lock backups with a password** in **File ›
  Options › Data files › Backups**, or `mailcraft-cli backup --password-stdin`) can't be
  restored without it: MailCraft can't recover a forgotten one. Backups made before locking was
  turned on stay plain, and each locked one keeps the password it was made with. A locked
  backup still shows when it was made, how many files it holds and about how big each is.
- **Workaround:** Keep the password somewhere of your own, such as a password manager. Delete
  plain backups made before, or keep them on an encrypted drive (FileVault, BitLocker, LUKS).
- **Cause:** The key is made from the password alone (Argon2id) and kept nowhere. Locking
  encrypts what a backup holds, its files' names and its list of them, not the folder's own
  record of the backup or the size of each file.
- **Impact:** A portable copy can't lock its scheduled backups nor restore a locked backup from
  the window: the card says the password couldn't be kept.
- **Workaround:** Use `mailcraft-cli backup --password-stdin` and `mailcraft-cli restore` with
  the portable copy's `--data`.
- **Cause:** The password of locked backups is kept in the system keychain, and a portable copy
  keeps nothing of its own there.
- **Impact:** A locked backup of a data file MailCraft has open needs room for one more copy of
  that data file on its own drive while it's made: the copy is taken there first, then
  encrypted into the backup and removed. Should MailCraft end while it encrypts, that
  unencrypted copy stays beside the data file, hidden, until MailCraft next starts.
- **Workaround:** Keep free space on the data files' drive at least as large as the largest data
  file.
- **Cause:** The store copies an open data file as it is at one moment into a file it writes
  whole; the backup is encrypted from that copy, which never goes to the backup drive
  unencrypted.
- **Impact:** `mailcraft-cli backup` copies each data file itself, whole and byte for byte,
  when it can't reach MailCraft's window: one on another screen (another Linux display, another
  Windows session), one of a MailCraft older than 0.46, or one that doesn't take the request
  within ten seconds (as it starts). It does the same with MailCraft quit while another program
  writes the data files (`mailcraft-cli sync`, an agent's MCP server). A data file written all
  the while is then copied again each time it changes, and after eight tries the backup fails,
  saying the file kept changing.
- **Workaround:** Run the command on the screen MailCraft's window is on, or back up from the
  window (**Back up now** in **File › Options › Data files › Backups**, or the schedule there);
  or run it with MailCraft and other `mailcraft-cli` commands quit.
- **Cause:** The command reaches the window through the socket a second launch uses, named for
  the data folder and the screen, so it finds only a window on its own screen. Only the process
  that has the data files open can copy them as they were at one moment while it writes them.
- **Impact:** The agents' store goes into a backup, and into a copy of the data folder, as
  MailCraft last saved it: every five minutes while something changes, and as it quits. What
  agents wrote since is in the store, not in the copy; carried on from, the window says when that
  backup was made. The backup holds at most 64 MB: past that (agents' memories with many
  embeddings, say), or with the disk full, it stops being brought up to date, and the window says
  so once. On Windows MailCraft keeps no such backup yet (#108): its backups, from the window or
  `mailcraft-cli backup`, leave the store out and say so, and a Windows store copied to another
  kind of processor can't carry on.
- **Workaround:** Quit MailCraft before copying its folder, or wait five minutes after agents
  last wrote. With MailCraft quit, a backup whose store's own backup fell behind takes the
  store's database files instead. On Windows, quit MailCraft and copy the `agent-store` folder
  beside the rest by hand.
- **Cause:** The store is PostgreSQL's files, which can't be copied whole while it writes; its
  backup is read in one transaction and written whole, within the size every backup of the
  store keeps to, and Windows' helper process doesn't take it yet (#108), nor marks the store
  open, so a backup there can't tell whether its files are being written.
- **Impact:** Search by meaning's vectors, kept in the agents' store on a computer, aren't in
  its own backup, `agent-store-backup.json` (a copy of its database files has them). A store
  carried on from that backup, or set aside, has none: the next pass takes again those the older
  files beside each account's search index hold, which are what was embedded before the move to
  the store. Mail that came since has a vector in the store alone, so it is sent to the
  embedding model again, within its budget, and the AI record lists it. Once the older files
  are gone too (a data folder copied without them, or a later release that removes them),
  every account's mail is sent again.
- **Workaround:** Copy the data folder whole, the search index's folders with it, with MailCraft
  quit, so the store's database files are copied rather than its backup.
- **Cause:** The vectors can be made again, and a large mailbox's would take the store's backup
  past the 64 MB it keeps to. The older files are never written once the store keeps the
  vectors.

### 21. Tables in a message being written: what isn't done yet

- **Impact:** Cells are merged only with the cell to their right or below, one at a time: a
  block of cells can't be picked and merged at once. A column's width is set only by dragging
  its line (not typed, nor by keyboard), and in a table whose columns are shares of it (one
  made with **Table**, or pasted so), a column inserted or deleted makes its columns alike
  again. Rows' heights, a table's lines and its cells' shading can't be changed. A picture in a
  pasted cell, or put in a cell, is left out, and so are bullets, numbering and indents set in a
  cell (shown while it's typed in, gone once it's left); its paragraphs all line up as its first
  does. A cell holding a table of its own isn't typed in (its row and column can still be
  inserted or deleted).
- **Workaround:** Merge again to take in more cells; drag the lines again after changing the
  columns. Format the table where it was made (Excel, a web page) and paste it again for lines,
  shading or pictures.
- **Cause:** A table is kept beside the message's text as the HTML it goes out as, and each
  change lays it out, changes it on its grid of rows and columns, and writes it again. The
  editor picks one cell at a time, so a block of cells has no selection to merge; widths are
  shares of the table (or pixels, as a pasted table has them), shared out evenly again when
  the columns change. A cell's text is written as lines of formatted text, lined up as the
  cell is: pictures, tables, lists and indents inside a cell aren't written into it.

### 22. A portable copy's notifications in the notification centre

- **Impact:** On Windows, a portable copy's new-mail notification clicked once its banner has
  gone, in the notification centre, does nothing; one clicked while it shows brings MailCraft
  forward at that mail (#273). An installed MailCraft's does from the notification centre too.
- **Workaround:** Click MailCraft on the taskbar or in the notification area; the mail is at the
  top of the Inbox.
- **Cause:** Windows answers a click in the notification centre by starting the program a link
  in the notification is registered for (`mailcraft:`). The installer registers it for everyone;
  a portable copy writes nothing to the registry, and Windows doesn't start a link one program
  registers for its user alone from a notification.

### 23. Moving an event to another calendar: what isn't done yet

- **Impact:** An event moves to another calendar of its account from its form's **Calendar** box,
  by dragging it onto that calendar in the side pane, or from **Move to calendar** on its
  right-click menu, but not between a Microsoft 365 account's calendars. A meeting on a CalDAV
  server that won't move items stays in its calendar, and one on the server isn't moved to this
  computer's.
- **Workaround:** On Microsoft 365, move it in Outlook on the web.
- **Cause:** Microsoft Graph has no move for an event: it would be made anew in the other
  calendar and deleted from its own, which sends a meeting's guests a cancellation and the
  meeting again. (An on-premises Exchange account has one calendar of its own.) A meeting is
  moved with a WebDAV MOVE, which tells no one; copied and deleted instead, a server that
  schedules sends the guests the meeting again (Stalwart did), or a cancellation.

### 24. Rules on a header by its name: what isn't done yet

- **Impact:** A rule can test any header by its name (`X-Mailer`, a service's own header), but a
  message whose header MailCraft hasn't read is left alone by a rule that depends on it, whether
  the rule asks for the header or for its absence. Its headers aren't read for:
  - Mail arriving on an Exchange account over EWS whose source isn't downloaded ahead (by default
    the newest 40 messages of up to 2 MB each).
  - Mail arriving on a Microsoft 365 account over Graph more than 20 messages at a time (coming
    back online, say) whose source isn't downloaded ahead; mail with attachments never is.
  - Mail that came before a rule named its header: **Run now** reads the header from the
    message's source only when that's kept on this computer, and from no more than 1,000 sources
    a run.
  - It compares the header's first 256 characters, and the rules name at most 16 headers between
    them.
  - Neither a header test nor a List-Id test can be an Exchange server's rule.
- **Workaround:** Open the messages once (their sources are then kept here) and run the rule
  again; for Exchange, a rule of MailCraft's own rather than one on the server.
- **Cause:** MailCraft's rules run on the message list's entries, which keep only the headers
  some rule names, few and short. EWS lists a message without its headers, and so does Graph's
  folder listing (asked for them, its pages came slowly enough to time out). **Run now** reads
  sources on the window's thread, and what it reads isn't kept on the entries, which only the sync
  writes. Exchange's server rules have no test of one header, only of words anywhere in them.

### 25. Groups in a message's To: what isn't done yet

- **Impact:** An Exchange Online account's distribution groups can't be expanded in To, Cc and
  Bcc, as an on-premises Exchange (EWS) account's are (#321). An Exchange account's own contact
  groups don't come in, and a contact group made in MailCraft for an Exchange account stays in
  an address book on this computer (**Contacts on this computer**), not in Outlook. A group made
  in MailCraft on Nextcloud shows there as a single contact, not as a group. A group holds at
  most 500 members: one of more (on a server, or imported) can't have its members changed in
  MailCraft, and a server's can only be deleted. One of more than 500 people (the groups inside it counted in), or with groups
  more than 8 deep inside it, isn't sent to.
- **Workaround:** Put the group's people in by hand, or write from an on-premises Exchange
  account. For an Exchange account, make the group in Outlook and import it from an Outlook data
  file, or keep it in MailCraft on this computer. On Nextcloud, use its contact groups
  (categories) there. Change a group of more than 500 where it was made, or split it into
  groups inside one.
- **Cause:** Graph lists a group's members only with directory permissions MailCraft doesn't ask
  for, and has no contact groups of a mailbox's own; MailCraft doesn't read or write EWS's
  contact groups. Nextcloud keeps its groups as categories of contacts, not as cards of their
  own. What syncs: a group on a CardDAV server is a card of its own (vCard 4's `KIND:group` and
  `MEMBER`, or Apple's `X-ADDRESSBOOKSERVER-KIND` and `X-ADDRESSBOOKSERVER-MEMBER` in a book of
  vCard 3.0 cards, as iCloud's), read and written both ways, its members cards of that address
  book (a contact from elsewhere goes in by its address); one imported from an Outlook data
  file stays on this computer.

### 26. Exchange rules that do more than MailCraft's

- **Impact:** A rule's parts MailCraft doesn't show (Outlook's conditions such as *sent only to
  me* or *with specific words in the message header*, a copy to a folder, a changed importance,
  a reply with a saved message, a text alert) are kept as they are and said only as "more that
  MailCraft doesn't show"; they can't be changed here, nor can a change be saved that needs one
  of their kind (a second importance beside one kept, say). The editor shows one exception, and
  one condition: a rule with several exceptions, or several people or words in a condition
  beside another, is edited around them, shown in words and kept. A reply's saved message can't
  be written here, so a new rule can't reply with one. A forward to a name from the
  organisation's directory (a list or a contact the server gives by its directory path) shows
  by that name: the editor says mail to it may leave the organisation, without telling whether
  it does. A rule for every message, and one that copies, are MailCraft's own there, run while
  it's open (#494).
- **Workaround:** Change those parts in Outlook or Outlook on the web; the rest of the rule can
  be edited here after. A directory name's address is on its card in Outlook's address book.
- **Cause:** MailCraft's rules have no such conditions or actions, and the editor shows one
  condition, one exception and one action; a reply's message is an item kept in the mailbox, not
  part of the rule. A directory path isn't looked up in the directory for its address. Microsoft 365 changes rules one request at a time, so two rules moved
  together can be left half moved if the server fails between them.

### 27. Calendar colours: what isn't done yet

- **Impact:** A colour chosen for an Exchange or Microsoft 365 calendar shows on this computer
  only: Outlook and other devices keep the calendar's own. So does one chosen for someone else's
  calendar, one only read, or one subscribed to by its link, as the menu says. An on-premises
  Exchange (EWS) account's calendars have MailCraft's colours, not their own.
- **Workaround:** Set the colour in Outlook or Outlook on the web: MailCraft shows a Microsoft 365
  calendar's at the next sync, for every device alike.
- **Cause:** Microsoft Graph writes a calendar's colour only as one of its own ten named
  themes (`color`); the colour it reads (`hexColor`) can't be written. EWS has no calendar
  colour. Someone else's calendar would change for them too (Radicale keeps one colour for
  everyone), and a calendar subscribed to has no server to write it to.

### 28. Two Exchange accounts behind a proxy that pools its connections

- **Impact:** Two accounts of different people on one on-premises Exchange server that signs in
  with NTLM, behind a proxy that passes requests on over a shared set of its own connections to
  the server (Envoy, as it's set up by default), can be answered as each other: a request goes
  on the server connection the other account signed in, and Exchange answers it for that one (an
  Inbox listed as the other's, a folder refused "access denied"). One account, or a proxy that
  keeps each client connection to its own, isn't affected (#342).
- **Workaround:** Keep one of the two accounts in another program, or ask the server's
  administrators to keep each client connection to one of the server's (Envoy's
  `connection_pool_per_downstream_connection`), as NTLM needs.
- **Cause:** NTLM signs in a connection, not a request: once signed in, MailCraft's requests
  carry no sign-in, and the proxy hands each to whichever of its connections is free, signed in
  by either account. Signing every request in again would take two more round trips each.

### 29. Following up mail sent: what isn't done yet

- **Impact:** A message in Sent flagged in Outlook, by a rule, or in MailCraft on another
  computer isn't marked complete by a reply here (#297). Outlook's flag for the recipients isn't
  offered. A reply in Junk Email or Deleted Items doesn't count, on purpose: mail there isn't
  an answer you have; moved out (**Not junk**), it counts. A draft with a follow-up, sent from
  another mail program rather than MailCraft (Outlook, from an Exchange or Microsoft 365
  account's Drafts), may take its `X-MailCraft-Follow-Up` field, the day due and the reminder's
  time, to the recipients.
- **Workaround:** Mark those complete by hand, or flag the message again in MailCraft here.
  Send a draft with a follow-up from MailCraft, or clear its follow-up before sending it
  elsewhere.
- **Cause:** What's watched for a reply is the mail flagged in MailCraft on this computer, kept
  in its own data. A flag that comes from the server doesn't say who set it, or that a reply
  should end it. A draft's follow-up travels in the draft's header, the one place MailCraft on
  another computer reads, and a program sending the draft may keep fields it doesn't know.

### 30. Automatic replies: what isn't done yet

- **Impact:** A formatted reply changed here keeps what the message editor holds (bold,
  colours, fonts, lists, links, pictures written into it), not what it can't: pictures from the
  web, tables, a background. On an IMAP server replies are plain text. Being shown away and
  declining invitations are done by MailCraft, not the server: an invitation that comes while
  MailCraft is closed is declined when it next gets your mail. A series' meetings in the time
  away aren't declined (#330).
- **Workaround:** Change such a reply where it was made. Decline a series' occurrences from
  the calendar.
- **Cause:** The editor writes MailCraft's own mail-safe HTML, which is what keeps the server's
  hostile HTML out. MailCraft's Sieve script sends a text reply (`vacation` without `:mime`).
  Neither Exchange Web Services nor Microsoft Graph keeps the calendar choices with the replies,
  and JMAP and Sieve have none. Declining one occurrence of a series would need a choice for
  each.

### 31. Printing: what isn't done yet

- **Impact:** On Windows, **Print** opens the PDF in the viewer rather than Windows' print
  dialog, and **Quick print** prints only where the PDF's app gives a print command (Edge, Windows'
  own viewer, gives none); on a Mac, **Print** opens the PDF in Preview rather than the print
  panel (#329).
- **Workaround:** Print from the PDF viewer (Preview's and Edge's **Print** are the system's
  dialog).
- **Cause:** Windows' print dialog and its printing (GDI, XPS) and AppKit's print panel are
  reached from Rust only through `unsafe` calls, which MailCraft keeps to its smart-card keys.

### 32. The message list's columns: what isn't done yet

- **Impact:** The two-line list can't show **To** or the checkboxes, and its columns can't be
  widened or moved there (#345). Mail of a Microsoft 365 account through Graph shows no size.
  Columns Outlook has beyond MailCraft's thirteen (Cc, In Folder, Modified, Reminder and more)
  aren't there. Arranged by **Mailbox**, a search's mail is grouped by account, not by folder.
- **Workaround:** Use the single-line list (**View › Single line**) for **To** and the
  checkboxes; move the columns there, and the two-line list shows them in that order. Search one
  folder to see its mail alone.
- **Cause:** The two-line list's first line is the sender's, with room beside the time for short
  texts, not a list of recipients or a checkbox, and it has no header whose names could be
  dragged. The other columns haven't been built. Graph's messages don't say their size unless
  asked for an extended property for each one, which hasn't been tried on a tenant.

### 33. A contact's details: what isn't done yet

- **Impact:** Exchange keeps one web page and three IM addresses for a contact: on an Exchange
  account (EWS or Microsoft 365), a contact's other web pages and IM addresses, and the kind of
  the web page sent (it comes back as a work page), are gone once the contact is read from the
  server again (#324). On Microsoft 365 a contact's anniversary is too: Graph's contact has
  none. On Microsoft 365, a middle name, title, suffix, nickname, department, profession, web
  page or IM address cleared here stays in Outlook, and comes back. A `.pst` file gives Outlook a contact's name parts and department, but keeps its nickname,
  profession, IM addresses and anniversary (and web pages past the first) in MailCraft's own
  text, which MailCraft reads back. A contact's categories, time zone and related people are kept
  and printed, not edited. Nextcloud gives a vCard 4.0 card as 3.0, so one saved here goes back as
  3.0, in Nextcloud's conversion.
- **Workaround:** Put a contact's other web pages and IM addresses (and, on Microsoft 365, its
  anniversary) in its notes, or keep the contact in an address book on this computer. Clear a
  Microsoft 365 contact's details in Outlook or Outlook on the web.
- **Cause:** Exchange keeps one business home page and three IM addresses for a contact (EWS's
  `ImAddress1` to `ImAddress3`; MailCraft sends Graph as many), and Graph's contact resource has
  no anniversary (Outlook keeps it in a property of the item that MailCraft doesn't ask Graph
  for). A contact cached before MailCraft read these details from Graph has them empty, though
  Outlook may keep them, and MailCraft can't tell that apart from a detail cleared here: so it
  sends Graph only the details that say something, as sending one empty would clear it there.
  People has no **Categorize** for contacts. MailCraft asks a CardDAV server for its cards
  without saying which vCard version it wants: a server that holds only 3.0 may refuse one asked
  for in 4.0 (RFC 6352), which hasn't been tried on each.

### 34. Drawn by the processor: costly frames

- **Impact:** On a Windows PC where DirectX 12 offers no graphics card (no driver from the card's
  maker, a card too old for DirectX 12, Remote Desktop), Windows' software renderer draws the
  window, and each frame keeps every core of the processor busy for a tenth of a second or more:
  moving the pointer over the window or dragging it uses the whole processor, and dragging
  stutters (#168). An idle window draws a frame every 20 seconds, each costing up to a few
  seconds of processor time spread over its cores. On Linux and the BSDs, Mesa's software
  renderer draws it where no graphics card's driver has Vulkan, OpenGL 3.3 or OpenGL ES 3.0
  (`window/start_again.rs`); how much that costs hasn't been measured.
- **Workaround:** Install the graphics card maker's driver; `mailcraft.log` names the display
  drivers Windows has when this happens. Over Remote Desktop, the policy *Use hardware graphics
  adapters for all Remote Desktop Services sessions* lets the session use the card.
- **Cause:** The software renderer spreads each frame over all the cores yet gains little from
  them: a 1600 × 1000 fill takes 164 ms on one core and 76 ms on 32, using 14 times the processor
  time. egui draws the whole window for each frame, and draws one for every pointer move and
  window move (storytold/egui's `egui-winit`). Vulkan isn't tried instead: a card with a Vulkan
  driver has a DirectX 12 one that MailCraft draws with, and on PCs without a graphics card,
  starting Vulkan (with OpenGL) kept the window from opening (`apps/mailcraft/src/window/graphics.rs`).
### 39. Phones: a first build

- **Impact:** MailCraft for Android (`apps/mailcraft-mobile`) reads, writes, files and searches
  mail over IMAP, SMTP and JMAP, but has no calendar, people, rules, attachments to open or add,
  signatures, S/MIME or OpenPGP keys, notifications or checking mail in the background. Its
  words are English only. There's no published package: it's built from source
  (`apps/mailcraft-mobile/android/build.sh`). The iOS app is written but hasn't been built yet.
- **Workaround:** The desktop app, or the browser for a JMAP account.
- **Cause:** The phone shells are new. The engine does all of these already; each needs a screen
  in both shells, and background checking needs the phones' own job schedulers. The iOS app
  needs a Mac with Xcode to build and test.

### 40. MailCraft's AI assistant: what isn't done yet

- **Impact:** The assistant finds and changes mail, events, people, tasks and notes, and adds,
  changes and deletes rules, but doesn't add or change a rule that asks MailCraft's AI about
  each message as it arrives (Home › Rules writes that one from the person's words), and
  doesn't see or change a rule for every account. A meeting with guests it neither changes nor
  cancels, and an event it adds invites no one: guests would have to be told. On its cards, why
  a step failed, a rule's own words, and what a change to the calendar, contacts, tasks, notes
  or deals does are in English whatever the interface language. It isn't in the browser or on
  the phones.
  When MailCraft wakes or reopens, a daily automation can start up to four hours after its
  time, including across midnight; after four hours it waits for its next day. One on a
  schedule (cron's five fields) can start up to a day late, and later than that is kept as
  skipped; one that runs once starts however late. Whatever was missed, it runs once and says
  how many times came unrun. An occurrence already started is skipped when MailCraft reopens.
  A schedule has no "last day of the month" and no "nth weekday": only the weekday nearest a
  day (`1W`). A one-time automation whose agent was paused over its moment doesn't run when
  the agent is resumed.
  Always allow covers only changes Undo puts back; a run started by arriving mail is always
  asked, and so are changes a script proposes after it waited for a message. Undo all doesn't
  put back mail a sync or the person moved on since, nor its marks: it says which. A rule
  naming a command (`run_command`) is made from a card's **Always allow this** or the command
  line, not from AI settings' drop-downs. A card's line and the
  summary of decisions made earlier quote a message's subject (80 characters at most) outside
  the marks that fence mail off as data.
- **Workaround:** Ask it to write a message to the guests, and make the other changes by hand
  (rules in Home › Rules).
  **Run now** runs an automation that was missed.
- **Cause:** Each kind of item needs tools of its own, each change a proposal checked again when
  approved, and a change guests are told of needs a message the person sees first. A rule that
  asks MailCraft's AI sends each arriving message to a model, and one for every account acts on
  mail the chat's model may not read, so the person decides those themselves. A card's
  words are written by the engine, as the CLI and agents read them: the lines the window
  translates come with their template and values apart (`mailcraft_model::phrase`); a rule's
  words and the calendar's and contacts' lines are still made as one English text. The desktop app has no
  service of its own that runs while it's closed.

### 41. Chats with MailCraft's AI: where they're kept plain, and locked ones

- **Impact:** The installed app keeps each chat with MailCraft's AI (`assistant-<id>.json`) and
  their list (`assistant.json`) encrypted, with a key in the system keychain. These copies keep
  chats as plain files, as before: a portable copy, the command line (`mailcraft-cli`), the
  browser and the phones. The installed app also writes them plain for the rest of a run when
  the keychain won't keep the chats' key; at its next start with a keychain, it encrypts them.
  A copy of a chat set aside as damaged (`.bad`) stays as it was. A chat encrypted with a key
  this computer's keychain doesn't have is listed as **Locked chat** and can't be opened here;
  removing an account doesn't delete such a chat, nor does **Keep chats**, as their dates and
  accounts are encrypted in it. A data folder from another computer, or a keychain reset, makes
  its chats locked. A chat stays when its account's mail is later kept from models (**AI
  settings › Accounts**), until it's deleted.
- **Workaround:** Delete chats one by one or all at once in the assistant's chat list, locked
  ones too, or choose **Keep chats** in **AI settings › Assistant** to delete chats older than
  7, 30, 90 or 365 days. Open a locked chat on the computer it was kept on.
- **Cause:** A copy with no keychain has nowhere to keep the key but a file beside the chats,
  which would protect nothing. The key never leaves the keychain it was made in, so it can't be
  given again on another computer.

### 42. Windows: no buttons on new-mail notifications

- **Impact:** On Windows, a new-mail notification has no **Mark as read**, **Archive**,
  **Delete** or **Reply** buttons; on Linux, the BSDs and a Mac it has them. A click on it still
  brings MailCraft forward at that mail.
- **Workaround:** Click the notification, then act on the message in MailCraft.
- **Cause:** Windows' notifications are MailCraft's own, so one can carry a link a click in the
  notification centre starts (`platform/toast.rs`). Their buttons would be actions in the
  notification's XML, answered through its click event or a link of their own; none is written
  yet, and they couldn't be tried without a Windows computer.

### 43. The business hub's deals: what they don't do

- **Impact:** Deals (a title, an organisation, the person they're with, a stage, a value, a next
  step) link to MailCraft's own tasks and conversations; they are not a CRM. There are no
  pipelines, forecasts, reports, companies or people records of their own, and no deal is
  deleted: one is closed as won or lost, and a deal made by hand can't be undone. Deals are kept
  in the agents' store, so only on macOS, Linux and Windows on x86-64, not in the browser or on
  the phones, and they don't sync between computers or with any server; a backup of the agents'
  store carries them. An open deal's conversation follows its message to another folder of the
  same account, but not to another account, and not when the message moved before MailCraft
  learnt its Message-ID (an agent's link to a message that had already moved when MailCraft
  first saw the deal): that conversation is said to be gone. A closed deal's conversations are
  followed again once it's open again.
- **Workaround:** Close a deal made by mistake as lost. Link a conversation that's said to be gone
  again in the deal's form (**Link a conversation**), or ask MailCraft's AI to.
- **Cause:** The hub links to what MailCraft already has rather than copying it (tasks stay in
  the accounts' data and keep syncing). A message's key names its folder, so a moved message is
  found again by its Message-ID, which the link keeps once MailCraft has seen the message, in
  its own account's folders only: another account may hold a copy of the same message.

### 44. A data folder on another computer: passwords and keys

- **Impact:** A data folder copied to another computer, or restored from a backup there, has no
  passwords, no model or MCP server keys and no key for the chats with MailCraft's AI: they're
  in the first computer's system keychain, which doesn't travel. On its first start there,
  MailCraft lists the accounts, models and MCP servers that need theirs again, and says how many
  chats are locked: those open only on the first computer ([gap 41](#41-chats-with-mailcrafts-ai-where-theyre-kept-plain-and-locked-ones)).
- **Workaround:** Give each account's password when MailCraft asks as it connects, and each key
  again in AI settings. Open locked chats on the first computer, or delete them. An agent's
  session credential needs nothing: it goes on working, as the agents' store keeps only its
  digest, and that travels with the store.
- **Cause:** MailCraft never keeps a password or key in its files, so a copied folder can't give
  one away.

### 45. Work in the background: what isn't done yet

- **Impact:** Work in the background with the window closed (**File › Options › General**) is
  offered on a Mac only: not on Linux, the BSDs or Windows, nor in a portable copy, with the
  sample mailbox, in the Flatpak or a Snap, or on a data folder on a file system that can't lock
  files (a network share). On Windows a notification would have no buttons
  ([gap 42](#42-windows-no-buttons-on-new-mail-notifications)). A notification's **Approve**
  can be pressed with the Mac locked, as its other buttons can. **Approve** on a notification
  the background process showed before it let the data folder go does nothing: a click opens
  MailCraft at the change that still waits, or says it was decided already. With no window, a keychain the
  system won't read (locked) isn't told in a notification; only what the window would ask in a
  dialog is. A window waits 30 s at most for the background process to let go; should it still
  be sealing its data files then, the window says they're open in another copy.
- **Workaround:** Keep MailCraft open (or minimised, or in the notification area) on other
  systems. Lock the Mac's notifications away from the lock screen (**System Settings ›
  Notifications › MailCraft**) when Approve there shouldn't be within reach. Close and open the
  window again if it opened too soon.
- **Cause:** The background process, its hand-over and its notifications with buttons were
  built and tried on a Mac first; the systemd unit and the Windows `Run` value are written and
  checked as text only. A portable copy leaves nothing on the computer; a sandbox starts apps at
  sign-in only through its own portal. The window and the background process take turns through
  system file locks, which a network share may not keep. macOS's notification API that
  MailCraft uses (`NSUserNotification`, through notify-rust) can't require unlocking for a
  button. A notification's buttons are answered by the process that posted it, and that process
  is replaced as it hands over.

### 35. A server that offers only older encryption

- **Impact:** A mail server that offers only TLS 1.0 or 1.1, or TLS 1.2 with RSA or DHE key
  exchange or CBC ciphers alone, can't be used: MailCraft refuses it, naming the version and
  cipher it chose. Outlook still connects to such servers, through Windows' own TLS.
- **Workaround:** Ask the server's administrator to turn on TLS 1.2 with an ECDHE cipher and
  AES-GCM or ChaCha20, or TLS 1.3; the error says what it offers now. A host's other servers
  (its SMTP server, or IMAP) may already have it.
- **Cause:** rustls, MailCraft's TLS, has none of the older kinds, on purpose: RSA key exchange
  keeps no forward secrecy, and a 1024-bit DHE key is too short. Using the system's TLS for such
  a server, when the user asks, would be a second TLS path through `net/src/stream.rs`.

### 45. Open loops: what isn't done yet

- **Impact:** Delivery reports are asked for only on mail sent over SMTP, and only where the
  server offers them (many submission servers don't); a loop on a JMAP, Microsoft 365 or Exchange
  account never learns that a message was delivered, and a report wrapped inside another message
  isn't found. Read receipts are up to the recipient's mail program, so **Read** often stays
  unknown. On Windows, a loop's notification brings MailCraft forward but doesn't open the loop.
  The daily counts of the agent's wakes and of commitment questions start again when MailCraft
  restarts.
- **Workaround:** **Delivery unknown** on a loop means no report came, not that the message
  failed. Open Open loops from the folder pane after a notification on Windows.
- **Cause:** RFC 3461's parameters are SMTP's; JMAP's `EmailSubmission` delivery status, and
  Graph's and EWS's receipt flags, aren't wired in yet. Windows' toasts carry a link that names a
  message, not a loop, and no buttons ([gap 42](#42-windows-no-buttons-on-new-mail-notifications)).
  The counts are kept in memory.

### 46. Mail copied into a Microsoft 365 account

- **Impact:** Mail you copy or move into a Microsoft 365 account (one signed in through
  Microsoft Graph) is kept there as drafts, as Outlook shows them too. Sent mail moved there
  doesn't count as people you write to: they aren't suggested as you type an address, and mail
  from their domains can be pointed out as a lookalike's.
- **Workaround:** It fills back in as you send from that account. An Exchange account signed in
  through EWS, or an IMAP one, keeps copies as they were.
- **Cause:** Microsoft Graph makes a message from its source only as a draft, and a message's
  draft state can't be changed once it's been saved.

### 47. Which servers are one site's

- **Impact:** MailCraft gives a calendar or contacts server the account's password, and follows
  a redirect with it, only on the account's own site: its mail server's, or its address's. A
  name given out to anyone that MailCraft doesn't know (a small dynamic DNS service, a region's
  name under a country's) is taken for one person's, so two strangers' servers there count as
  one site; a provider's own name it takes for a registry's counts as two, and a calendar
  server beside its mail server is then not found by itself.
  Beside the mail server, only a server named for its service (`caldav.`, `dav.`, `calendar.`,
  `contacts.`, `sync.` and the like) counts as the account's, as a provider's other machines
  there may be rented by anyone: a provider whose calendar server has another name beside its
  mail server (a numbered one, say) isn't found by itself, except iCloud's and Yahoo's, which
  MailCraft knows.
  Every host under the address's own domain counts as the account's, so at a free mail
  provider that also gives its users web addresses under its own domain (personal pages at
  `<user>.<provider>`), another user's server there counts as the account's too.
- **Workaround:** Type the calendar and contacts servers' addresses in the account's settings
  (**Calendars and contacts**); an address typed is used as it is.
- **Cause:** Which names are given out to anyone is the Public Suffix List, under MPL-2.0, which
  MailCraft's licences don't take. A short rule and a list kept by hand stand in for it
  (`crates/model/src/site.rs`): the names under a country's short ones, and the shared hosting,
  dynamic DNS and tunnel names most used.

### 48. Boxes in a row: what's still stretched

- **Impact:** Boxes side by side in a message are as wide as their words, as in a browser, but
  still share the whole row when the row has a width or a colour of its own, spreads its boxes
  (`justify-content: space-between`), floats one to the right, or is a flex row in centred words.
- **Workaround:** None: everything in them can be read, only wider than in a browser.
- **Cause:** A row is laid out as one table, as wide as its colour and its width: boxes narrower
  than it need the room left over kept beside, between or after them
  (`crates/mime/src/layout/box_row.rs`).

### 49. Scrolling a message reached with F6

- **Impact:** **F6** into the reading pane puts the keyboard on its first button, so the arrows go
  from control to control there; they scroll the message once it's clicked into (#559).
- **Workaround:** A message opened in a window of its own scrolls at once; or keys of your own for
  `reading.scrollDown` and `reading.scrollUp` (`docs/keyboard.md`).
- **Cause:** The message's text takes the keyboard from **F6** only when a screen reader reads it
  (`crates/ui-egui/src/app/keys/panes.rs`).

### 50. Categories on Exchange and Microsoft 365: what isn't done yet

- **Impact:** A category made in MailCraft shows without a colour in Outlook on an Exchange server
  (EWS); on Microsoft 365 it gets the nearest of Outlook's. A category renamed or given another
  colour in MailCraft keeps its old ones in Outlook's list, and so does one deleted.
- **Workaround:** Change the list in Outlook (**Categorize** > **All Categories**) too.
- **Cause:** Exchange keeps the list as one document of Outlook's, which MailCraft reads and
  doesn't write; Microsoft Graph can't rename a category.

## Not planned

These are outside MailCraft's control, or accepted as they are.

- **IMAP and SMTP accounts in the browser.** A browser can't open those connections. It would
  take a separate relay server.
- **LDAP directories in the browser.** A browser can't open those connections either.
- **An LDAP server whose certificate the computer doesn't trust.** The certificates trusted by
  choice are for an account's mail servers alone. An organisation's own authority goes into the
  computer's trust store, which MailCraft uses.
- **Every news feed in the browser.** A browser lets MailCraft read a feed only where its site
  allows other sites' pages to (CORS), as it does a calendar followed by its link. The desktop
  app reads the others.
- **News feeds behind a website's own sign-in page.** MailCraft signs in to a feed with a user
  name and a password as the web's own standard has it (Basic and Digest). A site that signs
  people in on a page of its own keeps them by a cookie, which only a browser has. Many such
  sites give each reader a private address for the feed, which works.
- **Public folders on Exchange Online.** They can only be reached through EWS (Exchange Web
  Services), which Microsoft is retiring.
- **S/MIME revocation checks, smart cards and the system certificate store in the browser.**
  Browsers don't allow them.
- **Speed on very large `.pst` files.** Files of tens of GB import a little slower than our
  targets and use up to about 1 GB of memory.
- **Outlook's rules in `.pst` files.** They aren't imported or exported.
- **Rules turned off in Outlook, and those it runs only on its computer** (#214). Outlook keeps
  them in its own copy of the rules, in a form of its own; the Exchange server keeps, and gives
  MailCraft, only the rules it runs. **Rules** says they aren't listed, and changing the rules
  there asks first, as it removes that copy.
- **Linked files on another computer or the web.** `.pst` import and export leave them out.
- **Repeat rules Outlook can't express.** Export writes such a series as its occurrences, up to
  2,000 of them.
- **The system's Share menu.** Windows 11's Share window lists only apps installed as signed MSIX
  packages, and the Mac's Share menu only apps with a signed extension; GNOME Files and COSMIC
  Files take no menu entry from a package, and a Flatpak or an AppImage can't add one anywhere.
  Instead: **Send to › MailCraft** in Explorer (added for whoever installs or updates MailCraft;
  another user on the computer can copy it into their own `shell:sendto` folder), **Send with
  MailCraft** in Dolphin, Nemo and PCManFM-Qt, and files dropped on MailCraft's Dock icon or
  window.
- **Windows Server 2016, and Windows 10 before version 1709, without a graphics card** (over
  Remote Desktop, a virtual machine without one): the window can't open (#256). MailCraft draws
  with DirectX 12 through wgpu, which needs more than those versions' own software renderer
  has. A graphics card whose driver has DirectX 12 draws it there (over Remote Desktop, with the
  policy that lets its sessions use it), as does Windows 10 version 1709, Windows Server 2019 or
  later.
