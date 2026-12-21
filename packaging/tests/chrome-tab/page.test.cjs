// The extension's page code (page-map.js, page-act.js, page-run.js) on a small DOM (dom.cjs):
// a mail list of plain divs with click handlers and no links or ids gets refs; acting by ref,
// text and role or selector; what's ambiguous, absent, hidden, stale or covered says so; a
// stale ref is found again by its role and name when one element has them; what covers an
// element is named, with its close button; the guards hold; a form is submitted only as the policy sent says; a "PLEASE WAIT" overlay is
// waited out; an action's effects come back as a delta.
// Run: node --test packaging/tests/chrome-tab/
"use strict";
const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {join} = require("node:path");
const {test} = require("node:test");
const vm = require("node:vm");
const {page} = require("./dom.cjs");

const FILES = ["page-map.js", "page-act.js", "page-run.js"];
const SITE = "mail.example";

// The page code injected into `win`'s isolated world, twice, as the worker does before each
// operation: its state stays. What it gives comes back as the browser hands it over, copied;
// `forms` is the form policy MailCraft sent with it (none: none sent).
function inject(win, site = SITE) {
    const context = vm.createContext({...win, console});
    for (let i = 0; i < 2; i++) {
        for (const file of FILES) vm.runInContext(readFileSync(join(__dirname, "../../chrome-tab", file), "utf8"), context, {filename:file});
    }
    return async (op, forms) => JSON.parse(JSON.stringify(await context.mailcraftPage.run(op, site, forms)));
}

const MAIL = [["Zoe", "Invoice 4471", "10:02"], ["Sam", "Rushes for Friday", "09:40"], ["Zoe", "Storyboard notes", "Mon"], ["Ana", "Lunch?", "Sun"]];

// A webmail's list: rows are divs with listeners, no links, no ids, no roles.
function mailbox(extra = () => []) {
    const opened = [];
    const built = page("https://" + SITE + "/#inbox", (h) => [
        h("div", {class:"toolbar", style:"display:flex"},
            h("div", {class:"btn", style:"cursor:pointer"}, "Archive"),
            h("div", {class:"btn", style:"cursor:pointer"}, "Delete"),
            h("div", {class:"btn", style:"cursor:pointer"}, "Inbox")),
        h("h2", {}, "Messages"),
        h("div", {class:"list"}, MAIL.map(([from, subject, date], i) =>
            h("div", {class:"row", style:"display:flex", on:{click:() => opened.push(i)}},
                h("div", {class:"from"}, from), h("div", {class:"subject"}, subject), h("div", {class:"date"}, date)))),
        h("div", {class:"hidden", style:"display:none"}, h("button", {}, "Secret")),
        ...extra(h),
    ]);
    return {...built, opened, run:inject(built.win)};
}

test("a list of plain divs gets refs, one per row, its cells not listed again", async () => {
    const m = mailbox();
    const map = await m.run({op:"snapshot"});
    assert.equal(map.ok, true);
    const said = map.result.items.map((i) => `${i.ref} ${i.role} ${i.name}`);
    assert.deepEqual(said.slice(0, 3), ["e1 clickable Archive", "e2 clickable Delete", "e3 clickable Inbox"]);
    const rows = map.result.items.filter((i) => i.role === "row");
    assert.equal(rows.length, 4, said.join("\n"));
    assert.equal(rows[0].name, "Zoe Invoice 4471 10:02");
    assert.ok(rows.every((r) => /^e\d+$/.test(r.ref)));
    assert.ok(!said.some((s) => s.includes("Secret")), "what isn't visible isn't listed");
    assert.ok(!map.result.items.some((i) => i.role === "heading"), "headings only for reading");
    const reading = await m.run({op:"snapshot", mode:"text"});
    assert.ok(reading.result.items.some((i) => i.role === "heading" && i.name === "Messages" && i.level === 2));
    const again = await m.run({op:"snapshot"});
    assert.deepEqual(again.result.items.map((i) => i.ref), map.result.items.map((i) => i.ref), "the same element keeps its ref");
});

