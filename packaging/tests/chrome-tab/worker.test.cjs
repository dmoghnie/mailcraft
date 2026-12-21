// The extension's worker (worker.js, tabs.js, files.js through api.js) with a fake `chrome` and
// the page code run on a small DOM (dom.cjs): an action's answer carries its effects (new
// tabs, a download started, the map's delta); several matches, and what covers an element,
// come back as a result naming them; a refusal comes back as its reason alone; the form policy
// MailCraft sends reaches the page; waits watch the tab's address; a read the page doesn't
// answer is given up in time and can be asked again, a click never.
// Run: node --test packaging/tests/chrome-tab/
"use strict";
const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {join} = require("node:path");
const {test} = require("node:test");
const vm = require("node:vm");
const {page} = require("./dom.cjs");

const DIR = join(__dirname, "../../chrome-tab");
const TAB = 7;
const SITE = "mail.example";
const event = () => {
    const listeners = [];
    return {listeners, addListener:(f) => listeners.push(f), removeListener:(f) => listeners.splice(listeners.indexOf(f) >>> 0, 1)};
};

// The worker over a fake Chrome whose tab TAB shows `built`'s page. `timers.setTimeout`: the
// worker's clock, for a test that can't wait out its real times.
function extension(built, timers = {}) {
    const tabs = [{id:TAB, url:built.doc.location.href, title:"Inbox", status:"complete"}];
    const pageContext = vm.createContext({...built.win, console});
    const chrome = {
        runtime:{onMessage:event(), sendMessage:async () => {}, id:"x", getURL:(p) => p},
        tabs:{
            get:async (id) => {
                const tab = tabs.find((t) => t.id === id);
                if (!tab) throw new Error("no tab");
                return {...tab};
            },
            query:async () => tabs.map((t) => ({...t})),
            onUpdated:event(), onRemoved:event(),
            update:async () => {},
        },
        scripting:{
            executeScript:async ({files, func, args}) => {
                if (files) {
                    for (const file of files) vm.runInContext(readFileSync(join(DIR, file), "utf8"), pageContext, {filename:file});
                    return [{}];
                }
                // As the browser does: the function's source run in the page's world, its result copied.
                const result = await vm.runInContext("(" + func.toString() + ")", pageContext)(...args);
                return [{result:JSON.parse(JSON.stringify(result))}];
            },
        },
        downloads:{onCreated:event(), onChanged:event()},
        permissions:{contains:async () => true, onRemoved:event()},
        action:{setBadgeText:async () => {}, setTitle:async () => {}},
    };
    const context = vm.createContext({chrome, console, URL, setTimeout:timers.setTimeout || setTimeout, clearTimeout, setInterval, clearInterval});
    for (const file of ["api.js", "tabs.js", "files.js", "worker.js"]) vm.runInContext(readFileSync(join(DIR, file), "utf8"), context, {filename:file});
    context.held = {paused:false, chat:"c", busy:false, generation:0, driven:new Set(), files:new Map(), downloads:new Map(), lastUrl:new Map()};
    vm.runInContext("link = held", context);
    let id = 0;
    const act = async (op, forms) =>
        JSON.parse(JSON.stringify(await context.act(context.held, {id:++id, op:{tab:TAB, host:SITE, ...op}, blocked:["blocked.example"], allowed:null, forms})));
    return {act, tabs, chrome};
}

function mailbox() {
    return page("https://" + SITE + "/#inbox", (h) => [
        h("div", {class:"toolbar", style:"display:flex"}, h("div", {class:"btn", style:"cursor:pointer"}, "Archive")),
        h("div", {class:"list"}, ["Zoe: invoice", "Zoe: notes", "Sam: rushes"].map((text) => h("div", {class:"row"}, text))),
        h("button", {style:"display:none"}, "Hidden"),
    ]);
}

