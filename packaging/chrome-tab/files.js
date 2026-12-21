// Files between a MailCraft chat and the browser: an upload's bytes, arriving from the host in
// parts, kept until its action comes; a download a click or an address on an approved page
// starts, handed to the host to read, then deleted. Safari has no downloads API: there
// `ext.downloads` is missing, and a download is refused.

// Files: at most 25 MB downloaded into a chat and 20 MB uploaded from one (MailCraft's limits),
// an upload arriving in parts (the browser's messages from the host carry at most 1 MB each).
const DOWNLOAD_MOST = 25 * 1024 * 1024;
const UPLOAD_BASE64_MOST = Math.ceil(20 * 1024 * 1024 / 3) * 4;
const PARTS_MOST = 64;
const DOWNLOAD_START_MS = 15000;
const DOWNLOAD_WAIT_MS = 120000;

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
// Download `id` deleted from disk and from the browser's list: whether the file was deleted.
async function discard(id) {
    let removed = true;
    try { await ext.downloads.removeFile(id); } catch { removed = false; }
    await ext.downloads.erase({id}).catch(() => {});
    return removed;
}
// Counts the downloads the browser starts until `stop`: what an action started, to say so.
function downloadsStarted() {
    let count = 0;
    const listener = () => { count++; };
    ext.downloads?.onCreated.addListener(listener);
    return {count:() => count, stop:() => ext.downloads?.onCreated.removeListener(listener)};
}
// The next download the browser starts, within DOWNLOAD_START_MS; null if none, or once
// `stop` says none will come.
function nextDownload() {
    let listener, timer, stop;
    const created = new Promise((resolve) => {
        listener = (item) => resolve(item.id);
        stop = () => resolve(null);
        timer = setTimeout(stop, DOWNLOAD_START_MS);
        ext.downloads.onCreated.addListener(listener);
    });
    const id = created.finally(() => { clearTimeout(timer); ext.downloads.onCreated.removeListener(listener); });
    return {id, stop};
}
// Download `id` once it's no longer in progress, or after DOWNLOAD_WAIT_MS.
function finished(id) {
    return new Promise((resolve) => {
        let timer;
        const done = () => {
            clearTimeout(timer);
            ext.downloads.onChanged.removeListener(listener);
            ext.downloads.search({id}).then(([item]) => resolve(item || null), () => resolve(null));
        };
        const listener = (delta) => { if (delta.id === id && delta.state && delta.state.current !== "in_progress") done(); };
        timer = setTimeout(done, DOWNLOAD_WAIT_MS);
        ext.downloads.onChanged.addListener(listener);
        ext.downloads.search({id}).then(([item]) => { if (!item || item.state !== "in_progress") done(); }, done);
    });
}
// The file a click on an approved page, or an address on its site, downloads: where the browser
// saved it, for the host to read before it's deleted ("collected").
async function downloadIn(l, op, message, seq) {
    if (!ext.downloads) throw new Error("download");
    const tab = await ext.tabs.get(op.tab).catch(() => null);
    if (!tab || siteOf(tab.url || "") !== op.host || blocked(op.host, message.blocked, message.allowed)) throw new Error("site");
    let id;
    if (op.url) {
        if (siteOf(op.url) !== op.host) throw new Error("site");
        id = await ext.downloads.download({url:op.url,conflictAction:"uniquify"}).catch(() => null);
    } else {
        const started = nextDownload();
        const page = await pageRun(tab.id, op, op.host, message.forms).catch(() => null);
        // A form's submit button the policy asks about (or whose form sends to a site not
        // approved) is named for MailCraft to ask; nothing was clicked.
        if (page?.ok !== true) started.stop();
        if (page?.why === "form") return formAsked(page);
        if (page?.ok !== true) throw new Error(page?.why === "forms_off" ? "forms_off" : "element");
        id = await started.id;
    }
    if (!Number.isSafeInteger(id)) throw new Error("download");
    l.driven.add(tab.id);
    mark(l);
    const item = await finished(id);
    if (!item || item.state !== "complete" || !item.filename) {
        await ext.downloads.cancel(id).catch(() => {});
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