test("a click by ref is a person's pointer sequence at the element's centre", async () => {
    const m = mailbox();
    const map = await m.run({op:"snapshot"});
    const second = map.result.items.filter((i) => i.role === "row")[1];
    const done = await m.run({op:"click", target:{ref:second.ref}});
    assert.deepEqual(done, {ok:true, result:{done:"click", ref:second.ref}});
    assert.deepEqual(m.opened, [1]);
    const types = m.doc.events.map((e) => e.type).filter((t) => t !== "focus");
    assert.deepEqual(types, ["pointerover", "pointerenter", "mouseover", "pointerdown", "mousedown", "pointerup", "mouseup", "click"]);
    const click = m.doc.events.find((e) => e.type === "click").event;
    assert.equal(click.bubbles && click.cancelable && click.button === 0 && click.detail === 1, true);
    assert.ok(click.clientX > 0 && click.clientY > 0, "at its centre");
    assert.ok(m.doc.events.some((e) => e.type === "focus"), "focused as a press focuses");
    assert.ok(m.doc.scrolled.length > 0, "scrolled into view first");
});

test("by text and role, or by selector; what several match lists them with refs", async () => {
    const m = mailbox();
    await m.run({op:"snapshot"});
    const byText = await m.run({op:"click", target:{text:"rushes for friday"}});
    assert.equal(byText.ok, true);
    assert.deepEqual(m.opened, [1]);
    const several = await m.run({op:"click", target:{text:"Zoe"}});
    assert.equal(several.why, "several");
    assert.equal(several.count, 2);
    assert.deepEqual(several.matches.map((x) => x.role), ["row", "row"]);
    assert.ok(several.matches[1].name.includes("Storyboard"));
    const pick = await m.run({op:"click", target:{ref:several.matches[1].ref}});
    assert.equal(pick.ok, true, "a ref a list of matches gave is valid");
    assert.deepEqual(m.opened, [1, 2]);
    assert.equal((await m.run({op:"click", target:{text:"Inbox", role:"clickable"}})).ok, true);
    assert.equal((await m.run({op:"click", target:{text:"Archive", role:"button"}})).why, "absent", "the role must match");
    assert.equal((await m.run({op:"click", target:{text:"Nothing like it"}})).why, "absent");
    assert.equal((await m.run({op:"click", target:{selector:"div.row"}})).why, "several");
    assert.equal((await m.run({op:"click", target:{selector:"div.hidden button"}})).why, "hidden");
    assert.equal((await m.run({op:"click", target:{selector:"div[["}})).why, "selector");
});

test("a ref from before is stale once its element went or the page is another", async () => {
    const m = mailbox();
    const map = await m.run({op:"snapshot"});
    const first = map.result.items.find((i) => i.role === "row");
    m.doc.querySelector("div.row").remove();
    assert.equal((await m.run({op:"click", target:{ref:first.ref}})).why, "stale");
    assert.equal((await m.run({op:"click", target:{ref:"e999"}})).why, "stale");
    const other = mailbox();
    assert.equal((await other.run({op:"click", target:{ref:first.ref}})).why, "stale", "a new document has no refs yet");
});

