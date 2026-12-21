// One connection to MailCraft for this Chrome profile: Connect asks MailCraft, and the person
// allows it in one chat there. It stays in memory: losing either side of the native port ends
// it. MailCraft asks the person before each new site (host); every action names the site it was
// approved for, and is refused when the tab is no longer on it.
const ACCESS = {origins:["https://*/*"]};
const HOST = "org.mailcraft.chrome_tab";
const LOAD_WAIT_MS = 10000;
const TABS_MOST = 100;
// Files: at most 25 MB downloaded into a chat and 20 MB uploaded from one (MailCraft's limits),
// an upload arriving in parts (Chrome's messages from the host carry at most 1 MB each).
const DOWNLOAD_MOST = 25 * 1024 * 1024;
const UPLOAD_BASE64_MOST = Math.ceil(20 * 1024 * 1024 / 3) * 4;
const PARTS_MOST = 64;
const DOWNLOAD_START_MS = 15000;
const DOWNLOAD_WAIT_MS = 120000;
let link;
let lastError = "";
let connecting = false;

function notify() {
    chrome.runtime.sendMessage({changed:true}).catch(() => {});
}
function badge(tab, text, title) {
    chrome.action.setBadgeText({tabId:tab,text}).catch(() => {});
    chrome.action.setTitle({tabId:tab,title}).catch(() => {});
}
function mark(l) {
    for (const tab of l.driven) {
        badge(tab,l.paused ? "YOU" : "ON",l.paused ? "You control Chrome" : "MailCraft chat " + l.chat + " uses this tab");
    }
}
function revoke(l, reason) {
    if (!l || link !== l) return;
    link = undefined;
    lastError = reason;
    for (const tab of l.driven) badge(tab,"","MailCraft Chrome control");
    // A file downloaded for MailCraft and not taken yet isn't left behind.
    for (const id of l.downloads.values()) discard(id);
    l.port.disconnect();
    notify();
}
function status() {
    return {active:!!link,attached:!!link?.chat,asked:!!link?.asked,paused:!!link?.paused,chat:link?.chat,
        driven:link ? link.driven.size : 0,error:lastError};
}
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

// Runs in Chrome's isolated world in the tab's top document. The site is checked in the page
// itself, so a tab that moved on since MailCraft approved it is left alone.
function onPage(op, site) {
    if (location.protocol !== "https:" || location.hostname.toLowerCase() !== site) throw new Error("site");
    function visible(selector) {
        const matches = document.querySelectorAll(selector);
        const node = matches.length === 1 ? matches[0] : null;
        if (!(node instanceof HTMLElement) || !node.getClientRects().length ||
            !node.checkVisibility({opacityProperty:true,visibilityProperty:true})) throw new Error("element");
        return node;
    }
    switch (op.op) {
        case "read_title": return document.title.slice(0, 4096);
        case "read_url": return location.href.slice(0, 8192);
        case "read_text": return visible(op.selector).innerText.slice(0, 16384);
        case "click": {
            const node = visible(op.selector);
            if (node.matches(":disabled") ||
                node.closest("input[type=password],input[type=file]")) throw new Error("element");
            // A default form submission or a label activation can send entered data or
            // open a file picker. Leave those controls for the person using Chrome.
            const label = node.closest("label");
            const control = label?.control || node.closest("input,button");
            if (control && ((control.form && ["submit", "image", "reset"].includes(control.type)) ||
                ["password", "file"].includes(control.type))) throw new Error("element");
            // A link to another site, a new window, a download or a ping goes elsewhere than
            // this approved page: MailCraft asks for the other site and navigates instead.
            const anchor = node.closest("a[href]");
            const target = anchor?.target || document.querySelector("base[target]")?.target;
            if (anchor && (new URL(anchor.href).origin !== location.origin || (target && target !== "_self") ||
                anchor.hasAttribute("download") || anchor.hasAttribute("ping"))) throw new Error("element");
            node.click(); return true;
        }
        case "navigate": {
            const url = new URL(op.url);
            if (url.protocol !== "https:" || url.username || url.password) throw new Error("site");
            location.assign(url.href);
            return true;
        }
        // The click that starts a download: a link elsewhere or one marked to download is
        // allowed here, never a form's submission or a password field.
        case "download": {
            const node = visible(op.selector);
            const control = node.closest("label")?.control || node.closest("input,button");
            if (node.matches(":disabled") || node.closest("input[type=password]") ||
                (control && ((control.form && ["submit", "image", "reset"].includes(control.type)) || control.type === "password"))) {
                throw new Error("element");
            }
            node.click(); return true;
        }
        // One of the chat's files, into a file field (which is often hidden behind the site's
        // own button) or dropped on a visible element. Nothing is submitted.
        case "upload": {
            const matches = document.querySelectorAll(op.selector);
            const node = matches.length === 1 ? matches[0] : null;
            if (!(node instanceof HTMLElement) || node.closest("input[type=password]")) throw new Error("file");
            const bytes = Uint8Array.from(atob(op.data), (c) => c.charCodeAt(0));
            const transfer = new DataTransfer();
            transfer.items.add(new File([bytes], op.name, {type:op.mime}));
            if (!op.drop) {
                if (!(node instanceof HTMLInputElement) || node.type !== "file" || node.disabled) throw new Error("file");
                node.files = transfer.files;
                node.dispatchEvent(new Event("input", {bubbles:true}));
                node.dispatchEvent(new Event("change", {bubbles:true}));
                return true;
            }
            if (!node.getClientRects().length) throw new Error("file");
            for (const type of ["dragenter", "dragover", "drop"]) {
                node.dispatchEvent(new DragEvent(type, {bubbles:true, cancelable:true, dataTransfer:transfer}));
            }
            return true;
        }
        default: throw new Error("unsupported");
    }
}

