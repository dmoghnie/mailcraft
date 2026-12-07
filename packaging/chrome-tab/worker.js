// The grant stays in memory. Losing either side of the native port ends it.
let grant;
let lastError = "";
let offering = false;

function notify() {
    chrome.runtime.sendMessage({changed:true}).catch(() => {});
}
function badge(tab, text, title) {
    chrome.action.setBadgeText({tabId:tab,text}).catch(() => {});
    chrome.action.setTitle({tabId:tab,title}).catch(() => {});
}
function revoke(g, reason) {
    if (!g || grant !== g) return;
    grant = undefined;
    lastError = reason;
    badge(g.tab, "", "MailCraft tab sharing");
    g.port.disconnect();
    notify();
}
function status() {
    return {active:!!grant,attached:!!grant?.chat,paused:!!grant?.paused,
        chat:grant?.chat,origin:grant?.origin,code:grant?.code,error:lastError};
}
function blocked(host, deny, allow) {
    if (!Array.isArray(deny) || !(allow === null || Array.isArray(allow))) return true;
    const name = host.toLowerCase();
    return deny.some((domain) => typeof domain !== "string" || name === domain.toLowerCase() || name.endsWith("." + domain.toLowerCase())) ||
        (allow !== null && !allow.some((domain) => typeof domain === "string" && name === domain.toLowerCase()));
}

// Runs in Chrome's isolated world on the pinned top-level document. Page data is returned
// only after Chrome confirms that document and the native connection still own this action.
function onPage(action, origin) {
    if (location.origin !== origin) throw new Error("origin changed");
    function visible(selector) {
        const matches = document.querySelectorAll(selector);
        const node = matches.length === 1 ? matches[0] : null;
        if (!(node instanceof HTMLElement) || !node.getClientRects().length ||
            !node.checkVisibility({opacityProperty:true,visibilityProperty:true})) throw new Error("element unavailable");
        return node;
    }
    switch (action.action) {
        case "read_title": return document.title.slice(0, 4096);
        case "read_url": return location.href.slice(0, 8192);
        case "read_text": {
            const node = visible(action.selector);
            return node.innerText.slice(0, 16384);
        }
        case "click": {
            const node = visible(action.selector);
            if (node.matches(":disabled") ||
                node.closest("input[type=password],input[type=file]")) throw new Error("element unavailable");
            // A default form submission or a label activation can send entered data or
            // open a file picker. Leave those controls for the person using Chrome.
            const label = node.closest("label");
            const control = label?.control || node.closest("input,button");
            if (control && ((control.form && ["submit", "image", "reset"].includes(control.type)) ||
                ["password", "file"].includes(control.type))) throw new Error("element unavailable");
            const anchor = node.closest("a[href]");
            const target = anchor?.target || document.querySelector("base[target]")?.target;
            if (anchor && (new URL(anchor.href).origin !== origin || (target && target !== "_self") || anchor.hasAttribute("download") ||
                anchor.hasAttribute("ping"))) {
                throw new Error("link outside this tab");
            }
            node.click(); return true;
        }
        case "navigate": {
            const url = new URL(action.url);
            if (url.protocol !== "https:" || url.origin !== origin || url.username || url.password) throw new Error("destination outside grant");
            // Navigation releases this document. The new document needs its own share.
            location.assign(url.href);
            return true;
        }
        default: throw new Error("unsupported action");
    }
}
async function act(g, message) {
    if (g.paused) return {ok:false,reason:"paused"};
    if (!Number.isSafeInteger(message.id) || !g.chat || g.busy ||
        blocked(new URL(g.origin).hostname, message.blocked, message.allowed)) {
        return {ok:false,error:"The tab is paused, busy or outside the permitted sites."};
    }
    const generation = g.generation;
    g.busy = true;
    try {
        const [result] = await chrome.scripting.executeScript({target:{tabId:g.tab,documentIds:[g.document]},
            func:onPage,args:[message.action,g.origin]});
        // Chrome may report null when the injected function throws.
        const changed = message.action.action === "click" || message.action.action === "navigate";
        const valid = changed ? result?.result === true : typeof result?.result === "string";
        if (grant !== g || g.paused || g.generation !== generation || result?.documentId !== g.document || !valid) {
            throw new Error("grant changed");
        }
        return {ok:true,result:result.result};
    } catch {
        return {ok:false,error:"Chrome could not perform this action on the shared document."};
    } finally { g.busy = false; }
}
async function share() {
    if (grant || offering) return;
    offering = true;
    try {
        const [tab] = await chrome.tabs.query({active:true,lastFocusedWindow:true});
        const [frame] = await chrome.scripting.executeScript({target:{tabId:tab.id},func:() => location.origin});
        const url = new URL(frame.result);
        if (url.protocol !== "https:" || !frame.documentId) throw new Error("Open a normal HTTPS page and choose Share this tab.");
        const port = chrome.runtime.connectNative("org.mailcraft.chrome_tab");
        const g = {port,tab:tab.id,document:frame.documentId,origin:url.origin,paused:false,generation:0};
        grant = g;
        lastError = "";
        badge(g.tab,"…","MailCraft is waiting for a chat");
        port.onDisconnect.addListener(() => {
            const failed = chrome.runtime.lastError;
            revoke(g,failed ? "The MailCraft native host disconnected. Check its registration." : "The tab disconnected.");
        });
        port.onMessage.addListener(async (m) => {
            if (grant !== g) return;
            if (m.type === "offered") g.code = m.code;
            else if (m.type === "attached") {
                g.code = "";
                g.chat = m.chat;
                badge(g.tab,"ON","MailCraft controls this tab for chat " + g.chat);
            } else if (m.type === "action") {
                const reply = await act(g,m);
                if (grant === g) port.postMessage({type:"reply",id:m.id,...reply});
                return;
            } else if (m.type === "disconnected") revoke(g,"The tab disconnected.");
            notify();
        });
        port.postMessage({type:"offer",tab:g.tab,origin:g.origin});
    } catch {
        lastError = "Open an HTTPS page and invoke the MailCraft extension on that tab.";
    } finally { offering = false; }
}

chrome.runtime.onMessage.addListener((message,sender,reply) => {
    if (sender.id !== chrome.runtime.id || sender.url !== chrome.runtime.getURL("popup.html")) return false;
    (async () => {
        if (message.command === "share") await share();
        if (message.command === "disconnect") revoke(grant,"The tab disconnected.");
        if (message.command === "pause" && grant?.chat) {
            grant.generation++;
            grant.paused = !grant.paused;
            badge(grant.tab,grant.paused ? "YOU" : "ON",grant.paused ? "You control this tab" : "MailCraft controls this tab for chat " + grant.chat);
        }
        reply(status());
    })();
    return true;
});
chrome.tabs.onRemoved.addListener((id) => { if (grant?.tab === id) revoke(grant,"The shared tab closed."); });
chrome.tabs.onReplaced.addListener((_,id) => { if (grant?.tab === id) revoke(grant,"The shared tab was replaced."); });
chrome.tabs.onUpdated.addListener((id,change) => {
    if (grant?.tab === id && (change.status === "loading" || change.url)) revoke(grant,"The page changed. Share the new page to continue.");
});
