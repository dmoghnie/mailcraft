// MailCraft's page map: what a person can act on in a tab, in reading order, each with a short
// ref (e1, e2, …) the actions take. It runs in the extension's isolated world in the top
// document, injected through the `scripting` API, and uses only standard DOM: Firefox and Safari
// run it as it is. It walks the top document, the same-origin frames in it and open shadow
// roots. Refs are kept here, per document: an element keeps its number while the document
// lives, and a ref the latest map (or what an action said since) didn't give is stale. A stale
// ref is found again by the role and name it was given with when exactly one element in the
// page has them now (a page that made its list anew), and the answer says so; else it's
// refused. A new document starts with none, so a ref never reaches a page it wasn't given for.
(() => {
"use strict";
const P = (globalThis.mailcraftPage ??= {});
P.state ??= {next:1, numbers:new WeakMap(), listed:new Map(), baseline:null};
// What each ref was given as (its role and name): a page an older version's code ran in has none yet.
P.state.said ??= new Map();

const ITEMS_DEFAULT = 300;
const ITEMS_MOST = 500;
const CHARS_MOST = 24000;
const NAME_MOST = 120;
const VALUE_MOST = 120;
const TEXT_MOST = 300;
const VISIT_MOST = 30000;
const DEPTH_MOST = 200;
// The most refs whose role and name are remembered, the oldest forgotten first.
const SAID_MOST = 4000;
// Roles a person acts on, whether the page says them or its elements mean them.
const ACTING = new Set(["button", "link", "menuitem", "menuitemcheckbox", "menuitemradio", "option", "tab", "row", "gridcell",
    "treeitem", "checkbox", "radio", "switch", "combobox", "textbox", "searchbox", "listbox", "slider", "spinbutton"]);
// Roles whose name is their text; a field's is its label.
const NAMED_BY_TEXT = new Set(["button", "link", "menuitem", "menuitemcheckbox", "menuitemradio", "option", "tab", "row", "gridcell",
    "treeitem", "checkbox", "radio", "switch", "heading", "clickable", "focusable"]);
// Inline handlers a page's own markup gives; listeners added from script can't be seen.
const HANDLERS = ["onclick", "onmousedown", "onmouseup", "onpointerdown", "onpointerup", "ng-click", "data-ng-click"];
const SKIPPED = new Set(["script", "style", "noscript", "template", "head", "meta", "link", "title"]);
// What repeats in a list: a row of a mail list, a card, a table's row.
const ROW_TAGS = new Set(["div", "li", "tr", "article"]);
const ROWISH = new Set(["row", "clickable", "repeat"]);
const INLINE = new Set(["inline", "inline-block", "inline-flex", "inline-grid", "contents"]);

const clean = (s) => String(s ?? "").replace(/\s+/g, " ").trim();
const cut = (s, most) => (s.length > most ? s.slice(0, most - 1) + "…" : s);
P.clean = clean;

function view(el) {
    return el.ownerDocument.defaultView;
}
function style(el) {
    return view(el).getComputedStyle(el);
}
// The element a child of a shadow root or a slot is rendered under.
function parentOf(el) {
    return el.parentElement || el.parentNode?.host || null;
}
P.parentOf = parentOf;

// Whether a person sees it: it has a box, isn't hidden, transparent or a 1-pixel screen-reader
// box, and isn't placed left of or above the page.
function visible(el) {
    if (!el || el.nodeType !== 1 || !el.isConnected || !el.getClientRects().length) return false;
    if (typeof el.checkVisibility === "function" && !el.checkVisibility({opacityProperty:true, visibilityProperty:true})) return false;
    const box = el.getBoundingClientRect();
    if (box.width < 2 && box.height < 2) return false;
    const v = view(el);
    return box.right + v.scrollX > 0 && box.bottom + v.scrollY > 0;
}
P.visible = visible;

function inputType(el) {
    return (el.getAttribute("type") || "text").toLowerCase();
}
function editableRoot(el) {
    const flag = el.getAttribute("contenteditable");
    if (flag === null || flag.toLowerCase() === "false") return false;
    const parent = parentOf(el);
    return !(parent && parent.isContentEditable);
}

function roleOf(el) {
    const explicit = clean(el.getAttribute("role")).split(" ")[0].toLowerCase();
    if (explicit && explicit !== "presentation" && explicit !== "none" && explicit !== "generic") return explicit;
    switch (el.localName) {
        case "a": case "area": return el.hasAttribute("href") ? "link" : "";
        case "button": case "summary": return "button";
        case "select": return el.multiple || el.size > 1 ? "listbox" : "combobox";
        case "textarea": return "textbox";
        case "option": return "option";
        case "h1": case "h2": case "h3": case "h4": case "h5": case "h6": return "heading";
        case "input": {
            const types = {checkbox:"checkbox", radio:"radio", button:"button", submit:"button", reset:"button", image:"button",
                range:"slider", number:"spinbutton", search:"searchbox", hidden:""};
            const type = inputType(el);
            return type in types ? types[type] : "textbox";
        }
        default: return editableRoot(el) ? "textbox" : "";
    }
}

// Where the pointer turns to a hand: a row or a control the page made clickable itself. Below
// it the hand is inherited, so its children aren't listed again.
function pointerStarts(el) {
    if (style(el).cursor !== "pointer") return false;
    const parent = parentOf(el);
    return !parent || parent.nodeType !== 1 || style(parent).cursor !== "pointer";
}
function hasHandler(el) {
    return HANDLERS.some((a) => el.hasAttribute(a)) || /\bclick\b/.test(el.getAttribute("jsaction") || "");
}
// Whether it's one of three or more siblings alike (same tag and class), with text, stacked one
// above another: a list's row. Alike siblings side by side are a row's cells.
function repeats(el, cache) {
    if (!ROW_TAGS.has(el.localName)) return false;
    const parent = parentOf(el);
    if (!parent) return false;
    const key = (e) => e.localName + "|" + clean(e.getAttribute("class"));
    let groups = cache.get(parent);
    if (!groups) {
        groups = new Map();
        for (const child of parent.children) groups.set(key(child), (groups.get(key(child)) || []).concat(child));
        cache.set(parent, groups);
    }
    const alike = groups.get(key(el)) || [];
    if (alike.length < 3 || clean(el.innerText) === "") return false;
    const tops = new Set(alike.slice(0, 8).map((e) => Math.round(e.getBoundingClientRect().top)));
    return tops.size > 1;
}

// What kind of thing to act on it is, if any: its role, or how the page shows it's clickable.
function kindOf(el, role, ctx) {
    if (ACTING.has(role)) return role === "row" || role === "gridcell" ? "row" : "role";
    if (el.localName === "body" || el.localName === "html") return "";
    const tab = el.getAttribute("tabindex");
    if (tab !== null && Number(tab) >= 0) return "focus";
    if (hasHandler(el) || pointerStarts(el)) return "clickable";
    if (ctx.mode === "interactive" && repeats(el, ctx.siblings)) return "repeat";
    return "";
}

function labelOf(el) {
    const doc = el.ownerDocument;
    const by = el.getAttribute("aria-labelledby");
    if (by) {
        const text = clean(by.split(/\s+/).map((id) => doc.getElementById(id)).filter(Boolean).map((e) => e.innerText || e.textContent).join(" "));
        if (text) return text;
    }
    return clean(el.getAttribute("aria-label"));
}
P.labelOf = labelOf;
function fieldName(el) {
    const labels = el.labels ? Array.from(el.labels) : [];
    const said = clean(labels.map((l) => l.innerText || l.textContent).join(" "));
    if (said) return said;
    const placeholder = clean(el.getAttribute("placeholder") || el.getAttribute("data-placeholder") || el.getAttribute("aria-placeholder"));
    return placeholder || clean(el.getAttribute("title"));
}
// The accessible name, computed simply: labelledby, aria-label, a field's label, alt, the text,
// then title.
function nameOf(el, role) {
    const label = labelOf(el);
    if (label) return label;
    const tag = el.localName;
    if (tag === "input" && ["button", "submit", "reset"].includes(inputType(el))) return clean(el.value) || clean(el.getAttribute("title"));
    if (tag === "input" && inputType(el) === "image") return clean(el.getAttribute("alt")) || clean(el.getAttribute("title"));
    if (["input", "select", "textarea"].includes(tag) || (role === "textbox" && editableRoot(el))) {
        const name = fieldName(el);
        if (name) return name;
    }
    if (tag === "img") return clean(el.getAttribute("alt")) || clean(el.getAttribute("title"));
    if (NAMED_BY_TEXT.has(role) || role === "row" || role === "") {
        const text = clean(el.innerText);
        if (text) return text;
        const pictured = el.querySelector?.("img[alt], svg title, [aria-label]");
        const alt = pictured && clean(pictured.getAttribute("alt") || pictured.getAttribute("aria-label") || pictured.textContent);
        if (alt) return alt;
    }
    return clean(el.getAttribute("title"));
}
P.nameOf = nameOf;

// What it holds and its state: a field's value (never a password's), checked, selected,
// disabled, expanded, pressed, focused.
function describe(el, role, kind) {
    const item = {role: kind === "clickable" ? "clickable" : kind === "focus" && !ACTING.has(role) ? "focusable" : kind === "repeat" ? "row" : role,
        name: cut(nameOf(el, role), NAME_MOST)};
    const tag = el.localName;
    const aria = (a) => el.getAttribute(a);
    if (tag === "input") {
        const type = inputType(el);
        item.type = type;
        if (type === "password") item.value_hidden = true;
        else if (type === "checkbox" || type === "radio") item.checked = !!el.checked;
        else if (!["button", "submit", "reset", "image", "file"].includes(type) && el.value) item.value = cut(String(el.value), VALUE_MOST);
    } else if (tag === "textarea" && el.value) item.value = cut(String(el.value), VALUE_MOST);
    else if (tag === "select") {
        const chosen = Array.from(el.options || []).filter((o) => o.selected).map((o) => clean(o.text));
        if (chosen.length) item.value = cut(chosen.join(", "), VALUE_MOST);
    } else if (role === "textbox" && editableRoot(el)) {
        const text = clean(el.innerText);
        if (text) item.value = cut(text, VALUE_MOST);
    }
    if (tag === "a" && el.hasAttribute("href")) {
        try {
            const url = new URL(el.href);
            item.href = cut(url.origin === location.origin ? url.pathname + url.search : url.href, NAME_MOST);
        } catch { /* An address a URL can't hold isn't said. */ }
    }
    if (aria("aria-checked") === "true" || aria("aria-checked") === "mixed") item.checked = aria("aria-checked") === "true" ? true : "mixed";
    if (aria("aria-selected") === "true" || (tag === "option" && el.selected)) item.selected = true;
    if (el.disabled === true || aria("aria-disabled") === "true") item.disabled = true;
    if (aria("aria-expanded") === "true" || aria("aria-expanded") === "false") item.expanded = aria("aria-expanded") === "true";
    if (aria("aria-pressed") === "true") item.pressed = true;
    if (el.ownerDocument.activeElement === el) item.focused = true;
    if (role === "heading") item.level = Number(aria("aria-level")) || Number(tag.slice(1)) || 2;
    return item;
}

function refOf(el) {
    const s = P.state;
    let n = s.numbers.get(el);
    if (!n) {
        n = s.next++;
        s.numbers.set(el, n);
    }
    return "e" + n;
}
P.refOf = refOf;
// Ref `ref` is given for `item`'s element: valid now, and what it was said to be remembered,
// to find the element again by it once the page has made it anew.
function given(ref, item) {
    const s = P.state;
    s.listed.set(ref, item.el);
    s.said.delete(ref);
    s.said.set(ref, {role:item.role, name:item.name});
    if (s.said.size > SAID_MOST) s.said.delete(s.said.keys().next().value);
}
P.given = given;

// The text an element holds itself: its text nodes and its inline children's, for a block.
function ownText(el) {
    let text = "";
    for (const node of el.childNodes) {
        if (node.nodeType === 3) text += node.data;
        else if (node.nodeType === 1 && !SKIPPED.has(node.localName) && INLINE.has(style(node).display) && !roleOf(node)) text += " " + (node.innerText || "");
    }
    return clean(text);
}

function childrenOf(el) {
    if (el.shadowRoot) return Array.from(el.shadowRoot.children);
    if (el.localName === "slot" && typeof el.assignedElements === "function") {
        const assigned = el.assignedElements({flatten:true});
        if (assigned.length) return assigned;
    }
    return Array.from(el.children);
}

// Walks `el` and what it renders, listing into `ctx.found`: `inside` is the item listed above
// it, if any (a row's cells and texts are the row's).
function walk(el, ctx, inside, depth) {
    if (ctx.visits++ > VISIT_MOST || depth > DEPTH_MOST) {
        ctx.cut = true;
        return;
    }
    if (SKIPPED.has(el.localName)) return;
    if (style(el).display === "none") return;
    if (el.localName === "iframe" || el.localName === "frame") {
        if (!visible(el)) return;
        let doc = null;
        try { doc = el.contentDocument; } catch { doc = null; }
        if (doc?.body) walk(doc.body, ctx, inside, depth + 1);
        else ctx.frames_skipped++;
        return;
    }
    const role = roleOf(el);
    let kind = kindOf(el, role, ctx);
    // Below a row, only what differs from it is listed: its own controls, never its cells. Rows
    // within rows stay, for a list's groups; `merged` drops the groups.
    if (inside && ROWISH.has(inside.kind) && (kind === "clickable" || kind === "focus" || kind === "row")) kind = "";
    // A row's lines stacked alike (sender, subject, preview) are its text, not rows: a group's
    // rows hold parts of their own.
    if (inside && ROWISH.has(inside.kind) && kind === "repeat" && el.children.length < 2) kind = "";
    let listed = inside;
    if (kind && visible(el)) {
        const item = {el, kind, ...describe(el, role, kind)};
        // A control wrapped in another of the same name is the same thing: the outer one stays.
        if (!(inside && inside.name === item.name && kind === "role")) {
            ctx.found.push(item);
            item.parent = inside;
            listed = item;
        }
    } else if (ctx.mode === "text" && !inside && visible(el)) {
        if (role === "heading") {
            ctx.found.push({role:"heading", name:cut(clean(el.innerText), TEXT_MOST), level:Number(el.getAttribute("aria-level")) || Number(el.localName.slice(1)) || 2});
            return;
        }
        if (!INLINE.has(style(el).display)) {
            const text = ownText(el);
            if (text) ctx.found.push({role:"text", name:cut(text, TEXT_MOST)});
        }
    }
    // A select's options are its value; the select is what's acted on.
    if (el.localName === "select") return;
    for (const child of childrenOf(el)) walk(child, ctx, listed, depth + 1);
}

// A wrapper (a list's item, a clickable box) whose one control says what it does is that
// control, and one holding rows (a list's group, a list that takes the focus) is their
// container: either is dropped, so the person's list isn't said twice.
function merged(found) {
    const inner = new Map();
    for (const item of found) if (item.parent) inner.set(item.parent, (inner.get(item.parent) || []).concat(item));
    return found.filter((item) => {
        if (item.kind !== "clickable" && item.kind !== "repeat" && item.kind !== "focus") return true;
        const kids = inner.get(item) || [];
        if (kids.length === 1 && kids[0].name && item.name.startsWith(kids[0].name)) return false;
        const rows = kids.filter((k) => k.kind === "repeat" || k.kind === "row").length;
        return !(rows >= 2 || (item.kind === "focus" && kids.length >= 2));
    });
}

// The page's items as a map lists them: all of them, every one with its element.
function collect(root, mode) {
    const ctx = {mode, found:[], visits:0, cut:false, frames_skipped:0, siblings:new Map()};
    walk(root, ctx, null, 0);
    return {items:merged(ctx.found), cut:ctx.cut, frames_skipped:ctx.frames_skipped};
}
P.collect = collect;

// An item as the map gives it: its ref (what can be acted on has one), and what it says.
function shown(item) {
    const out = {};
    if (item.el) out.ref = refOf(item.el);
    for (const key of ["role", "name", "type", "value", "value_hidden", "href", "checked", "selected", "disabled", "expanded", "pressed", "focused", "level"]) {
        if (item[key] !== undefined && item[key] !== "") out[key] = item[key];
    }
    return out;
}
P.shown = shown;

// What an item says, to see whether it changed: the focus moving isn't a change of the page.
function sayingOf(item) {
    return JSON.stringify(shown({...item, el:null, focused:undefined}));
}

function rootOf(within) {
    if (!within) return {root:document.body};
    const found = P.resolve(within);
    return found.el ? {root:found.el, refound:found.refound} : {why:found.why};
}

// The map `op` asks for: the refs it gives are the ones valid now.
P.snapshot = function (op) {
    const {root, why, refound} = rootOf(op.within);
    if (!root) return {ok:false, why};
    const most = Math.min(Math.max(Number(op.most) || ITEMS_DEFAULT, 1), ITEMS_MOST);
    const all = collect(root, op.mode === "text" ? "text" : "interactive");
    const s = P.state;
    s.listed = new Map();
    const items = [];
    let chars = 0;
    for (const item of all.items) {
        const out = shown(item);
        const size = JSON.stringify(out).length;
        if (items.length >= most || chars + size > CHARS_MOST) break;
        if (item.el) given(out.ref, item);
        items.push(out);
        chars += size;
    }
    const result = {title:cut(document.title || "", TEXT_MOST), items};
    if (refound) result.refound = refound;
    const more = all.items.length - items.length;
    if (more > 0) result.more = more;
    if (all.cut) result.cut = true;
    if (all.frames_skipped) result.frames_skipped = all.frames_skipped;
    return {ok:true, result};
};

// The page's map before an action, to say after it what the action changed.
P.takeBaseline = function () {
    const all = collect(document.body, "interactive");
    P.state.baseline = new Map(all.items.map((item) => [item.el, sayingOf(item)]));
};

const DELTA_MOST = 40;
// What changed in the map since the baseline: items added (with their refs, valid now), refs
// removed (stale now), items whose state or name changed. A new document has no baseline.
P.delta = function () {
    const s = P.state;
    const before = s.baseline;
    if (!before) return {fresh:true};
    s.baseline = null;
    const now = collect(document.body, "interactive").items;
    const seen = new Set();
    const added = [];
    const changed = [];
    for (const item of now) {
        seen.add(item.el);
        const was = before.get(item.el);
        if (was === undefined) added.push(item);
        else if (was !== sayingOf(item)) changed.push(item);
    }
    const removed = [];
    // What never had a ref was never named: its going is counted, not named.
    let unnamed = 0;
    for (const el of before.keys()) {
        if (seen.has(el)) continue;
        if (!s.numbers.has(el)) {
            unnamed++;
            continue;
        }
        const ref = "e" + s.numbers.get(el);
        if (s.listed.get(ref) === el) s.listed.delete(ref);
        removed.push(ref);
    }
    if (!added.length && !changed.length && !removed.length && !unnamed) return {same:true};
    const out = {};
    const give = (list) => list.slice(0, DELTA_MOST).map((item) => {
        const shownItem = shown(item);
        given(shownItem.ref, item);
        return shownItem;
    });
    if (added.length) out.added = give(added);
    if (changed.length) out.changed = give(changed);
    if (removed.length) out.removed = removed.slice(0, DELTA_MOST * 2);
    const more = unnamed + Math.max(0, added.length - DELTA_MOST) + Math.max(0, changed.length - DELTA_MOST) + Math.max(0, removed.length - DELTA_MOST * 2);
    if (more) out.more = more;
    return out;
};

const MATCHES_SAID = 10;
// A ref whose element went, or that the latest map didn't give: the one element in the page now
// with the role and name the ref was given with, and the ref it has (`refound`, when it's
// another). Stale as before when none or several have them, or the ref had no name: an action
// never lands on one of two alike.
function refound(ref) {
    const was = P.state.said.get(ref);
    if (!was || !was.name) return {why:"stale"};
    const found = collect(document.body, "interactive").items.filter((item) => item.role === was.role && item.name === was.name);
    if (found.length !== 1) return {why:"stale"};
    const to = refOf(found[0].el);
    given(to, found[0]);
    return to === ref ? {el:found[0].el} : {el:found[0].el, refound:{from:ref, to}};
}

// The one element `target` names: by a ref of the map, by its name (and role), or by a CSS
// selector. Else why not: stale, absent, hidden, several (with their refs, valid now) or a
// selector that isn't one.
P.resolve = function (target) {
    const s = P.state;
    if (target.ref) {
        const el = s.listed.get(target.ref);
        if (!el || !el.isConnected) return refound(target.ref);
        return visible(el) ? {el} : {why:"hidden"};
    }
    let candidates;
    if (target.selector) {
        let all;
        try { all = Array.from(document.querySelectorAll(target.selector)); } catch { return {why:"selector"}; }
        if (!all.length) return {why:"absent"};
        candidates = all.filter(visible);
        if (!candidates.length) return {why:"hidden"};
        if (candidates.length === 1) return {el:candidates[0]};
        return several(candidates.map((el) => ({el, ...describe(el, roleOf(el), kindOf(el, roleOf(el), {mode:"interactive", siblings:new Map()}) || "role")})));
    }
    const want = clean(target.text).toLowerCase();
    const items = collect(document.body, "interactive").items.filter((item) => !target.role || item.role === target.role);
    const exact = items.filter((item) => item.name.toLowerCase() === want);
    const found = exact.length ? exact : items.filter((item) => item.name.toLowerCase().includes(want));
    if (found.length === 1) return {el:found[0].el};
    if (found.length > 1) return several(found);
    return {why:"absent"};
};
function several(items) {
    const matches = items.slice(0, MATCHES_SAID).map((item) => {
        const out = shown(item);
        given(out.ref, item);
        return {ref:out.ref, role:out.role, name:out.name};
    });
    return {why:"several", matches, count:items.length};
}
})();