test("a stale ref is found again by its role and name when exactly one element has them, and says so", async () => {
    const m = mailbox();
    const map = await m.run({op:"snapshot"});
    const rows = map.result.items.filter((i) => i.role === "row");
    const cells = (from, subject, date) => ["from", "subject", "date"].map((k, i) => m.h("div", {class:k}, [from, subject, date][i]));
    const row = (from, subject, date, on) => m.h("div", {class:"row", style:"display:flex", on:{click:on}}, ...cells(from, subject, date));
    // The page makes its list anew, as a webmail does when mail arrives: the same rows, new elements.
    const again = [];
    const list = m.doc.querySelector("div.list");
    for (const old of m.doc.querySelectorAll("div.row")) old.remove();
    MAIL.forEach(([from, subject, date], i) => list.append(row(from, subject, date, () => again.push(i))));
    const clicked = await m.run({op:"click", target:{ref:rows[1].ref}});
    assert.equal(clicked.ok, true, JSON.stringify(clicked));
    assert.deepEqual(again, [1], "the row of that name, as it is now");
    assert.notEqual(clicked.result.ref, rows[1].ref);
    assert.deepEqual(clicked.result.refound, {from:rows[1].ref, to:clicked.result.ref}, "said, with the ref valid now");
    const direct = await m.run({op:"click", target:{ref:clicked.result.ref}});
    assert.equal(direct.ok, true);
    assert.equal(direct.result.refound, undefined, "the new ref is the element's own");
    // A map of one part leaves the others' refs out of it: still the same elements, found silently.
    const part = await m.run({op:"snapshot", within:{selector:"div.toolbar"}});
    assert.equal(part.ok, true);
    const same = await m.run({op:"click", target:{ref:clicked.result.ref}});
    assert.equal(same.ok, true, JSON.stringify(same));
    assert.equal(same.result.refound, undefined, "the same element keeps its ref: nothing to say");
    // Two rows alike: never one of them by guessing.
    list.append(row(...MAIL[2], () => again.push("twin")));
    assert.equal((await m.run({op:"click", target:{ref:rows[2].ref}})).why, "stale");
    // A row that's gone for good, and a ref never given, stay stale.
    m.doc.querySelectorAll("div.row")[3].remove();
    assert.equal((await m.run({op:"click", target:{ref:rows[3].ref}})).why, "stale");
    assert.equal((await m.run({op:"click", target:{ref:"e999"}})).why, "stale");
    assert.deepEqual(again, [1, 1, 1]);
    // A map within a part found again says so too.
    const bar = (await m.run({op:"snapshot"})).result.items.find((i) => i.name === "Archive");
    m.doc.querySelector("div.btn").remove();
    m.doc.querySelector("div.toolbar").append(m.h("div", {class:"btn", style:"cursor:pointer"}, "Archive"));
    const within = await m.run({op:"snapshot", within:{ref:bar.ref}});
    assert.equal(within.ok, true, JSON.stringify(within));
    assert.equal(within.result.refound.from, bar.ref);
});

test("the site is checked in the page before anything is done", async () => {
    const m = mailbox();
    assert.deepEqual(await inject(m.win, "other.example")({op:"snapshot"}), {ok:false, why:"site"});
});

test("an overlay covering the list stops a click, and waiting sees it go", async () => {
    const m = mailbox((h) => [h("div", {class:"overlay", style:"position:fixed"}, "PLEASE WAIT…")]);
    const map = await m.run({op:"snapshot"});
    const row = map.result.items.find((i) => i.role === "row");
    const stopped = await m.run({op:"click", target:{ref:row.ref}});
    assert.equal(stopped.why, "covered");
    assert.deepEqual([stopped.by.role, stopped.by.name, stopped.by.close], ["overlay", "PLEASE WAIT…", undefined], "what covers it, with no button to close it");
    assert.deepEqual(m.opened, []);
    const short = await m.run({op:"wait", until:{for:"gone", text:"please wait"}, timeout_ms:150});
    assert.equal(short.result.met, false, "still there when the time is up");
    setTimeout(() => m.doc.querySelector("div.overlay").remove(), 120);
    const waited = await m.run({op:"wait", until:{for:"gone", text:"PLEASE WAIT"}, timeout_ms:3000});
    assert.equal(waited.ok, true);
    assert.equal(waited.result.met, true);
    assert.ok(waited.result.waited_ms >= 100 && waited.result.waited_ms < 2000, String(waited.result.waited_ms));
    assert.equal((await m.run({op:"click", target:{ref:row.ref}})).ok, true);
    setTimeout(() => m.doc.querySelector("div.list").append(m.h("div", {class:"row", style:"display:flex"}, m.h("div", {}, "New mail"))), 50);
    const appeared = await m.run({op:"wait", until:{for:"text", text:"new mail"}, timeout_ms:3000});
    assert.equal(appeared.result.met, true);
    const element = await m.run({op:"wait", until:{for:"element", target:{selector:"div.overlay"}}, timeout_ms:100});
    assert.equal(element.result.met, false);
});

