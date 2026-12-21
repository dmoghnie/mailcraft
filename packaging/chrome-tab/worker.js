// One connection to MailCraft for this browser profile: Connect asks MailCraft, and the person
// allows it in one chat there. It stays in memory: losing either side of the native port ends
// it. MailCraft asks the person before each new site (host); every action names the site it was
// approved for, and is refused when the tab is no longer on it. Chrome loads the other scripts
// here; Firefox and Safari list them before this one in their manifests.
if (typeof importScripts === "function" && !globalThis.ext) importScripts("api.js", "tabs.js", "files.js");
const ACCESS = {origins:["https://*/*"]};
const HOST = "org.mailcraft.chrome_tab";
// Why the page refused, as the host knows them: never an exception's text, which may quote it.
const REASONS = ["site", "element", "file", "download", "too_large", "stale", "absent", "hidden", "covered", "disabled", "not_field",
    "not_select", "selector", "unsupported", "forms_off", "timeout"];
// The operations that only read or wait: asking one again changes nothing, so one that hasn't
// answered within its time is given up here ("timeout"), the connection free for MailCraft to
// ask it once more. One that acts (a click, typing, a key, a form, going to a page, a file) is
// never given up, so never done twice: the connection stays busy until the page answers.
const REPEATABLE = ["list_tabs", "read_title", "read_url", "read_text", "snapshot", "wait"];
// How long a read may take, and how much longer than its own time a wait: each under what
// MailCraft waits for the answer (20 s, and a wait's time and 8 s), so this is said first.
const READ_ANSWER_MS = 15000;
const WAIT_ANSWER_SLACK_MS = 4000;
let link;
let lastError = "";
let connecting = false;

function notify() {
    ext.runtime.sendMessage({changed:true}).catch(() => {});
}
function badge(tab, text, title) {
    ext.action.setBadgeText({tabId:tab,text}).catch(() => {});
    ext.action.setTitle({tabId:tab,title}).catch(() => {});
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
function answerWithin(op) {
    if (!REPEATABLE.includes(op.op)) return 0;
    return op.op === "wait" ? Math.min(Math.max(Number(op.timeout_ms) || 0, 0), WAIT_MOST_MS) + WAIT_ANSWER_SLACK_MS : READ_ANSWER_MS;
}
// What `work` gives, or the error "timeout" once `ms` passed: what it gives after is let go.
function within(work, ms) {
    let timer;
    const late = new Promise((_, reject) => { timer = setTimeout(() => reject(new Error("timeout")), ms); });
    work.catch(() => {});
    return Promise.race([work, late]).finally(() => clearTimeout(timer));
}
// Operation `op` of MailCraft's message `message`, done: what it gives.
async function perform(l, op, message) {
    if (op.op === "list_tabs") return tabsOf(message);
    if (op.op === "open_tab") return openTab(l, op, message);
    if (op.op === "download") return downloadIn(l, op, message, message.id);
    if (op.op !== "upload") return inTab(l, op, message);
    const file = l.files.get(message.id);
    l.files.delete(message.id);
    if (!file || file.parts.some((part) => part === undefined)) throw new Error("file");
    return inTab(l, {...op,data:file.parts.join("")}, message);
}
async function act(l, message) {
    if (l.paused) return {ok:false,reason:"paused"};
    const op = message.op;
    if (!Number.isSafeInteger(message.id) || !l.chat || typeof op !== "object" || op === null) return {ok:false,reason:"invalid"};
    if (l.busy) return {ok:false,reason:"busy"};
    if (!(await ext.permissions.contains(ACCESS))) return {ok:false,reason:"access"};
    const generation = l.generation;
    l.busy = true;
    try {
        const work = perform(l, op, message);
        const limit = answerWithin(op);
        const result = limit ? await within(work, limit) : await work;
        if (link !== l || l.paused || l.generation !== generation) return {ok:false,reason:"paused"};
        return {ok:true,result};
    } catch (e) {
        const reason = REASONS.includes(e?.message) ? e.message : "failed";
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
        if (!(await ext.permissions.contains(ACCESS))) {
            lastError = "MailCraft needs access to your HTTPS sites. Choose Connect and allow it.";
            return;
        }
        const port = ext.runtime.connectNative(HOST);
        const l = {port,paused:false,generation:0,busy:false,driven:new Set(),asked:false,files:new Map(),downloads:new Map(),lastUrl:new Map()};
        link = l;
        lastError = "";
        port.onDisconnect.addListener(() => {
            const failed = ext.runtime.lastError;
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

ext.runtime.onMessage.addListener((message,sender,reply) => {
    if (sender.id !== ext.runtime.id || sender.url !== ext.runtime.getURL("popup.html")) return false;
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
ext.tabs.onRemoved.addListener((id) => { link?.driven.delete(id); });
ext.permissions.onRemoved.addListener(() => {
    ext.permissions.contains(ACCESS).then((granted) => {
        if (!granted) revoke(link,"Access to your HTTPS sites was removed, so Chrome disconnected from MailCraft.");
    });
});