test("a click by ref answers with what it changed: the map's delta, a new tab, a download", async () => {
    const built = mailbox();
    const chrome = extension(built);
    const map = await chrome.act({op:"snapshot"});
    assert.equal(map.ok, true);
    const row = map.result.items.find((i) => i.name === "Sam: rushes");
    built.doc.querySelectorAll("div.row")[2].addEventListener("click", () => {
        built.doc.querySelector("div.toolbar").append(built.h("button", {}, "Reply"));
        chrome.tabs.push({id:9, url:"https://blocked.example/x", title:"", status:"complete"});
        chrome.tabs.push({id:10, url:"https://files.example/y", title:"", status:"complete"});
        for (const f of chrome.chrome.downloads.onCreated.listeners) f({id:1});
    });
    const clicked = await chrome.act({op:"click", target:{ref:row.ref}});
    assert.equal(clicked.ok, true, JSON.stringify(clicked));
    const r = clicked.result;
    assert.deepEqual([r.done, r.ref, r.tab, r.host], ["click", row.ref, TAB, SITE]);
    assert.equal(r.url, undefined, "the address didn't change");
    assert.deepEqual(r.tabs, [{tab:9, host:null}, {tab:10, host:"files.example"}], "a blocked site's tab isn't named");
    assert.equal(r.download, true);
    assert.deepEqual(r.map.added.map((i) => i.name), ["Reply"]);
});

test("several matches come back named, with refs; a refusal comes back as its reason alone", async () => {
    const built = mailbox();
    const chrome = extension(built);
    const several = await chrome.act({op:"click", target:{text:"Zoe"}});
    assert.equal(several.ok, true);
    assert.equal(several.result.refused, "several");
    assert.deepEqual(several.result.matches.map((m) => m.name), ["Zoe: invoice", "Zoe: notes"]);
    assert.deepEqual(await chrome.act({op:"click", target:{text:"Hidden"}}), {ok:false, reason:"absent"});
    assert.deepEqual(await chrome.act({op:"click", target:{selector:"button"}}), {ok:false, reason:"hidden"});
    assert.deepEqual(await chrome.act({op:"click", target:{ref:"e40"}}), {ok:false, reason:"stale"});
    chrome.tabs[0].url = "https://elsewhere.example/";
    assert.deepEqual(await chrome.act({op:"snapshot"}), {ok:false, reason:"site"}, "the tab moved on: nothing is read");
});

test("a wait for the address watches the tab, and one for text watches the page", async () => {
    const built = mailbox();
    const chrome = extension(built);
    setTimeout(() => {
        chrome.tabs[0].url = "https://" + SITE + "/#sent";
        for (const f of chrome.chrome.tabs.onUpdated.listeners) f(TAB, {url:chrome.tabs[0].url}, {...chrome.tabs[0]});
    }, 50);
    const url = await chrome.act({op:"wait", until:{for:"url_changes"}, timeout_ms:2000});
    assert.equal(url.result.met, true, JSON.stringify(url));
    assert.equal(url.result.url, "https://" + SITE + "/#sent");
    const timedOut = await chrome.act({op:"wait", until:{for:"url_contains", text:"drafts"}, timeout_ms:100});
    assert.equal(timedOut.result.met, false);
    setTimeout(() => built.doc.querySelector("div.toolbar").remove(), 50);
    const gone = await chrome.act({op:"wait", until:{for:"gone", text:"Archive"}, timeout_ms:2000});
    assert.equal(gone.result.met, true);
});

test("the form policy reaches the page: allowed it submits, asked it names the button, off it says so", async () => {
    const built = page("https://" + SITE + "/doc", (h) => [h("form", {action:"/export"}, h("button", {type:"submit"}, "Download PDF"))]);
    const chrome = extension(built);
    const click = {op:"click", target:{text:"Download PDF"}};
    assert.deepEqual(await chrome.act(click), {ok:false, reason:"forms_off"}, "none sent: off");
    assert.deepEqual(await chrome.act(click, {submit:"off"}), {ok:false, reason:"forms_off"});
    const asked = await chrome.act(click, {submit:"ask", sites:[SITE]});
    assert.deepEqual(asked, {ok:true, result:{refused:"form", site:SITE, button:"Download PDF", ask:true}});
    const download = await chrome.act({op:"download", selector:"button"}, {submit:"ask"});
    assert.deepEqual(download, {ok:true, result:{refused:"form", site:SITE, button:"Download PDF", ask:true}}, "a download's too");
    assert.deepEqual(built.doc.submitted, []);
    const done = await chrome.act(click, {submit:"allow", sites:[SITE]});
    assert.equal(done.ok, true, JSON.stringify(done));
    assert.equal(built.doc.submitted.length, 1);
});

