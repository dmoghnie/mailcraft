// The browser's tabs as MailCraft uses them: listing them, opening one, an operation in one's
// page (page-*.js), waiting for it, and what an action changed. Every operation names the site
// MailCraft approved for it; the tab must still be on it, here and again in the page.

const LOAD_WAIT_MS = 10000;
const TABS_MOST = 100;
// How long a page has to start loading after an action, before its effects are looked at.
const SETTLE_MS = 250;
const NEW_TABS_SAID = 10;
const URL_SAID = 2048;
const TITLE_SAID = 300;
const WAIT_MOST_MS = 30000;

// The site of an HTTPS address with no name or password in it; null for any other.
function siteOf(url) {
    try {
        const u = new URL(url);
        return u.protocol === "https:" && !u.username && !u.password ? u.hostname.toLowerCase() : null;
    } catch { return null; }
}
function blocked(host, deny, allow) {
    if (!Array.isArray(deny) || !(allow === null || allow === undefined || Array.isArray(allow))) return true;
    const name = host.toLowerCase();
    return deny.some((domain) => typeof domain !== "string" || name === domain.toLowerCase() || name.endsWith("." + domain.toLowerCase())) ||
        (Array.isArray(allow) && !allow.some((domain) => typeof domain === "string" && name === domain.toLowerCase()));
}
// MailCraft's operation `op` in tab `tabId`'s top document, on the site `site` it was approved
// for, a form submitted only as the policy `forms` MailCraft sent says: the page code injected
// (it keeps its state between operations, per document), then run. What it gives back:
// `{ok, result}`, or `{ok:false, why}`.
async function pageRun(tabId, op, site, forms = null) {
    await ext.scripting.executeScript({target:{tabId}, files:PAGE_FILES});
    const [frame] = await ext.scripting.executeScript({target:{tabId}, func:(o, s, f) => globalThis.mailcraftPage.run(o, s, f), args:[op, site, forms]});
    const answer = frame?.result;
    return answer && typeof answer === "object" && typeof answer.ok === "boolean" ? answer : {ok:false, why:"element"};
}
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// Settles once the tab finishes loading, or after `ms`.
function loading(tabId, ms = LOAD_WAIT_MS) {
    let settle;
    const done = new Promise((resolve) => { settle = resolve; });
    const listener = (id, change) => { if (id === tabId && change.status === "complete") finish(); };
    const timer = setTimeout(finish, ms);
    function finish() {
        clearTimeout(timer);
        ext.tabs.onUpdated.removeListener(listener);
        settle();
    }
    ext.tabs.onUpdated.addListener(listener);
    ext.tabs.get(tabId).then((t) => { if (!t || t.status === "complete") finish(); }, finish);
    return {done, finish};
}
async function tabsOf(message) {
    const [front] = await ext.tabs.query({active:true,lastFocusedWindow:true});
    const tabs = await ext.tabs.query({});
    return tabs.map((t) => ({t,host:siteOf(t.url || "")}))
        .filter(({t, host}) => host && Number.isSafeInteger(t.id) && t.id > 0 && !blocked(host, message.blocked, message.allowed))
        .slice(0, TABS_MOST)
        .map(({t, host}) => ({tab:t.id,host,title:(t.title || "").slice(0, TITLE_SAID),active:t.id === front?.id}));
}

// What the tabs were before an action, to say after it what changed.
async function before(tabId) {
    const tabs = await ext.tabs.query({}).catch(() => []);
    const tab = tabs.find((t) => t.id === tabId);
    return {ids:new Set(tabs.map((t) => t.id)), url:tab?.url || "", title:tab?.title || "", downloads:downloadsStarted()};
}
// What an action changed, once the page settled: the tab's address and title, the tabs it
// opened (blocked sites unnamed), whether a download started, and the page map's changes (none
// asked of a page that's on another site now). MailCraft shows a page's address and title only
// on a site approved in the chat.
async function effects(l, tabId, host, was, message) {
    await sleep(SETTLE_MS);
    if ((await ext.tabs.get(tabId).catch(() => null))?.status === "loading") await loading(tabId).done;
    const tab = await ext.tabs.get(tabId).catch(() => null);
    const out = {tab:tabId};
    if (!tab) out.closed = true;
    else {
        out.host = siteOf(tab.url || "");
        if (tab.url !== was.url) out.url = (tab.url || "").slice(0, URL_SAID);
        if (tab.title !== was.title) out.title = (tab.title || "").slice(0, TITLE_SAID);
        l.lastUrl.set(tabId, tab.url || "");
    }
    const opened = (await ext.tabs.query({}).catch(() => [])).filter((t) => Number.isSafeInteger(t.id) && !was.ids.has(t.id));
    if (opened.length) {
        out.tabs = opened.slice(0, NEW_TABS_SAID).map((t) => {
            const site = siteOf(t.pendingUrl || t.url || "");
            return {tab:t.id, host:site && !blocked(site, message.blocked, message.allowed) ? site : null};
        });
    }
    if (was.downloads.count() > 0) out.download = true;
    was.downloads.stop();
    if (tab && out.host === host) {
        const map = await pageRun(tabId, {op:"effects"}, host).catch(() => null);
        if (map?.ok) out.map = map.result;
    }
    return out;
}