// Settles once the tab finishes loading, or after LOAD_WAIT_MS.
function loading(tabId) {
    let settle;
    const done = new Promise((resolve) => { settle = resolve; });
    const listener = (id, change) => { if (id === tabId && change.status === "complete") finish(); };
    const timer = setTimeout(finish, LOAD_WAIT_MS);
    function finish() {
        clearTimeout(timer);
        chrome.tabs.onUpdated.removeListener(listener);
        settle();
    }
    chrome.tabs.onUpdated.addListener(listener);
    return {done, finish};
}
async function landed(tabId) {
    const tab = await chrome.tabs.get(tabId).catch(() => null);
    return {tab:tabId,host:tab ? siteOf(tab.url || "") : null};
}
async function tabsOf(message) {
    const [front] = await chrome.tabs.query({active:true,lastFocusedWindow:true});
    const tabs = await chrome.tabs.query({});
    return tabs.map((t) => ({t,host:siteOf(t.url || "")}))
        .filter(({t, host}) => host && Number.isSafeInteger(t.id) && t.id > 0 && !blocked(host, message.blocked, message.allowed))
        .slice(0, TABS_MOST)
        .map(({t, host}) => ({tab:t.id,host,title:(t.title || "").slice(0, 300),active:t.id === front?.id}));
}
async function openTab(l, op, message) {
    const host = siteOf(op.url);
    if (!host || blocked(host, message.blocked, message.allowed)) throw new Error("site");
    const tab = await chrome.tabs.create({url:op.url,active:false});
    l.driven.add(tab.id);
    mark(l);
    const wait = loading(tab.id);
    if ((await chrome.tabs.get(tab.id).catch(() => null))?.status === "complete") wait.finish();
    await wait.done;
    return landed(tab.id);
}
async function inTab(l, op, message) {
    const tab = await chrome.tabs.get(op.tab).catch(() => null);
    const sites = [op.host].concat(op.op === "navigate" ? [siteOf(op.url)] : []);
    if (!tab || siteOf(tab.url || "") !== op.host || sites.some((s) => !s || blocked(s, message.blocked, message.allowed))) {
        throw new Error("site");
    }
    const wait = op.op === "navigate" ? loading(tab.id) : null;
    let frame;
    try {
        [frame] = await chrome.scripting.executeScript({target:{tabId:tab.id},func:onPage,args:[op,op.host]});
    } catch (e) {
        wait?.finish();
        throw e;
    }
    // Chrome reports null when the injected function throws.
    const changes = ["click", "navigate", "upload"].includes(op.op);
    if (!(changes ? frame?.result === true : typeof frame?.result === "string")) {
        wait?.finish();
        throw new Error(op.op === "upload" ? "file" : "element");
    }
    l.driven.add(tab.id);
    mark(l);
    if (!wait) return frame.result;
    await wait.done;
    return landed(tab.id);
}
// A part of an upload's bytes, kept until its action comes. Anything out of order is dropped.
function take(l, m) {
    if (![m.id, m.part, m.parts].every(Number.isSafeInteger) || m.parts < 1 || m.parts > PARTS_MOST ||
        m.part < 0 || m.part >= m.parts || typeof m.data !== "string") return;
    let file = l.files.get(m.id);
    if (!file) {
        l.files.clear();
        file = {parts:new Array(m.parts),size:0};
        l.files.set(m.id, file);
    }
    file.size += m.data.length;
    if (file.parts.length !== m.parts || file.parts[m.part] !== undefined || file.size > UPLOAD_BASE64_MOST) {
        l.files.delete(m.id);
        return;
    }
    file.parts[m.part] = m.data;
}
// Download `id` deleted from disk and from Chrome's list: whether the file was deleted.
async function discard(id) {
    let removed = true;
    try { await chrome.downloads.removeFile(id); } catch { removed = false; }
    await chrome.downloads.erase({id}).catch(() => {});
    return removed;
}
// The next download Chrome starts, within DOWNLOAD_START_MS; null if none.
function nextDownload() {
    let listener, timer;
    const created = new Promise((resolve) => {
        listener = (item) => resolve(item.id);
        timer = setTimeout(() => resolve(null), DOWNLOAD_START_MS);
        chrome.downloads.onCreated.addListener(listener);
    });
    return created.finally(() => { clearTimeout(timer); chrome.downloads.onCreated.removeListener(listener); });
}
// Download `id` once it's no longer in progress, or after DOWNLOAD_WAIT_MS.
function finished(id) {
    return new Promise((resolve) => {
        let timer;
        const done = () => {
            clearTimeout(timer);
            chrome.downloads.onChanged.removeListener(listener);
            chrome.downloads.search({id}).then(([item]) => resolve(item || null), () => resolve(null));
        };
        const listener = (delta) => { if (delta.id === id && delta.state && delta.state.current !== "in_progress") done(); };
        timer = setTimeout(done, DOWNLOAD_WAIT_MS);
        chrome.downloads.onChanged.addListener(listener);
        chrome.downloads.search({id}).then(([item]) => { if (!item || item.state !== "in_progress") done(); }, done);
    });
}
// The file a click on an approved page, or an address on its site, downloads: where Chrome saved
// it, for the host to read before it's deleted ("collected").
async function downloadIn(l, op, message, seq) {
    const tab = await chrome.tabs.get(op.tab).catch(() => null);
    if (!tab || siteOf(tab.url || "") !== op.host || blocked(op.host, message.blocked, message.allowed)) throw new Error("site");
    let id;
    if (op.url) {
        if (siteOf(op.url) !== op.host) throw new Error("site");
        id = await chrome.downloads.download({url:op.url,conflictAction:"uniquify"}).catch(() => null);
    } else {
        const started = nextDownload();
        let frame;
        try {
            [frame] = await chrome.scripting.executeScript({target:{tabId:tab.id},func:onPage,args:[op,op.host]});
        } catch { frame = null; }
        if (frame?.result !== true) throw new Error("element");
        id = await started;
    }
    if (!Number.isSafeInteger(id)) throw new Error("download");
    l.driven.add(tab.id);
    mark(l);
    const item = await finished(id);
    if (!item || item.state !== "complete" || !item.filename) {
        await chrome.downloads.cancel(id).catch(() => {});
        await discard(id);
        throw new Error("download");
    }
    if (item.fileSize > DOWNLOAD_MOST) {
        await discard(id);
        throw new Error("too_large");
    }
    l.downloads.set(seq, id);
    return {path:item.filename,name:item.filename.split(/[\\/]/).pop(),mime:item.mime || ""};
}
async function act(l, message) {
    if (l.paused) return {ok:false,reason:"paused"};
    const op = message.op;
    if (!Number.isSafeInteger(message.id) || !l.chat || typeof op !== "object" || op === null) return {ok:false,reason:"invalid"};
    if (l.busy) return {ok:false,reason:"busy"};
    if (!(await chrome.permissions.contains(ACCESS))) return {ok:false,reason:"access"};
    const generation = l.generation;
    l.busy = true;
    try {
        let result;
        if (op.op === "list_tabs") result = await tabsOf(message);
        else if (op.op === "open_tab") result = await openTab(l, op, message);
        else if (op.op === "download") result = await downloadIn(l, op, message, message.id);
        else if (op.op === "upload") {
            const file = l.files.get(message.id);
            l.files.delete(message.id);
            if (!file || file.parts.some((part) => part === undefined)) return {ok:false,reason:"file"};
            result = await inTab(l, {...op,data:file.parts.join("")}, message);
        } else result = await inTab(l, op, message);
        if (link !== l || l.paused || l.generation !== generation) return {ok:false,reason:"paused"};
        return {ok:true,result};
    } catch (e) {
        const reason = ["site", "element", "file", "download", "too_large"].includes(e?.message) ? e.message : "failed";
        return {ok:false,reason};
    } finally { l.busy = false; }
}
// What the popup says when the connection ended, by the host's reason.
const ENDED = {
    "not-running": "MailCraft isn't running. Open MailCraft and choose Connect again.",
    denied: "MailCraft declined the connection.",
    expired: "No one allowed the connection in MailCraft within two minutes. Choose Connect to ask again.",
    replaced: "A newer Connect replaced this request.",
    disconnected: "Chrome disconnected from MailCraft.",
};
async function connect() {
    if (link?.chat || connecting) return;
    // A second Connect while MailCraft hasn't answered asks again, in place of the first.
    if (link) revoke(link,"");
    connecting = true;
    try {
        if (!(await chrome.permissions.contains(ACCESS))) {
            lastError = "MailCraft needs access to your HTTPS sites. Choose Connect and allow it.";
            return;
        }
        const port = chrome.runtime.connectNative(HOST);
        const l = {port,paused:false,generation:0,busy:false,driven:new Set(),asked:false,files:new Map(),downloads:new Map()};
        link = l;
        lastError = "";
        port.onDisconnect.addListener(() => {
            const failed = chrome.runtime.lastError;
            revoke(l,failed ? "The MailCraft native host disconnected. Check its registration." : "Chrome disconnected from MailCraft.");
        });
        port.onMessage.addListener(async (m) => {
            if (link !== l) return;
            if (m.type === "asked") l.asked = true;
            else if (m.type === "attached") {
                // Also when MailCraft moves the connection to another chat.
                l.chat = m.chat;
                mark(l);
            } else if (m.type === "action") {
                const reply = await act(l,m);
                if (link === l) port.postMessage({type:"reply",id:m.id,...reply});
                return;
            } else if (m.type === "file") {
                take(l,m);
                return;
            } else if (m.type === "collected") {
                // The host read the file it downloaded: deleted now, whatever MailCraft took.
                const id = l.downloads.get(m.id);
                l.downloads.delete(m.id);
                const ok = Number.isSafeInteger(id) && await discard(id);
                if (link === l) port.postMessage({type:"removed",id:m.id,ok});
                return;
            } else if (m.type === "disconnected") {
                revoke(l,ENDED[m.reason] || "Chrome disconnected from MailCraft.");
            }
            notify();
        });
        port.postMessage({type:"connect"});
    } catch {
        lastError = "Chrome could not reach MailCraft. Check that its native host is registered.";
    } finally { connecting = false; }
}

chrome.runtime.onMessage.addListener((message,sender,reply) => {
    if (sender.id !== chrome.runtime.id || sender.url !== chrome.runtime.getURL("popup.html")) return false;
    (async () => {
        if (message.command === "connect") await connect();
        if (message.command === "disconnect") revoke(link,"Chrome disconnected from MailCraft.");
        if (message.command === "pause" && link?.chat) {
            link.generation++;
            link.paused = !link.paused;
            mark(link);
        }
        reply(status());
    })();
    return true;
});
chrome.tabs.onRemoved.addListener((id) => { link?.driven.delete(id); });
chrome.permissions.onRemoved.addListener(() => {
    chrome.permissions.contains(ACCESS).then((granted) => {
        if (!granted) revoke(link,"Access to your HTTPS sites was removed, so Chrome disconnected from MailCraft.");
    });
});
