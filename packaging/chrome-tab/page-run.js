// Waiting in a page, and what MailCraft's operations do in it (`run`): each checks first that
// the page is still on the site MailCraft approved, so a tab that moved on is left alone.
// Waits watch the page with a MutationObserver, looking again now and then only for what
// mutations don't show (a style sheet's change). Standard DOM only.
(() => {
"use strict";
const P = (globalThis.mailcraftPage ??= {});

const TEXT_READ_MOST = 16384;
const TITLE_MOST = 4096;
const URL_MOST = 8192;
const LOOK_EVERY_MS = 100;
const BACKSTOP_MS = 1000;
const QUIET_MS = 300;
const SETTLE_MOST_MS = 2000;
const WAIT_MOST_MS = 30000;

// The page's visible text, its same-origin frames' too.
function pageText() {
    let text = document.body?.innerText || "";
    for (const frame of document.querySelectorAll("iframe,frame")) {
        try { text += "\n" + (frame.contentDocument?.body?.innerText || ""); } catch { /* Another site's frame isn't read. */ }
    }
    return P.clean(text).toLowerCase();
}

function met(until) {
    switch (until.for) {
        case "text": return pageText().includes(P.clean(until.text).toLowerCase());
        case "gone": return !pageText().includes(P.clean(until.text).toLowerCase());
        case "element": {
            const target = until.target;
            if (target.ref) return !!P.resolve(target).el;
            try { return Array.from(document.querySelectorAll(target.selector)).some(P.visible); } catch { return false; }
        }
        default: return false;
    }
}

// Calls `look` whenever the page changes (at most every LOOK_EVERY_MS), and every BACKSTOP_MS,
// until it says to stop or `ms` pass: what it said, or "timeout".
function watching(look, ms) {
    return new Promise((resolve) => {
        let finished = false;
        let pending = null;
        const observer = new MutationObserver(() => {
            if (!pending) pending = setTimeout(() => { pending = null; check(); }, LOOK_EVERY_MS);
        });
        const backstop = setInterval(check, BACKSTOP_MS);
        const timer = setTimeout(() => finish("timeout"), ms);
        function finish(value) {
            if (finished) return;
            finished = true;
            observer.disconnect();
            clearInterval(backstop);
            clearTimeout(timer);
            clearTimeout(pending);
            resolve(value);
        }
        function check() {
            const said = look();
            if (said) finish(said);
        }
        observer.observe(document, {subtree:true, childList:true, characterData:true, attributes:true});
        check();
    });
}

P.wait = async function (until, ms) {
    const started = Date.now();
    const said = await watching(() => (met(until) ? "met" : null), Math.min(Math.max(Number(ms) || 0, 0), WAIT_MOST_MS));
    return {ok:true, result:{met:said === "met", waited_ms:Date.now() - started}};
};

// Once the page has been quiet for QUIET_MS, or after SETTLE_MOST_MS.
P.settle = function () {
    let last = Date.now();
    return new Promise((resolve) => {
        const observer = new MutationObserver(() => { last = Date.now(); });
        observer.observe(document, {subtree:true, childList:true, characterData:true, attributes:true});
        const started = Date.now();
        const tick = setInterval(() => {
            const now = Date.now();
            if (now - last >= QUIET_MS || now - started >= SETTLE_MOST_MS) {
                clearInterval(tick);
                observer.disconnect();
                resolve();
            }
        }, 50);
    });
};

// The one element `target` names, for an action: the map taken before it, to say after what
// it changed. A stale ref found again by its role and name is said (`refound`: from which ref
// to which), so what's read next uses the ref valid now.
function acting(target, act) {
    const found = P.resolve(target);
    if (!found.el) return {ok:false, why:found.why, matches:found.matches, count:found.count};
    P.takeBaseline();
    const done = act(found.el);
    if (done.ok) {
        done.result.ref = P.refOf(found.el);
        if (found.refound) done.result.refound = found.refound;
    }
    return done;
}

// MailCraft's operation `op`, on the site `site` it was approved for; a form submitted only as
// its policy `forms` says (page-act.js).
P.run = async function (op, site, forms) {
    if (location.protocol !== "https:" || location.hostname.toLowerCase() !== site) return {ok:false, why:"site"};
    switch (op.op) {
        case "read_title": return {ok:true, result:document.title.slice(0, TITLE_MOST)};
        case "read_url": return {ok:true, result:location.href.slice(0, URL_MOST)};
        case "read_text": {
            const found = P.resolve({selector:op.selector});
            return found.el ? {ok:true, result:found.el.innerText.slice(0, TEXT_READ_MOST)} : {ok:false, why:found.why, matches:found.matches, count:found.count};
        }
        case "snapshot": return P.snapshot(op);
        case "click": return acting(op.target, (el) => P.click(el, forms));
        case "type": return acting(op.target, (el) => P.type(el, op.text));
        case "select": return acting(op.target, (el) => P.select(el, op.option));
        case "key": {
            if (op.target) return acting(op.target, (el) => P.key(el, op.key, forms));
            P.takeBaseline();
            return P.key(null, op.key, forms);
        }
        case "wait": return P.wait(op.until, op.timeout_ms);
        case "effects": {
            await P.settle();
            return {ok:true, result:P.delta()};
        }
        case "download": {
            const found = P.resolve({selector:op.selector});
            return found.el ? P.downloadClick(found.el, forms) : {ok:false, why:"element"};
        }
        case "upload": return P.upload(op);
        default: return {ok:false, why:"unsupported"};
    }
};
})();