async function openTab(l, op, message) {
    const host = siteOf(op.url);
    if (!host || blocked(host, message.blocked, message.allowed)) throw new Error("site");
    const was = await before(-1);
    const tab = await ext.tabs.create({url:op.url,active:false});
    was.ids.add(tab.id);
    l.driven.add(tab.id);
    mark(l);
    await loading(tab.id).done;
    return effects(l, tab.id, null, was, message);
}

// Tab `op.tab`, still on its approved site and not blocked, for an operation there.
async function tabFor(op, message) {
    const tab = await ext.tabs.get(op.tab).catch(() => null);
    const sites = [op.host].concat(op.op === "navigate" ? [siteOf(op.url)] : []);
    if (!tab || siteOf(tab.url || "") !== op.host || sites.some((s) => !s || blocked(s, message.blocked, message.allowed))) {
        throw new Error("site");
    }
    return tab;
}

// An operation in a tab's page. One that acts says what it changed; one that reads gives what
// it read. A refusal comes back as `{ok:false, reason}`; an element several match, an option
// that isn't one, or what covers the element, comes back as a result naming it (`refused`), for
// MailCraft to show fenced; a form's submission to ask about, as one naming its button and the
// site it sends to.
async function inTab(l, op, message) {
    const tab = await tabFor(op, message);
    const acts = ["click", "type", "select", "key", "navigate"].includes(op.op);
    const was = acts ? await before(tab.id) : null;
    let page;
    try {
        if (op.op === "navigate") {
            const url = new URL(op.url);
            if (url.protocol !== "https:" || url.username || url.password) throw new Error("site");
            await ext.tabs.update(tab.id, {url:url.href});
            await sleep(SETTLE_MS);
            await loading(tab.id).done;
            page = {ok:true, result:{done:"navigate"}};
        } else if (op.op === "wait") {
            page = await waitIn(l, tab, op, message);
        } else {
            page = await pageRun(tab.id, op, op.host, message.forms);
        }
    } catch (e) {
        was?.downloads.stop();
        throw e;
    }
    if (!page.ok) {
        was?.downloads.stop();
        if (page.why === "several" || page.why === "several_options" || page.why === "no_option") {
            return {refused:page.why, matches:page.matches, count:page.count, options:page.options};
        }
        if (page.why === "form") return formAsked(page);
        if (page.why === "covered" && page.by) return covered(page.by);
        throw new Error(page.why || "element");
    }
    l.driven.add(tab.id);
    mark(l);
    if (!acts) return page.result;
    return {...page.result, ...(await effects(l, tab.id, op.host, was, message))};
}

// A form's submission the page didn't make, for MailCraft to ask about: its button's text and
// the site it sends to.
function formAsked(page) {
    return {refused:"form", site:typeof page.site === "string" ? page.site : "", button:typeof page.button === "string" ? page.button : "", ask:page.ask === true};
}

// A click something covers, not made: what covers the element, for MailCraft to show fenced
// (its name is the page's words): its role and name, its ref, and its close button's ref if any.
function covered(by) {
    const ref = (r) => (typeof r === "string" && /^e[1-9][0-9]{0,6}$/.test(r) ? r : undefined);
    const text = (s, most) => (typeof s === "string" ? s.slice(0, most) : "");
    return {refused:"covered", by:{role:text(by.role, 24), name:text(by.name, TITLE_SAID), ref:ref(by.ref), close:ref(by.close)}};
}

// A wait: for the address or the page's loading, watched here; for text or an element, in the
// page, looked for again in the next document when the page goes to another one meanwhile.
async function waitIn(l, tab, op, message) {
    const ms = Math.min(Math.max(Number(op.timeout_ms) || 0, 0), WAIT_MOST_MS);
    const end = Date.now() + ms;
    const until = op.until || {};
    const left = () => Math.max(0, end - Date.now());
    const urlMet = (t) => {
        const url = t?.url || "";
        if (until.for === "url_changes") return url !== (l.lastUrl.get(tab.id) ?? tab.url);
        if (until.for === "url_contains") return typeof until.text === "string" && url.toLowerCase().includes(until.text.toLowerCase());
        return t?.status === "complete";
    };
    if (["url_changes", "url_contains", "load"].includes(until.for)) {
        const met = await new Promise((resolve) => {
            const listener = (id, change, t) => { if (id === tab.id && (change.url || change.status) && urlMet(t)) finish(true); };
            const timer = setTimeout(() => finish(false), ms);
            function finish(value) {
                clearTimeout(timer);
                ext.tabs.onUpdated.removeListener(listener);
                resolve(value);
            }
            ext.tabs.onUpdated.addListener(listener);
            ext.tabs.get(tab.id).then((t) => { if (urlMet(t)) finish(true); }, () => finish(false));
        });
        const now = await ext.tabs.get(tab.id).catch(() => null);
        const host = siteOf(now?.url || "");
        return {ok:true, result:{met, waited_ms:ms - left(), host, ...(host === op.host ? {url:(now.url || "").slice(0, URL_SAID)} : {})}};
    }
    for (;;) {
        try {
            const page = await pageRun(tab.id, {...op, timeout_ms:left()}, op.host);
            if (page.ok || page.why !== "element" || left() === 0) return page;
        } catch { /* The page went to another document meanwhile. */ }
        if (left() === 0) return {ok:true, result:{met:false, waited_ms:ms}};
        await sleep(Math.min(SETTLE_MS, left()));
        await loading(tab.id, left()).done;
        const now = await ext.tabs.get(tab.id).catch(() => null);
        if (siteOf(now?.url || "") !== op.host) return {ok:false, why:"site"};
    }
}