test("a dialog covering an element is named, with its close button's ref, and closing it frees the click", async () => {
    const m = mailbox((h) => [
        h("div", {class:"modal-root"},
            h("div", {class:"backdrop", style:"position:fixed"}),
            h("div", {class:"box", role:"dialog", "aria-modal":"true", style:"position:fixed"},
                h("h2", {}, "Cookie preferences"), h("p", {}, "We use cookies to remember you."),
                h("button", {class:"agree"}, "Accept all"),
                h("button", {"aria-label":"Close", on:{click:() => m.doc.querySelector("div.modal-root").remove()}}, "×"))),
    ]);
    const map = await m.run({op:"snapshot"});
    const row = map.result.items.find((i) => i.role === "row");
    const stopped = await m.run({op:"click", target:{ref:row.ref}});
    assert.equal(stopped.ok, false);
    assert.equal(stopped.why, "covered");
    assert.deepEqual([stopped.by.role, stopped.by.name], ["dialog", "Cookie preferences"], "its role, and its heading for a name");
    const close = map.result.items.find((i) => i.name === "Close");
    assert.equal(stopped.by.close, close.ref, "the button that closes it, never the one that agrees");
    assert.deepEqual(m.opened, [], "nothing was clicked");
    const inside = await m.run({op:"snapshot", within:{ref:stopped.by.ref}});
    assert.deepEqual(inside.result.items.map((i) => i.name), ["Accept all", "Close"], "a map within it shows what it offers");
    assert.equal((await m.run({op:"click", target:{ref:stopped.by.close}})).ok, true);
    assert.equal((await m.run({op:"click", target:{ref:row.ref}})).ok, true);
    assert.deepEqual(m.opened, [0]);
    // A dialog named by its label, with a close button marked rather than worded.
    const marked = mailbox((h) => [h("dialog", {"aria-label":"Sign in to continue", style:"position:fixed"}, h("button", {"data-dismiss":"modal"}, "Später"))]);
    const first = (await marked.run({op:"snapshot"})).result.items.find((i) => i.role === "row");
    const by = (await marked.run({op:"click", target:{ref:first.ref}})).by;
    assert.deepEqual([by.role, by.name], ["dialog", "Sign in to continue"]);
    assert.match(by.close, /^e\d+$/);
});

test("an action's effects: the map's items added, changed and removed, with refs valid now", async () => {
    const m = mailbox((h) => [h("label", {}, "Remember", h("input", {type:"checkbox", id:"keep"}))]);
    const map = await m.run({op:"snapshot"});
    const rows = map.result.items.filter((i) => i.role === "row");
    m.doc.querySelector("div.row").addEventListener("click", () => {
        m.doc.querySelector("div.row").remove();
        m.doc.querySelector("div.toolbar").append(m.h("button", {}, "Undo"));
        const box = m.doc.getElementById("keep");
        box.checked = true;
        box.setAttribute("data-touched", "1");
    });
    assert.equal((await m.run({op:"click", target:{ref:rows[0].ref}})).ok, true);
    const effects = await m.run({op:"effects"});
    assert.equal(effects.ok, true);
    const delta = effects.result;
    assert.deepEqual(delta.removed, [rows[0].ref]);
    assert.deepEqual(delta.added.map((i) => [i.role, i.name]), [["button", "Undo"]]);
    assert.deepEqual(delta.changed.map((i) => [i.role, i.name, i.checked]), [["checkbox", "Remember", true]]);
    assert.equal((await m.run({op:"click", target:{ref:delta.added[0].ref}})).ok, true, "an added item's ref works at once");
    assert.equal((await m.run({op:"click", target:{ref:rows[0].ref}})).why, "stale");
    const quiet = await m.run({op:"effects"});
    assert.deepEqual(quiet.result, {same:true});
    const fresh = mailbox();
    assert.deepEqual((await fresh.run({op:"effects"})).result, {fresh:true}, "a page that came since has no map to compare");
});

test("typing goes through the field's own setter, then input and change; never into a password", async () => {
    const m = mailbox((h) => [
        h("label", {for:"q"}, "Search mail"), h("input", {id:"q", type:"search"}),
        h("label", {}, "Password", h("input", {type:"password", class:"pw"})),
        h("select", {id:"folder", "aria-label":"Folder"}, h("option", {value:"in"}, "Inbox"), h("option", {value:"ar"}, "Archive")),
    ]);
    const map = await m.run({op:"snapshot"});
    const search = map.result.items.find((i) => i.name === "Search mail");
    assert.equal(search.role, "searchbox");
    const typed = await m.run({op:"type", target:{ref:search.ref}, text:"invoice"});
    assert.equal(typed.ok, true);
    const field = m.doc.getElementById("q");
    assert.equal(field.value, "invoice");
    assert.ok(m.doc.setterCalls.includes(field), "the prototype's setter");
    const after = m.doc.events.filter((e) => e.target === field).map((e) => e.type);
    assert.deepEqual(after.filter((t) => t !== "focus"), ["input", "change"]);
    const pw = map.result.items.find((i) => i.name === "Password");
    assert.equal(pw.value_hidden, true);
    assert.equal(pw.value, undefined);
    assert.equal((await m.run({op:"type", target:{ref:pw.ref}, text:"x"})).why, "element");
    assert.equal((await m.run({op:"type", target:{text:"Archive"}, text:"x"})).why, "not_field");
    const chosen = await m.run({op:"select", target:{text:"Folder", role:"combobox"}, option:"archive"});
    assert.equal(chosen.ok, true);
    assert.equal(m.doc.getElementById("folder").value, "ar");
    const none = await m.run({op:"select", target:{text:"Folder"}, option:"Spam"});
    assert.deepEqual([none.why, none.options], ["no_option", ["Inbox", "Archive"]]);
});

