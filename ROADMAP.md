# Roadmap

MailCraft is heading toward the everyday Outlook mail workflow, over IMAP and SMTP,
as an open-source, local-first app for Windows, macOS, Linux and the browser.

## Where it stands

- **Scope:** v1 is the everyday Outlook mail workflow. What it still lacks is in
  [known gaps](docs/gaps.md), most-hit first.

## Browser automation on the fork

Approved scripts can call public HTTPS services when script internet access is on.
A blocked domain also blocks its subdomains. Model locality and account mail permissions remain separate settings.
A saved script invoked by name in an assistant chat can also use a local Chromium debugging endpoint.
The endpoint and the browser access switch are under **File › Options › AI › Assistant › Scripts**.
The assistant can also search the web through Brave Search or Tavily and read pages by their links,
each off until turned on under **File › Options › AI › Assistant › Web**.
The desktop app will embed Chromium through a source build of CEF with FFmpeg disabled.
The macOS build checks the framework’s dependencies before creating the distribution. We will use Vercel’s
`agent-browser` to exercise the navigation, snapshot and interaction commands.
Assistants can use Chrome DevTools through MailCraft’s existing MCP support.
On macOS, MailCraft’s extension lets a chat work in the person’s signed-in Chrome, site by site.
The implementation is tracked in [the browser automation issue](https://github.com/dmoghnie/mailcraft/issues/78).

## Agent storage on the fork

The desktop app will bundle a native `pglite-rs` helper for agent sessions, scratch data,
memory and operational knowledge. PostgreSQL will run in its own process so opening an
agent database preserves the mail app’s working directory. Agents will use pgvector for
similarity search and LISTEN/NOTIFY to tell open sessions about committed changes.
Desktop integration and packaging are tracked in [the agent store issue](https://github.com/dmoghnie/mailcraft/issues/79).

## Headline numbers

These numbers are as of v0.34.

| | |
|---|---|
| Crates | 12 libraries, 3 apps and `xtask` |
| Commands | 283 (list them with `mailcraft-cli commands`) |
| Tests | 2,006, over in-memory servers, data files, TCP and the headless UI |
| Languages | 19, including Arabic and Hebrew |
| Platforms | Windows, macOS and Linux; the browser, for JMAP accounts |

## Next

The work left is listed in [known gaps](docs/gaps.md), most-hit first:

- Dragging attachments out of MailCraft on a Wayland-only desktop.
- Signed releases and signed updates.
- MailCraft on phones: the Android app past its first build (calendar, people, attachments,
  notifications, checking in the background), and the iOS app built and tested on a Mac.

See [what each version added](CHANGELOG.md) and [what's still missing](docs/gaps.md).
