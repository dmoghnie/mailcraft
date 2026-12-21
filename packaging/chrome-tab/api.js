// The one place the extension names its browser: Chrome's `chrome`, Firefox's and Safari's
// `browser`. Everything MailCraft uses is promise-based in all three, so the rest of the
// extension speaks to `ext` alone. The page code (page-*.js) uses none of it.
globalThis.ext = globalThis.browser ?? globalThis.chrome;
// The page code, injected before each operation in a tab, in this order.
globalThis.PAGE_FILES = ["page-map.js", "page-act.js", "page-run.js"];