test("keys go to the focused element; Tab moves the focus; a password field is left alone", async () => {
    const m = mailbox((h) => [h("input", {id:"a", "aria-label":"First"}), h("input", {id:"b", "aria-label":"Second"}), h("input", {type:"password", id:"p"})]);
    m.doc.getElementById("a").focus();
    m.doc.events.length = 0;
    assert.equal((await m.run({op:"key", key:"Enter"})).ok, true);
    assert.deepEqual(m.doc.events.map((e) => [e.type, e.target.id, e.event.key]), [["keydown", "a", "Enter"], ["keypress", "a", "Enter"], ["keyup", "a", "Enter"]]);
    assert.equal((await m.run({op:"key", key:"Tab"})).ok, true);
    assert.equal(m.doc.activeElement.id, "b");
    m.doc.getElementById("p").focus();
    assert.equal((await m.run({op:"key", key:"Enter"})).why, "element");
});

test("the guards stay: a link elsewhere or to a new window, a form's reset; a submit with no policy is off", async () => {
    const m = mailbox((h) => [
        h("form", {}, h("button", {type:"submit"}, "Send"), h("button", {type:"reset"}, "Clear")),
        h("a", {href:"https://elsewhere.example/"}, "Away"),
        h("a", {href:"/settings", target:"_blank"}, "Settings"),
        h("a", {href:"/folders"}, "Folders"),
        h("button", {disabled:true}, "Later"),
    ]);
    for (const text of ["Away", "Settings", "Clear"]) assert.equal((await m.run({op:"click", target:{text}})).why, "element", text);
    assert.equal((await m.run({op:"click", target:{text:"Send"}})).why, "forms_off", "no policy sent: off");
    assert.equal((await m.run({op:"click", target:{text:"Send"}}, {submit:"always"})).why, "forms_off", "none it knows: off");
    assert.deepEqual(m.doc.submitted, []);
    assert.equal((await m.run({op:"click", target:{text:"Later"}})).why, "disabled");
    const map = await m.run({op:"snapshot"});
    const link = map.result.items.find((i) => i.name === "Folders");
    assert.deepEqual([link.role, link.href], ["link", "/folders"]);
    assert.equal((await m.run({op:"click", target:{ref:link.ref}})).ok, true);
});

test("a map is cut at its most, saying how many more; within one part lists that part alone", async () => {
    const m = mailbox();
    const cut = await m.run({op:"snapshot", most:3});
    assert.equal(cut.result.items.length, 3);
    assert.equal(cut.result.more, 4);
    const part = await m.run({op:"snapshot", within:{selector:"div.toolbar"}});
    assert.deepEqual(part.result.items.map((i) => i.name), ["Archive", "Delete", "Inbox"]);
    assert.equal((await m.run({op:"snapshot", within:{selector:"div.nothing"}})).why, "absent");
});

test("what goes from a page that never had a ref is counted, not named", async () => {
    const m = mailbox();
    await m.run({op:"click", target:{text:"Archive"}});
    m.doc.querySelector("div.list").remove();
    const delta = (await m.run({op:"effects"})).result;
    assert.deepEqual(delta, {more:4}, "the rows were never given refs");
});

// The "Download PDF" dialog: a form whose submit button downloads, on the page's own site, and
// a field Enter submits it from.
function dialog(action) {
    return mailbox((h) => [
        h("form", {class:"pdf", ...(action ? {action} : {})},
            h("label", {}, "Pages", h("input", {id:"pages", value:"all"})),
            h("label", {}, "Password", h("input", {type:"password", id:"pw"})),
            h("input", {type:"file", id:"attach"}),
            h("button", {type:"submit"}, "Download PDF")),
    ]);
}

