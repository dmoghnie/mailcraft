# How the interface looks

The rules every pane, form and dialog follows, so MailCraft reads as one app. They come from
Windows' own design (Fluent 2), with Apple's and GNOME's guidelines where those differ, and from
an audit of every screen in 0.43 that found each of these decided many times over, differently.
The values live in `crates/ui-egui/src/look/sizes.rs`; the helpers named here are in
`look/widgets.rs`, `look/widgets/` and `dialogs/frame.rs`. Where a test guards a rule, it's named.

## Sizes

- **Type:** four sizes, `sizes::CAPTION` 12, `BODY` 14, `SUBTITLE` 20, `TITLE` 28. Semibold, never
  Bold, for what stands out. No size written as a number
  (`sizes::tests::text_sizes_come_from_the_ramp`); something that isn't text (an emoji, a spacer)
  is a named constant that says why.
- **Controls:** a dialog's buttons, text boxes and drop-downs are `CONTROL_H` 32 tall, the panes'
  and menus' `PANE_CONTROL_H` 26. A dialog's button is at least `BUTTON_MIN_W` 80 wide. A text box's
  words sit in its middle, top to bottom.
- **Corners:** `CONTROL_RADIUS` 4 on controls, rows and fills; `SURFACE_RADIUS` 8 on dialogs, menus,
  cards and boxes; circles for avatars; pills keep round ends.
- **Spacing,** on a 4-point grid: `GAP_S` 8 between a label and its field, `GAP_M` 16 between
  fields, `GAP_L` 24 between groups and as a dialog's margin.
- **Dialog widths:** `DIALOG_S` 360 (a question, one field), `DIALOG_M` 440 (a form), `DIALOG_L` 560
  (a list, an editor); something to read is at most `VIEWER_MAX` 720.
- **Lines:** one line between panes, none round a list or the ribbon's panel beside it; a scroll
  bar at rest is quiet (`theme::tests::a_scroll_bar_at_rest_is_quiet`).
