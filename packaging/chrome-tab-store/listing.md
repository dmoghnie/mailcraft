# MailCraft Chrome control: store listing

The text and answers the Chrome Web Store asks for, prepared for the owner. Nothing here has been
submitted. Check each answer against the store's form on the day: its questions change.

## Listing

**Name:** MailCraft Chrome control

**Summary (132 characters at most):** Let one MailCraft chat see and use your HTTPS tabs, site by
site, while you watch, and move files between them and the chat.

**Category:** Productivity (Workflow and planning)

**Language:** English

**Description:**

MailCraft Chrome control connects Chrome to MailCraft, the local-first email client, so that the
AI assistant in one MailCraft chat can work in your tabs while you watch.

- You choose Connect in the extension, then allow it in the MailCraft chat that should use Chrome.
  Nothing happens before you allow it.
- The first time the chat uses a site, MailCraft asks you on a card in the chat. After that it uses
  that site until you disconnect.
- It sees what a person can act on in a page (links, buttons, fields, list rows) and acts on them
  as a person would: it clicks, types, chooses options, presses keys and waits for the page.
- It never submits a form, types into a password field, or follows a link that opens another site
  or window. It moves files only when MailCraft's settings allow it.
- You can take control or disconnect at any time from the toolbar.

The extension talks only to MailCraft on your own computer, through Chrome's native messaging. It
needs MailCraft installed and running. MailCraft is open source: https://github.com/ZIDAN44/mailcraft

## Single purpose

Let the user's MailCraft email client, on the same computer, read and act in the HTTPS tabs the
user approves, site by site, for the AI assistant chat the user connected to Chrome.

## Permission justifications

- **tabs:** list the open HTTPS tabs (their sites and titles) for the connected MailCraft chat,
  open a page in a new tab, and see where a tab went after an action.
- **scripting:** run the extension's own page code (packaged with it) in an approved tab, to list
  what can be acted on and to click, type, choose options, press keys and wait there.
- **nativeMessaging:** talk to MailCraft's helper on the same computer, the only place the
  extension sends anything.
- **downloads:** when MailCraft's settings allow it, download a file from an approved site into
  the MailCraft chat, then delete Chrome's copy.
- **Host permission https://\*/\* (optional, asked on Connect):** act in the HTTPS sites the user
  approves in MailCraft, one at a time. Chrome asks for it only when the user chooses Connect.

**Remote code:** No. All code is in the package; the page code is injected from the package's own
files through the `scripting` API.

## Privacy practices

**Data the extension handles:** website content (the text and controls of pages on approved
sites), web history (the sites and titles of open HTTPS tabs), and files the user moves.

**Where it goes:** to MailCraft on the same computer, through native messaging. Nothing leaves the
device except what MailCraft sends to the AI model the person chose in MailCraft (a model on their
own computer or network, or a cloud provider they added), under MailCraft's per-account settings.
The extension itself has no server, no analytics and no account.

**Certifications to tick:**

- Data is not sold to third parties.
- Data is not used or transferred for purposes unrelated to the item's single purpose.
- Data is not used or transferred to determine creditworthiness or for lending.

**Privacy policy:** MailCraft's README and AGENTS.md describe what MailCraft's AI may do with the
person's Chrome; the owner publishes a privacy policy page before submitting, if the store asks.