test("a form's submit button is clicked when the policy allows it, and its form submits", async () => {
    const m = dialog("/export");
    const done = await m.run({op:"click", target:{text:"Download PDF"}}, {submit:"allow", sites:[]});
    assert.equal(done.ok, true, JSON.stringify(done));
    assert.equal(m.doc.submitted.length, 1);
    assert.equal(m.doc.submitted[0].submitter.textContent, "Download PDF");
    assert.equal((await m.run({op:"download", selector:"button"}, {submit:"allow"})).ok, true, "a download's click too");
    assert.equal(m.doc.submitted.length, 2);
});

test("asked each time, the page names the button and where the form sends, and submits nothing", async () => {
    const m = dialog();
    for (const op of [{op:"click", target:{text:"Download PDF"}}, {op:"download", selector:"button"}]) {
        const asked = await m.run(op, {submit:"ask", sites:[SITE]});
        assert.deepEqual(asked, {ok:false, why:"form", site:SITE, button:"Download PDF", ask:true}, op.op);
    }
    assert.deepEqual(m.doc.submitted, []);
});

test("off, a submission is refused, by click, by download and by Enter", async () => {
    const m = dialog("/export");
    const off = {submit:"off", sites:[SITE]};
    assert.equal((await m.run({op:"click", target:{text:"Download PDF"}}, off)).why, "forms_off");
    assert.equal((await m.run({op:"download", selector:"button"}, off)).why, "forms_off");
    const map = await m.run({op:"snapshot"});
    const pages = map.result.items.find((i) => i.name === "Pages");
    assert.equal((await m.run({op:"key", key:"Enter", target:{ref:pages.ref}}, off)).why, "forms_off");
    assert.deepEqual(m.doc.submitted, []);
    assert.ok(!m.doc.events.some((e) => e.type === "click" || e.type === "keydown"), "nothing pressed");
});

test("a form sending to another site is named for approval, unless the chat approved that site", async () => {
    const m = dialog("https://files.example/export");
    const allow = {submit:"allow", sites:[SITE]};
    assert.deepEqual(await m.run({op:"click", target:{text:"Download PDF"}}, allow),
        {ok:false, why:"form", site:"files.example", button:"Download PDF", ask:false});
    assert.deepEqual(m.doc.submitted, []);
    assert.equal((await m.run({op:"click", target:{text:"Download PDF"}}, {submit:"allow", sites:[SITE, "files.example"]})).ok, true);
    assert.equal(m.doc.submitted.length, 1);
    const plain = dialog("http://files.example/export");
    assert.equal((await plain.run({op:"click", target:{text:"Download PDF"}}, allow)).why, "element", "never over plain HTTP");
});

test("Enter in a form's field submits it when allowed; a password or file field stays the person's", async () => {
    const m = dialog("/export");
    const allow = {submit:"allow", sites:[]};
    const map = await m.run({op:"snapshot"});
    const pages = map.result.items.find((i) => i.name === "Pages");
    assert.equal((await m.run({op:"key", key:"Enter", target:{ref:pages.ref}}, allow)).ok, true);
    assert.equal(m.doc.submitted.length, 1, "Enter submits as a person's does");
    assert.equal(m.doc.submitted[0].submitter.textContent, "Download PDF", "by its first submit button");
    const pw = map.result.items.find((i) => i.name === "Password");
    assert.equal((await m.run({op:"type", target:{ref:pw.ref}, text:"x"}, allow)).why, "element", "never typed into");
    assert.equal(m.doc.getElementById("pw").value, "");
    m.doc.getElementById("pw").focus();
    assert.equal((await m.run({op:"key", key:"Enter"}, allow)).why, "element");
    assert.equal((await m.run({op:"click", target:{selector:"#attach"}}, allow)).why, "element", "a file field only through upload");
    assert.equal(m.doc.submitted.length, 1);
    const asked = await m.run({op:"key", key:"Enter", target:{ref:pages.ref}}, {submit:"ask"});
    assert.equal(asked.why, "form");
    assert.equal(m.doc.submitted.length, 1);
});