- **Scrolling** stops at the first and last line, never stretching past them (on a Mac it stayed
  stretched while the pointer rested, #150, #338); solid bars come from
  `theme::solid_scroll_bars`, which keeps that (egui's own solid style stretches again).

## Colour

- The app colour (the accent) is for the one main button of a surface, the selection, the unread
  dot and links (`ui.link`, which the theme draws in it). Icons are in the text's colour, dim at
  rest.
- A colour that comes from elsewhere (a calendar's, as its server gives it) is drawn through
  `theme::standing_out`, which keeps 3:1 against the pane in either theme, and what's drawn on it
  takes `theme::ink_on` (`theme::tests::a_servers_calendar_colour_stands_out_in_both_themes`).
- A destructive button (delete for good, empty, remove, replace) is red, `ButtonKind::Danger`.
- A message's own colours in the dark theme: a pale box is a dark shade of its hue, a light grey one
  a little lighter than the pane, a white one the pane's colour; a strong colour (a brand's band, a
  button) stays. Its text always reads on what it's on
  (`theme::tests::a_messages_text_reads_in_every_box`).
- A disabled button looks unavailable (the chrome colour with a border), never like a dark one,
  and what blocks it is said under the field that does.

## Buttons and commands

- Three kinds, plus red: the accent button (one per surface: Send, Save, Connect), tool buttons
  (flat, a fill under the pointer) in toolbars, the ribbon and the reading pane, and outline
  buttons for a dialog's others.
- A dialog's buttons go through `button_row`, in the system's order: on Windows the main button
  first and **Cancel** last; on a Mac and Linux **Cancel** first. Enter presses the main button
  unless it's destructive; Esc is Cancel. A form's buttons at the row's other end
  (`button_row_from`: Print, Delete) go on a line of their own over the others when both ends
  don't fit side by side; they're never drawn over each other.
- Buttons say what they do ("Use this address", "Not now", "Delete folder"), never OK, Yes or No.
- A command is on a surface once: the calendar's views over the calendar, New on the ribbon,
  Reply in the reading pane, the list's filters over the list.
- Toolbars are one row: what doesn't fit goes into ⋯ (`fitted_toolbar`), labels drop before
  buttons do. A button with a menu has a drawn arrow (`menu_tool_button`); a split button's arrow
  is against it (`split_arrow`). An icon alone has a tooltip.
- A module's Home tab is the user's own: **Customize toolbar** (a right-click on the ribbon, or
  File › Options) adds, takes off and orders its buttons. What it can have is that module's list
  in `engine/src/toolbar.rs`; a new Home button goes there and is drawn by its id
  (`ribbon/toolbar.rs`).
- **The Mac's menu bar** has the application menu, File and Edit, in the window's language
  (`i18n::app_menu_word`); File's Close (⌘W) closes the window in front, and Edit's items are
  MailCraft's own, given to the window as their keys.

## Dialogs and forms

- Through `dialogs/frame.rs`: a 20-point Semibold title, the body scrolling while the buttons stay
  in sight, never taller than the window. A form isn't closed by a click beside it.
- An item opened (an event, a task, a contact, a person's card) is a window of its own, as a
  message is (`Dialog::window_kind`, `app/windows/items.rs`): moved and sized as the user likes,
  the next of its kind where the last was, its form filling it (`dialogs::form_width`), its title
  the item's name and what it is. Its form is held apart from the main window's dialog
  (`UiState::item`), so the main window stays at work beside it; one item is open at a time.
  Inside a page (the browser) it's a dialog.
- What isn't the user's to change is shown as words, never as fields: in a meeting someone else
  organised, its title, time, repeat and place are read, and its form offers only the guest's own
  (their answer, reminder, Show as, Private, categories, notes), which is all Save sends
  (`EventForm::is_guest`, `save_params`).
- What's mostly read opens to read: a meeting someone else organised opens to its essentials
  (title, when, the user's answer, place, notes), its guests in a column at the side (under the
  details below `SIDE_BY_SIDE`, at the left from right to left), the notes and the guests each
  scrolling on their own under what stays; a one-line toolbar with Edit first, then what's needed
  less (`fitted_toolbar`, ⋯ for the rest), Close alone at the foot; Edit or a double-click on
  the details opens the form (`pim_dialogs/reading.rs`). What's the user's alone
  there (Show as, the reminder, Private, their answer) changes at once, as a setting does.
  The user's own meeting and what can't be changed open so too; an appointment without guests
  opens to its form, which shows it all.
- A form's choices that aren't what it's about (an event's Show as, reminder, Private) are on a
  toolbar over it, saved with it, not rows of fields, with Delete and Print where the view it
  opens to has them: the foot is Cancel and Save alone; a toolbar button showing its choice is named
  by what it's the choice of ("Reminder: 15 minutes"). A span of time is one line: the date, both
  times and All day, the end's day joining them only when it's another.
- A field's label is over it (`label_over`), never only a placeholder; fields fill the width they
  have, short ones (a port, a year) are as wide as what they hold. An error goes under its field
  (`field_error`), as a sentence that says what to do.
- A one-line text box is a `widgets::line_edit`, its words in its middle
  (`form_fields::tests::one_line_boxes_are_made_here`); a multi-line one keeps them at its top.
- A text box is named for a screen reader, by its label (`labelled_by`) or a name of its own; a
  placeholder isn't a name (`access::every_text_box_says_what_it_is_for`). Its right-click menu
  is Cut, Copy, Paste and Select all (`keys::text_box_menu`), run as their keys; one with a fuller
  menu of its own (the message's text) says so with `keys::own_menu`.
- Menus and drop-down lists are opened through `crate::menus` (`drop_down`, `right_click`,
  `submenu`, a list's `show_choices`), which start their items from the side the text starts on;
  egui's own calls leave them at the left in Arabic and Hebrew (`menus::tests::every_menu_is_mirrored`).
- A right-click menu may start with a row of icons for what's done most with it (`menus::icon_row`,
  a message's: Reply, Reply all, Forward, Archive, Delete), each named on hover and to a screen
  reader; what's in the row isn't in the list again under it.
- What a right-click menu is for stays lit while the menu is open (`menus::lit`): the pointer is
  over the menu by then.
- Up and Down in the message list stop on messages and on collapsed headings; on a heading no
  message is selected, so nothing acts on one out of sight. Left and Right collapse and expand,
  the other way round from right to left.
- A checkbox whose words may wrap uses `checkbox_wrapped`: the box beside the first line. A
  password has an eye to show it (`password_field`); a date has its month to pick from
  (`date_field`).
- **Ask or undo:** what can be undone happens at once, with Undo in the notice
  (`said_with_undo`). Only what can't be undone asks first, in a red button that isn't the default.
- **MailCraft's AI's changes** wait on a card: Approve (the accent), Decline, and, where Undo puts
  the change back, a plain **Always allow this** whose tooltip names what it would allow. A card
  waiting is as neutral as one that's done (`Tokens::card`: the chrome's fill, the pane's line,
  "Needs your approval" in the text's colour): the accent is its main button's alone
  (`busy::a_proposals_card_is_neutral_with_the_accent_on_its_main_button_alone`). Where the change
  deletes, that button is red and says what it does, **Delete**, or **Delete 3** for several. A change
  made under Always allow says so on its card, with Undo; a reply's changes are undone together
  (**Undo all**, under it). Which changes may be decided together is the engine's to say, once
  (`exchange/together.rs`), with why for each of the rest: a chat's **Approve all 2** and
  **Decline all 3** say how many they take and send exactly those, and Waiting for you, the
  review inbox, ticks the same ones. A delete, a site or a form in Chrome, a folder that asks
  and a document filed again are decided one by one, on their own cards; a loop's message is
  approved on its own card and declined with the rest. What came of a set is said where it was
  decided (approved or declined, skipped with why, still waiting), with Undo
  (`panes/assistant/turns/always.rs`, `panes/assistant/waiting/`).
- **A card that sends mail or starts work says which,** never Approve for both: an open loop
  proposed is **Queue first message** or **Track this thread** (`panes/loops/start.rs`). What
  the click does is on the card before it: whom the message goes to, each field on its own,
  when it leaves the Outbox, and when what it allows ends. What changed since the person last
  approved (someone new to the conversation, a file added) is in the warning colour, Semibold.
- **Where a conversation's mail is read,** work on it is said over the mail, in the reading
  pane's scroll, before what MailCraft's AI wrote about the message: a neutral card
  (`Tokens::card`) with what it is in dim caption, its goal, who it waits on, when it's looked at
  again, and its buttons in one wrapping row (`panes/loops/on_thread.rs`). What can be cancelled
  has its button on the line that says when it happens.
- **Why a change is asked, and what lets one run unasked,** is said where it's decided: a
  proposal's card says why no rule made it (`always::why_said`), a change made under a rule
  names the rule with the way to **AI settings › Always allowed**, and granting a rule takes two
  steps: **Always allow this** says what it would cover, then **Allow from now on** or
  **Cancel**. Where a reply may reach (model, web, browser, helpers, MCP servers) is listed
  under **This chat**.
- **Who is behind a decision** is said the same wherever one is made (`turns/who.rs`):
  **Requested by**, **Working for** and **Decision owner**, a line each, folded on a change's
  card (**Who and usage**) and under **Details** where an outside agent asks. What MailCraft
  knows comes first (the request's own number); what the requester says of itself follows as
  its own say. What a reply used is one list of lines (`turns/usage.rs`) wherever it's shown:
  under a reply's steps, in the panel of the line beside **Send** and in **How the replies
  went**; a helper's tokens and cost are in its parent's, never added again. That line keeps
  where the model is at every width.
- **Waiting for you** counts every decision once, the chat shown's too, and Activity says the
  same number. A decision has its buttons in one place in view: the chat shown's on its card
  (its row in the rail has **Show in chat**), an agent's ask in front in the window that asks.
  The narrow pane's banner comes only for what waits elsewhere: its count is the whole, and
  one line leads to the chat's own cards, which are right under it. A row is a
  stop for the keyboard, named by what it is and described by what it needs next; **Next
  decision** (Ctrl+Shift+D) steps through them. Its controls are named by which decision it is,
  never by its place in the list, so a list listed anew leaves the keyboard on the same
  decision, and a key held down presses nothing (`waiting/route.rs`). A request arriving never
  brings the window forward or takes the keyboard. The banner's **Review all** opens the whole
  list, the keyboard on **Dock assistant** for the way back; what an agent waits on is listed
  first. What a reply comes to as it stops working is said to a screen reader once
  (`composer/status.rs`).
- **A helper** the assistant asks (`delegate`) has a card in its reply's trail: its title, its
  task, where it stands (waiting to start, working, answered, stopped, couldn't be done), the
  model it asks (local or cloud), its steps and cost, its answer folded, and **Open helper**.
  What it proposes waits on the usual cards in the chat that started it. A helper's own chat is read-only: a **Back to**
  line over it, and no box to write in (`panes/assistant/turns/helpers.rs`).
- Nothing found or nothing yet is said plainly, with what to do about it ("No rules yet" and New
  rule), never a blank.

## Words

- **Sentence case:** a label's first word alone has a capital ("Save as", "Current mailbox").
  Names keep theirs: products, the special folders (Deleted Items, Junk Email), and features
  (Quick Steps, Search Folders, Scheduling Assistant)
  (`i18n::tests::labels_are_in_sentence_case`).
- No full stop after a label, a button or a one-line description; a description is one line.
- Every string goes through `tl!`/`tf!` and is in every catalog. Names MailCraft gives things are
  shown translated: built-in categories (`i18n::category`), a calendar called "Calendar"
  (`i18n::calendar`), numbers as the language writes them (`i18n::number`).
- **Dates** in the window are written as the message list writes them: `dates::day_short` for a
  day and `dates::when_text` for a moment ("Sat Nov 28 03:41" this year, the whole date otherwise,
  in the order the Dates option says). `dates::full_time` is for text that leaves the window (a
  reply's Sent line, certificates, the CLI).

## Icons

- Drawn in code in `look/icons.rs` on a 16-unit grid, MailCraft's own.
- One glyph, one meaning: a new meaning gets a new glyph, never one that already stands for
  something else (`look::icons::tests::a_glyph_stands_for_one_thing`).

## Panes and lists

- A list row has two text sizes (body and caption). Unread is a dot at its start, 8 points across
  in the app colour, in the middle of its first line, and its sender and subject in Semibold,
  nothing more (#413). A mark that is a shape is seen at a glance where the eye starts each row,
  and without its colour (colour blindness, a desktop's high contrast) or in a font whose
  Semibold is near its Regular. A bar at a row's start is the selection's (the folder pane's),
  never another state's.
- A table's header (People's List view, the single-line message list) names its columns in
  Semibold caption, dim; the column it's sorted by says which way with ↑ or ↓. A click on a name
  sorts by it, again the other way; a right-click chooses the columns. Where columns are resized
  (the message list's), the border between two names is dragged to widen one and double-clicked
  to put it back; what's left goes to the column holding the most text (the subject), which
  gives way first when the list narrows. Where columns are moved (the message list's), a name is
  dragged to its new place, a line showing where it goes, and its right-click menu moves it a
  place left or right; the menu lists the columns in the order they stand. A column of
  checkboxes, where there's one, shows the selection (a row's ticks its message in or out, as
  Ctrl+click; the header's selects all, half-ticked while some are), and a new column a user
  didn't ask for stays hidden until chosen, so no one's list changes unasked. From the keyboard
  the names are one Tab stop (the one last used): Left and Right go from name to name, Ctrl with
  them moves a column, Shift with them widens or narrows it, all as drawn, and a screen reader is
  told what was done.
- A row's time is at the end of its second line, the subject's, after its markers, pointed at or
  not: nothing in a row moves under the pointer. Its buttons then are a pane's controls (26), on
  its first line at the end, where its tags give way; in the single-line list, on its one line.
- A long list of names folds to a line: as many as fit and "+N more", which unfolds it, and
  "Show fewer" at its end, which folds it again (a conversation, a message's To and Cc, a
  recipient box). A group of rows folds by an arrow at its heading's start, kept from one start
  to the next where the user would miss it (the folder pane's, Calendar's groups).
- Side panes are 12 points in from the window's edge.
- In Arabic and Hebrew the window reads from the right: what starts a row at the left starts it
  at the right (`bidi::Mirror`, `bidi::row_from_start`), joined buttons and the calendar's days
  run leftward, a dialog's title and rows start at its right and its buttons are at its left
  (`button_row` mirrors the system's order), a form's labels are at its right and their values
  after them (`widgets::Grid`: egui's own grid runs from the left whatever the language), a text
  box's words start at its right (`widgets::line_edit`, `text_area`), and an arrow back or
  forward points the other way (`icons::paint` turns Back, Reply and Forward; Previous and Next
  take `bidi::earlier` and `bidi::later`).
- Settings apply at once, with no Save. One kind of control per kind of choice: a switch (saying
  On or Off) for on and off, segments for two to four choices, a drop-down for more. Options is in
  parts in the File rail, with Find a setting over them.
- There's no status bar. Work in the background is the **Activity** button's, at the top bar's end
  while there's something: a ring round it for how far it all has come, a dot when something needs
  you, and a panel listing each piece, how far it has come, what can be done about it, and what
  MailCraft said lately (`app/chrome/activity.rs`). Work shows where it is too: a ring beside an
  account updating, a bar under a data file being imported. What needs you now is a bar over the
  panes with the button that helps, until it's dealt with or put away. A long job's progress is
  never a notice every few seconds: the panel says it. Work going on by itself shows only once it
  has lasted (`activity::SHOW_AFTER`), on the button, in the panel and beside an account alike
  (`activity::Held`); once shown it stays a moment after it's done, and what comes and goes
  fades: nothing blinks. Send / Receive's own progress window goes the same way, a moment after
  all is done well (not while the pointer is over it, nor when something failed); Esc puts it
  away, and a click outside it once nothing is under way.
- **The Agents board** (`panes/assistant/agents/board.rs`): where the assistant has room for
  two boxes side by side, its agents are boxes (`SURFACE_RADIUS`, `GAP_M` apart) in a grid, the
  list's search and filters over them; narrower, the list. **A box is an agent, never a chat:**
  agents are the blueprints and chats are agents in operation, so a chat is inside its agent's
  box, the Assistant's where it was begun by hand, and an outside client's sessions are inside
  one box by the client's name. A box's lines are body and caption only, in this order: its
  name with its state in words at the line's end, what it's for, the decisions waiting, its
  conversations counted (running, waiting, done), what it's doing in the chat's own words while
  it works (never a tool's raw name: `turns::step_said`), else its next run and how its last
  went, its model named once with where it runs and what it cost today (only where the model
  has prices), and what
  it's granted, in short. A box is one Tab stop, named by its name and state and described by
  the rest; arrow keys go from box to box. Click or Enter expands it in place
  (`agents/blueprint.rs`): one row of its name, state and what can be done to it (a toolbar
  fitted to the row: **Run now**, a menu of its triggers, **Pause** or **Resume**, **Edit
  agent**, and ⋯ for **Delete agent…**; the Assistant, built in, has none), then two
  columns with one line between them, the agent's summary at the start (what needs the person,
  its conversations by how each stands with the earlier ones folded under their count, its
  triggers, what it's granted, each grant with **Revoke** and each change it's always allowed
  with **Forget**, done at once with Undo in the notice) and the chat of the conversation
  picked beside it, whose box begins a new conversation of the agent where none is picked;
  without room
  for both, the summary alone, a conversation picked shown in its place under a **Back to**
  line. The conversation shown is the one that needs the person, else the one at work, else the
  newest, and never changes by itself once shown. Collapse or Esc puts the board back as it
  was, the keyboard on that box. Nothing moves the keyboard by itself, whatever moves the boxes.
  **New agent**, at the end of the search's row, is the view's one accent button.
- **An agent proposed in a chat** has a card of its own (`turns/agent_card.rs`): its name as
  the card's title, then what it's for, when it runs with the model it asks, what it reads and
  that nothing is granted, each a quiet line, and its instructions folded under
  **Instructions**. **Approve** is the card's one accent button, then **Decline** and a plain
  **Review first**, which opens the agent's editor filled in. Never "Always allow this". In
  **Waiting for you** it's a row that opens its card, never ticked with others.
- **An agent's editor** (`dialogs/ai/agent.rs`) is a form saved whole, `DIALOG_L` wide: its
  fields under their labels (name, what it's for, instructions, model, tools as two segments,
  the accounts it reads as ticks), then its triggers (each with its switch and **Edit**, which
  opens the automation's dialog over the form; the form comes back as that closes: there a
  schedule typed as cron's five fields is said back under its box in plain words with its next
  three runs, or, in red, which part can't be read) and what
  it's granted of what AI settings hold, a kind they hold none of left out. What's missing is
  said under its field once Save was tried. **Delete agent…** is red at the row's other end
  and asks first. A chat names its agent over it, a link to that agent's box, and says in a
  quiet line where its agent's instructions changed. Money is written through `i18n::money`.
- What a list holds is said under its name, quietly ("1,234 items · 12 unread", or "3 selected"
  while several are; after the name in the single-line list), and a folder's on hover in the
  folder pane (`list/counts.rs`): what the status bar's counts were for. The folder pane's own
  number stays the unread count.

## Checking a change

Every view, dialog and typical message is compared with what was saved from the last change
(`crates/ui-egui/src/tests/snapshots.rs`, which says how to save them again).

A change to the interface is looked at in the real app, light and dark, and in German (the longest
labels), as well as tested: `crates/ui-egui/src/tests.rs` draws every pane and dialog headless, and
the tests read what's drawn (`drawn_text`) and what a screen reader is told. A build with the
`screens` feature opens any dialog by number, filled in, for screenshots of every one
(`screens::tests::every_dialog_is_on_the_list` keeps a new dialog from being left out).
