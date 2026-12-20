# MailCraft in an organisation

An IT department can give everyone the same MailCraft: its look, the settings it wants, the
servers of its mail domains, a signature and a notice under every message, templates to put into
messages, and its policies.
Each setting is a **default** (people may change it) or **locked** (they can't). This is the
**organisation profile**, read as MailCraft starts. Without one, MailCraft is as it always is.

People see what it sets in **File › Info** (where it came from, what it locks, its rules, and
what of it couldn't be taken), locked settings greyed out with **Set by your organisation**, and
the organisation's name and logo in **File › About**, beside MailCraft's own. Through
`mailcraft-cli` or an AI agent, a locked setting's command still says what it is; a change is
refused.

## Where MailCraft reads it

In this order, a later one over an earlier one:

1. `policies.json` beside a portable copy (the folder `MailCraftData` is in): defaults only, since
   the person carrying it can change it.
2. `policies.json` only an administrator can write:

   | System | Place | Taken when |
   |---|---|---|
   | Windows | `%ProgramData%\MailCraft\policies.json` | Administrators, SYSTEM or TrustedInstaller own it and its folder, and no one else may change, replace or delete it. Every user may make files in `%ProgramData%`, so one they made is refused. |
   | macOS | `/Library/Application Support/MailCraft/policies.json` | root owns it and its folder, and neither is writable by anyone else (`sudo chown root:wheel`, mode 644). |
   | Linux, the BSDs | `/etc/mailcraft/policies.json` (FreeBSD: `/usr/local/etc/mailcraft/` too) | As on macOS. |

   A **Flatpak** sees the computer's `/etc` only once its administrator allows it, once:
   `flatpak override --system --filesystem=host-etc:ro io.github.zidan44.MailCraft`. Inside
   it, root and every other user show as one, so keep `/etc/mailcraft` root's alone.
   On Windows, the file's owner is read through PowerShell: where PowerShell is held to its
   constrained language (AppLocker, WDAC), the file can't be checked and is refused, so use
   Group Policy there.
3. **Windows:** Group Policy and Intune, `Software\Policies\MailCraft`, the user's then the
   computer's. `packaging/windows/policy/` has MailCraft's ADMX template and its English
   strings: copy `MailCraft.admx` into `PolicyDefinitions` and `en-US\MailCraft.adml` into its
   `en-US` (or the domain's Central Store). **macOS:** a configuration profile for
   `io.github.zidan44.MailCraft`, installed by an MDM (`packaging/macos/MailCraft.mobileconfig`
   is a sample), the user's then the computer's.

A policy in the user's own `Software\Policies` (HKCU) holds against everyone who can't change
their own registry; on a computer where they can, locks are best set for the computer (HKLM).

**In the browser,** the web app reads `mailcraft-profile.json` beside its `index.html` as it
starts, asked with the site's cookies (a site may make one for each person). Whoever hosts the
page sets it, so its locks hold there. Its errors go to the browser's console, and its logo is
an address on the site. It can also give the site's own account (`accounts.site`, below):
whoever signed in to the site lands in their mailbox, with nothing to type
([Host MailCraft on the web](../packaging/web/README.md#sign-in-through-the-site)).

## The profile

JSON. Every part is optional; what can't be read is said in File › Info and left out, never a
reason to refuse the rest.

```json
{
  "organisation": "Contoso",
  "logo": "C:\\ProgramData\\MailCraft\\contoso.png",
  "contact": "IT help desk, extension 4000",
  "theme": {"value": "system", "locked": false},
  "language": "de",
  "updates": {"value": "on", "locked": true},
  "updateMirror": "https://updates.contoso.example/mailcraft/",
  "settings": {
    "accent": "#0f6cbd",
    "plainTopBar": {"value": true, "locked": true},
    "autoPictures": {"value": false, "locked": true},
    "answeredInvites": "delete",
    "agentsRun": {"value": false, "locked": true},
    "interfaceFont": {"value": "Inter", "locked": true}
  },
  "requireEncryption": true,
  "certificateExceptions": false,
  "accounts": {
    "onlyOrganisationDomains": true,
    "domains": ["contoso.example"],
    "servers": {
      "contoso.example": {
        "imap": "mail.contoso.example:993:tls",
        "smtp": "mail.contoso.example:587:starttls",
        "caldav": "https://mail.contoso.example/SOGo/dav/",
        "carddav": "https://mail.contoso.example/SOGo/dav/"
      }
    },
    "autoconfig": "https://config.contoso.example/mail/config-v1.1.xml",
    "lookups": {"thunderbird": false, "mx": false, "dns": true, "domain": true},
    "microsoft": {"clientId": "00000000-0000-0000-0000-000000000000", "tenant": "contoso.example"}
  },
  "signature": {
    "name": "Contoso",
    "text": "{name}\n{title}, {department}\nPhone {phone}",
    "html": "<p><b>{name}</b><br>{title}, {department}</p>",
    "locked": true,
    "newMessages": true,
    "replies": true
  },
  "disclaimer": {"text": "This message may be confidential.", "html": "<p><small>This message may be confidential.</small></p>"},
  "agents": {"domains": ["contoso.example"], "subdomains": false},
  "templates": [
    {"title": "Directions", "text": "Reception is on the ground floor, by the main entrance."},
    {"title": "Data protection", "html": "<p>How we keep your data: <a href=\"https://contoso.example/privacy\">contoso.example/privacy</a></p>"}
  ],
  "profiles": [
    {"domains": ["fabrikam.example"], "organisation": "Fabrikam", "signature": {"text": "{name}, Fabrikam"}}
  ]
}
```

| Key | What it sets |
|---|---|
| `organisation`, `logo`, `contact` | The name and logo (PNG, JPEG, GIF, WebP or BMP, 2 MB at most) in File › About, and who to ask in File › Info. |
| `theme` | `light`, `dark` or `system`. |
| `language` | The interface language's code (`de`, `pt-br`…), or `auto`. |
| `updates` | `on` (as the copy was installed), `stable` (releases only) or `off`. Locked off, File › About doesn't check either. |
| `updateMirror` | An https address on the organisation's own server keeping copies of MailCraft's releases, to update from instead of GitHub ([how](updates.md#an-organisations-mirror)). Every update is still checked against MailCraft's own signature, so the mirror can serve MailCraft's releases, never other programs. An http address isn't taken. |
| `settings` | Any of MailCraft's settings, by its key in `ui.json`'s `prefs` (`accent`, `plainTopBar`, `compact`, `readingPane`, `autoPictures`, `answeredInvites`, `undoSendSecs`, `agents`, `agentsRun`…): its value, a default, or `{"value": …, "locked": true}`. `interfaceFont` is the family the window is drawn in (an installed one, by its name); on a computer without it, the system's font is drawn. What a person keeps for themselves (folders open, panes folded, searches lately) isn't set. |
| `requireEncryption` | `true`: no connection without encryption (IMAP, POP, SMTP, Exchange, JMAP, calendars and contacts). An account that has one is held back and says why; none can be set up or changed to one. |
| `certificateExceptions` | `false`: no certificate trusted by hand (by its fingerprint, or from a file), and those trusted so before aren't used. An organisation's own authority goes into the computer's trust store, which MailCraft uses. |
| `accounts.servers` | Each mail domain's servers: `imap`, `pop`, `smtp` (`host:port:tls|starttls|none`, or `{"host", "port", "security"}`; port and security may be left out: security then follows the port, STARTTLS on 587, 143 and 110, TLS on any other), `caldav`, `carddav`, `ews`, `jmap` (https addresses), `graph` (`true`: Exchange Online through Microsoft Graph). An address of the domain and a password are then all an account needs. Server rules (ManageSieve) are on the mail server itself, as always. |
| `accounts.onlyOrganisationDomains` | `true`: accounts of the organisation's domains only (`accounts.domains`, the profiles' `domains`, and those `servers` names). |
| `accounts.autoconfig` | An autoconfig file asked before anything else, for any address. |
| `accounts.lookups` | Each way an address's servers are looked for, on unless `false`: `domain` (its own autoconfig files), `thunderbird` (Thunderbird's provider database; also what finds a mail service's own servers for a certificate made out to its names, issue #402), `mx` (its mail exchanger's provider), `dns` (service records). |
| `accounts.site` | In the browser only, in the profile for everyone: the account of whoever signed in to the site serving the page. `jmap`, its JMAP session's address; `user`, an address answering who signed in (`{"email", "name"}`; without it, the JMAP session's user name); `auth`: `session` (the default: the site's own sign-in, its cookies, goes with each request to the page's origin and those of these addresses, and no password), or `bearer` with `token`, an address answering an access token (`{"access_token"}`, asked with the site's cookies, and again when it's refused). The account is added once, and signed in to so at each visit. |
| `accounts.microsoft` | The organisation's own Microsoft 365 app registration: `clientId`, and `tenant` (its directory's id or domain; without it, any work or school account). It's for the accounts of the organisation's domains (a domain's profile's for its own; the others: `accounts.domains`, those it names servers for, and `tenant` when it's a domain); any other account, a personal one among them, signs in as it always did. An account of those domains signed in before signs in once more. Registering it, and granting its permissions for everyone: [An organisation's own app](oauth.md#an-organisations-own-app). |
| `signature` | A template: `{name}`, `{title}`, `{department}`, `{phone}`, `{mobile}`, `{office}`, `{company}`, `{email}`. People give their details in File › Info (Exchange and Microsoft 365 fill in name, title and department from the directory, those not given, once the account is online; on Microsoft 365, once the person has allowed searching the directory, which the Address Book offers); in text, a line whose details are missing goes. `text` and `html` (either), `name`, `locked` (it can't be changed or removed, nor another made the default), `newMessages` and `replies` (it's the default for them; `true` unless said). Unlocked, it's put in once, and again only when the profile's changes. |
| `disclaimer` | A notice under every message sent from the domain's accounts, meeting invitations and answers included (`text`, and `html` for formatted mail), added as it's sent: before it's signed or encrypted, and never in the message being written, where it could be taken out. A reaction, which is its emoji alone, goes without it. |
| `templates` | Templates for everyone (`title`, and `text` or `html` or both; at most 200), listed first under **My templates** on a message's ribbon and put into a message as the person's own are, but not changed or deleted there; one of the person's can't take a title of theirs. A domain's profile's come after the top's, each title once. |
| `agents` | The accounts AI agents may reach: those whose address is of one of `domains` (compared without case; with `subdomains: true`, `mail.contoso.example`'s too). Every other account is kept from them as if the person had turned it off under **File › Options › AI agents**, where it shows off and locked: left out of all they read, named in no command of theirs, and in the MCP server's reading with MailCraft closed. The person can keep more accounts from them, never fewer. An empty list keeps every account from them; without `agents`, nothing changes. Turning agents off, read only, or asked about each command are `settings` (`agents`, `agentsRun`). |
| `profiles` | More institutions in one file, each with `domains` (and one `default`), and any key above but `profiles`. |

For the script browser, the policy keys are `ai.scriptBrowserOn`, `ai.scriptBrowserEndpoint`
and `ai.scriptBrowserAlternate`. The default and alternate accept `cef`, `agent-browser`,
a loopback IP address with a nonzero port, or `mcp:<server-name>` for a configured MCP server.
The picker lists enabled servers advertising Chrome DevTools or Playwright navigation or snapshot tools as **MCP tools**. For another enabled server, enter `mcp:<server-name>` in the endpoint setting. The server controls its browser session. Selecting it
leaves mail permissions, MCP tool approvals and existing Chrome profile permissions intact.
A saved script can discover tools with `find_tools()` and use the server’s advertised
actions, for example `mcp("devtools", "take_snapshot", #{})` when that server advertises
`take_snapshot`. A kept script pauses when an MCP tool requires approval. After approval, the tool runs and its completed result returns to the waiting script. This lets a script inspect a snapshot before deciding what to click. Choose CEF or
agent-browser for MailCraft’s private run page, live pane and `browser()` commands. CEF opens a private bundled browser.
The agent-browser provider starts the CLI with an isolated Chromium profile.
MailCraft selects that run’s page by its debugging target ID. The browser tab and saved
scripts interact with the same page. Switching chats keeps that page open. Stopping a run
closes its page while other chats continue.

In the chat transcript, **View browser** opens the named script’s page. A wide assistant
pane also offers **Show beside chat**. To operate a running script’s page, choose
**Take control**. MailCraft lets any browser action already sent finish, then waits for
**Resume script** before returning its result to the script. If a script asks for another
browser action during manual control and you change the page, that pending action returns
an error on resume. Closing the page reports an error to any script waiting for it.

Approved scripts on desktop can use these browser actions with the managed CEF and agent-browser providers.

```rhai
browser(#{action: "navigate", url: params.url, session: "chat"});
browser(#{action: "check_verification"});
browser(#{action: "wait_actionable", selector: "#show-results"});
browser(#{action: "click", selector: "#show-results"});
browser(#{action: "wait_for", selector: "#results"});
browser(#{action: "read_text", selector: "#results"})
```

To use a site's search form, open its home page, click the visible field, type the
query, then submit through the focused field. For example, after navigating to a site
whose search field is named `q`:

```rhai
let field = "textarea[name=q],input[name=q]";
browser(#{action: "click", selector: field});
browser(#{action: "type", selector: field, text: params.query});
browser(#{action: "press_key", key: "Enter"});
```

On desktop, `snapshot` returns up to 256 accessible nodes with role, name and state.
Use a current role and name with `click_role` or `replace_role`. The label variants
`click_label` and `replace_label` find form controls by their accessible name.
Each call resolves the current page again. Missing and ambiguous controls give different errors.
Supply empty text to clear a field. Use `read_title` and `read_url` for page information,
`read_text` for a visible element, and `read_value` for a visible form control.
Both element reads require a CSS selector matching exactly one element.

```rhai
browser(#{action: "replace_label", label: "Search", text: params.query});
browser(#{action: "press_key", key: "Enter"});
let result = browser(#{action: "wait_outcome", outcomes: #{results: "main article", empty: "#empty"}, timeout_ms: 5000});
```

`result.outcome` is the first visible match in alphabetical name order,
or `verification`, `timeout` or `closed`. Verification takes priority over the named matches.
A wait observes the page without repeating the preceding action. Android WebView and iOS
WKWebView support `navigate`, `tabs`, `screenshot`, `evaluate`, `click`, `type`, `wait_for`
and `close`. MCP browser servers expose their own tool schemas through `find_tools()`.

Use `wait_for` when an element only needs to exist. Use `wait_actionable` when it must be
enabled and reachable by a click. Desktop clicks perform this check automatically.
Navigation requests to the same host share pacing across chats, including waits requested by
the server. A new browser run gets a fresh page by default. Use `session: "chat"` on the
first call of participating runs to retain a page with matching permissions in that chat.
To keep two pages, give each one a name on the first browser call of a CEF or
agent-browser script, for example
`browser(#{action: "navigate", url: params.url, session: "chat", page: "sources"})`.
Names accept 1–64 ASCII letters, digits, underscores or hyphens. Later actions in
that script stay on the selected page even when someone switches tabs. Another run
in the same chat can reopen the name with the same permissions. Each Chrome sharing
grant controls the single tab selected in Chrome.

In the desktop Browser pane, **New tab** opens another page. Right-click a link
and choose **Open in new tab** to keep the original page. Ctrl+Tab and
Ctrl+Shift+Tab switch pages. **Close tab** cancels work on that page and
discards its session.

When the site needs the person's input, a script can call
`browser(#{action: "request_handoff"})`. The person operates the current tab and chooses
**Resume script** to continue. Navigation checks for recognized verification notices.
Use `check_verification` after a click or another page change. A site may use unfamiliar
wording, so scripts should confirm their expected content before interpreting a search result.

A chat follows the default until the person chooses the alternate browser. That choice stays
with the selected provider when an administrator changes the default. If the administrator
removes the selected provider, the person can choose another one in the chat.
Locking any of these keys locks the browser switch and provider settings together.

### Several institutions

An account follows its domain's profile (else the top of the file): its servers, signature,
disclaimer and whether AI agents reach it (`agents`). What is the window's alone follows the top, then the profile marked `default`. A
setting locked in the profile of any of the person's domains stays locked; of the policies
(`updates`, `requireEncryption`, `certificateExceptions`, `onlyOrganisationDomains`, `lookups`)
the strictest wins.

## The named values

Group Policy, and a macOS configuration profile, can set the profile whole (`Profile`, its JSON;
or `ProfileFile`, a file's full path) and these, each over it:

| Name | Type | |
|---|---|---|
| `Profile` | text (lines) | The profile's JSON. |
| `ProfileFile` | text | The full path of a profile file (only administrators should be able to change it). |
| `Organisation`, `Contact` | text | The organisation's name, and who to ask. |
| `Updates` | text | `off`, `stable` or `on`, locked. |
| `UpdateMirror` | text | As `updateMirror`. |
| `RequireEncryption` | number (1) | As `requireEncryption`. |
| `CertificateExceptions` | number (0) | As `certificateExceptions: false`. |
| `WebPictures` | number (0) | Pictures from the web never load by themselves, for no sender: locked. |
| `AIAgents` | text | `off`, `read` (read only), `ask` (each command asked for, none let run without asking): locked. |

A macOS configuration profile may also carry the profile's own keys (`settings`, `accounts`,
`signature`…) as keys of its own, as the sample does.

## What it can't do

- Locks hold in MailCraft on this computer. Someone with an administrator's rights, a portable
  copy, or another mail program isn't bound by them; what must hold everywhere (a disclaimer, no
  mail leaving unencrypted) belongs on the mail server too.
- A signature in the message being written can be edited there, as any text; the disclaimer,
  added as the message is sent, can't.
- No password, and no certificate, is ever set by a profile.