test("what covers an element comes back as a result naming it, with its close button's ref", async () => {
    const built = page("https://" + SITE + "/#inbox", (h) => [
        h("div", {class:"list"}, ["Zoe: invoice", "Zoe: notes", "Sam: rushes"].map((text) => h("div", {class:"row"}, text))),
        h("div", {role:"dialog", "aria-label":"Session expired", style:"position:fixed"}, h("button", {}, "Dismiss")),
    ]);
    const chrome = extension(built);
    const map = await chrome.act({op:"snapshot"});
    const row = map.result.items.find((i) => i.name === "Sam: rushes");
    const dismiss = map.result.items.find((i) => i.name === "Dismiss");
    const stopped = await chrome.act({op:"click", target:{ref:row.ref}});
    assert.equal(stopped.ok, true, JSON.stringify(stopped));
    assert.equal(stopped.result.refused, "covered");
    assert.deepEqual([stopped.result.by.role, stopped.result.by.name, stopped.result.by.close], ["dialog", "Session expired", dismiss.ref]);
    assert.match(stopped.result.by.ref, /^e\d+$/);
    assert.deepEqual(Object.keys(stopped.result), ["refused", "by"], "nothing was done, so nothing changed to say");
});

// The page not answering: every call into it hangs while `hung.on`.
function hanging(chrome) {
    const hung = {on:false, calls:0};
    const real = chrome.chrome.scripting.executeScript;
    chrome.chrome.scripting.executeScript = (details) => {
        if (!hung.on) return real(details);
        hung.calls++;
        return new Promise(() => {});
    };
    return hung;
}
const soon = (ms) => new Promise((resolve) => setTimeout(() => resolve("still waiting"), ms));

test("a read the page doesn't answer is given up in time, and asked again it answers", async () => {
    const built = mailbox();
    // The worker's 15 seconds for a read pass in 30 ms here; its shorter times run as they are.
    const chrome = extension(built, {setTimeout:(f, ms) => setTimeout(f, ms >= 15000 ? 30 : ms)});
    const hung = hanging(chrome);
    hung.on = true;
    for (const op of [{op:"snapshot"}, {op:"read_title"}, {op:"read_text", selector:"div.list"}]) {
        assert.deepEqual(await chrome.act(op), {ok:false, reason:"timeout"}, op.op);
    }
    hung.on = false;
    const again = await chrome.act({op:"snapshot"});
    assert.equal(again.ok, true, "the connection isn't left busy: " + JSON.stringify(again));
    assert.ok(again.result.items.some((i) => i.name === "Sam: rushes"));
});

test("a click the page doesn't answer is never given up, so never asked twice", async () => {
    const built = mailbox();
    const chrome = extension(built, {setTimeout:(f, ms) => setTimeout(f, ms >= 15000 ? 30 : ms)});
    const map = await chrome.act({op:"snapshot"});
    const row = map.result.items.find((i) => i.name === "Sam: rushes");
    let clicks = 0;
    built.doc.querySelectorAll("div.row")[2].addEventListener("click", () => { clicks++; });
    const hung = hanging(chrome);
    hung.on = true;
    const click = chrome.act({op:"click", target:{ref:row.ref}});
    assert.equal(await Promise.race([click, soon(200)]), "still waiting", "no timeout of its own");
    assert.deepEqual(await chrome.act({op:"snapshot"}), {ok:false, reason:"busy"}, "nothing else runs until it answers");
    assert.equal(clicks, 0);
    for (const op of ["type", "select", "key", "navigate", "download", "upload", "open_tab"]) {
        hung.on = false;
        const ext = extension(mailbox(), {setTimeout:(f, ms) => setTimeout(f, ms >= 15000 ? 30 : ms)});
        const stuck = hanging(ext);
        stuck.on = true;
        ext.chrome.tabs.update = () => new Promise(() => {});
        ext.chrome.tabs.create = () => new Promise(() => {});
        const acting = ext.act({op, target:{text:"Archive"}, text:"x", option:"x", key:"Enter", url:"https://" + SITE + "/next", selector:"div.btn"});
        // The fake has no file to move: those two end at once, for that reason.
        const got = await Promise.race([acting, soon(120)]);
        assert.ok(got === "still waiting" || ["file", "failed"].includes(got.reason) && ["download", "upload"].includes(op), op + " is never given up: " + JSON.stringify(got));
    }
});
