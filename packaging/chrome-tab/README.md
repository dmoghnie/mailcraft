# MailCraft Chrome control

The extension through which MailCraft's AI uses the person's Chrome (how to install it:
`../chrome-tab-install.md`). It uses Chrome's `scripting` API only: never the debugger, so Chrome
shows no "debugging this browser" bar, and the same code can run in Firefox and Safari.

## Files

| File | What it does |
|---|---|
| `manifest.json` | Chrome's manifest (MV3). Its `key` fixes the unpacked extension's ID. |
| `api.js` | The one adapter: `ext` is `browser` where it exists (Firefox, Safari), else `chrome`; and the page files' list. |
| `worker.js` | The connection to MailCraft's native host, and each action's dispatch; a read or a wait the page doesn't answer in time is given up (MailCraft asks it once more), an action never. |
| `tabs.js` | Tabs: listing, opening, an operation in a page, waits on the address, what an action changed. |
| `files.js` | Downloads into a chat and uploads from it. |
| `page-map.js` | Page code: the page map, its refs, finding an element by ref, text and role, or selector; a stale ref found again by its role and name when one element has them. |
| `page-act.js` | Page code: click (the full pointer sequence), type, select, key, and the guards; what covers an element, named with its close button; a form submitted only as the policy MailCraft sends with the operation says. |
| `page-run.js` | Page code: waits (a MutationObserver), settling, the map's delta, and the operations' dispatch. |
| `popup.html`, `popup.js` | Connect, Take control, Disconnect. |

The page code (`page-*.js`) uses standard DOM only and none of the extension API; the worker injects
it into the tab's top document before each operation (`scripting.executeScript` with `files`), and
it keeps its refs there, per document. Same-origin frames and open shadow roots are walked; frames
from other sites are counted, not read.

## Tests

```sh
node --test packaging/tests/chrome-tab/*.test.cjs
```

They run the page code on a small DOM written for them (`packaging/tests/chrome-tab/dom.cjs`; no
package to install) and the worker on a fake `chrome`. They aren't part of `cargo xtask ci`. What
that DOM can't show is checked by hand in Chrome, on a local HTTPS page such as
`packaging/tests/chrome-tab/fixture.html`, never a real site:

- [ ] The map lists the fixture's mail rows (plain divs, no links) as rows with refs, and not their cells.
- [ ] A click by ref opens the row (the fixture's own listener runs) and the answer lists what was added.
- [ ] While "PLEASE WAIT…" covers the page, a click says what covers the element (an overlay, "PLEASE WAIT…"); `chrome_wait` with `gone` returns once it goes.
- [ ] With a dialog over the page, a click names the dialog and gives its close button's ref; clicking that ref closes it.
- [ ] After the page draws its list again (new elements, the same rows), a click by a row's old ref clicks the row of that name and says which ref it has now; with two rows of one name it's refused as stale.
- [ ] Typing into the search field shows the text and fires the page's input listener; the password field is refused.
- [ ] Choosing an option in the select changes it; Tab moves the focus to the next field.
- [ ] A link to another site and a `target=_blank` link are refused; the form's submit button (and Enter in its field) submits it with Submitting forms allowed, is asked about on a card with Ask each time, and is refused with Off.
- [ ] After a click that loads another page, the old refs are stale and the answer says it's a new page.
- [ ] Take control pauses it; Disconnect ends it; Chrome shows no debugging bar at any point.

## Store packages

`../chrome-tab-store/package.sh` builds the Chrome Web Store zip (no `key`, MailCraft's icon), with
the listing text and privacy answers (`listing.md`) and what publishing would take
(`publishing.md`). Nothing is uploaded. Once the store gives its own ID, MailCraft is built with it
(`MAILCRAFT_CHROME_STORE_ID`) and the native host accepts, and registers, both extensions.

## Firefox and Safari

Not built yet (Firefox is issue #194). The page code and `api.js` run as they are; each needs:

**Firefox**

- Its own manifest: `background.scripts` listing `api.js`, `tabs.js`, `files.js`, `worker.js` in
  that order (Firefox has no service worker for extensions; `worker.js` skips `importScripts` when
  `ext` exists), and `browser_specific_settings.gecko.id`. No `key`.
- The native host registered in Firefox's folder (`~/Library/Application Support/Mozilla/NativeMessagingHosts/`)
  with `allowed_extensions` naming that ID in place of `allowed_origins`.
- The host's check of its caller changed for Firefox, which starts it with the manifest's path
  and the extension's ID as its arguments, not the extension's origin.
- `optional_host_permissions` as Chrome has it; `pendingUrl` doesn't exist there (the code falls
  back to `url`).

**Safari**

- A Safari Web Extension inside a signed macOS app (Xcode's `safari-web-extension-converter`
  makes the project from this folder), distributed as Apple allows.
- Native messaging goes to the containing app's extension handler, not to a program on stdio:
  that handler would carry the messages to MailCraft's socket, as `mailcraft-chrome-host` does.
- Safari has no `downloads` API: `ext.downloads` is missing, and downloads into a chat are refused
  there (uploads work).
- Site access is granted in Safari's own settings, per site.
