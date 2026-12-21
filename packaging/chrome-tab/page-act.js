// Acting in a page as a person would, on the element a ref, a name or a selector gives
// (page-map.js): a click as the full pointer sequence at its centre, text typed through the
// field's own setter, an option chosen, a key pressed. Standard DOM only. The guards stay: no
// form submission, no password or file field, no link to another site, a new window or a
// download (files move only through download and upload, below).
(() => {
"use strict";
const P = (globalThis.mailcraftPage ??= {});

const SUBMITS = ["submit", "image", "reset"];
const NOT_TYPED = ["password", "file", "checkbox", "radio", "button", "submit", "reset", "image", "hidden"];
const KEY_CODES = {Enter:13, Escape:27, Tab:9, ArrowLeft:37, ArrowUp:38, ArrowRight:39, ArrowDown:40};

function controlOf(el) {
    return el.closest("label")?.control || el.closest("input,button");
}
// Why a click on `el` is the person's to make, if it is: a form's submission, a password or
// file field, a link elsewhere, to a new window or a download.
function leftToPerson(el) {
    if (el.closest("input[type=password],input[type=file]")) return true;
    const control = controlOf(el);
    if (control && ((control.form && SUBMITS.includes(control.type)) || ["password", "file"].includes(control.type))) return true;
    const anchor = el.closest("a[href]");
    if (!anchor) return false;
    const target = anchor.getAttribute("target") || el.ownerDocument.querySelector("base[target]")?.getAttribute("target");
    let elsewhere = true;
    try { elsewhere = new URL(anchor.href).origin !== location.origin; } catch { elsewhere = true; }
    return elsewhere || (target && target !== "_self") || anchor.hasAttribute("download") || anchor.hasAttribute("ping");
}
function disabled(el) {
    return el.disabled === true || el.closest("[aria-disabled=true]") !== null || el.closest("fieldset[disabled]") !== null;
}

function centre(el) {
    el.scrollIntoView({block:"center", inline:"center"});
    const box = el.getBoundingClientRect();
    return {x:box.left + box.width / 2, y:box.top + box.height / 2};
}
// What a person's pointer at the element's centre would land on: it or something inside it;
// none when something else covers it (an overlay, a dialog).
function landing(el, at) {
    const doc = el.ownerDocument;
    if (typeof doc.elementFromPoint !== "function") return el;
    const top = doc.elementFromPoint(at.x, at.y);
    if (!top) return el;
    return top === el || el.contains(top) ? top : null;
}
function focusable(el) {
    return el.closest("a[href],button,input,select,textarea,summary,[tabindex],[contenteditable]") || el;
}

// The pointer sequence a person's click makes, at `at`, on `el`.
function press(el, at) {
    const v = el.ownerDocument.defaultView;
    const base = {bubbles:true, cancelable:true, composed:true, view:v, clientX:at.x, clientY:at.y,
        screenX:at.x + (v.screenX || 0), screenY:at.y + (v.screenY || 0), button:0, detail:1};
    const Pointer = v.PointerEvent || v.MouseEvent;
    const pointer = (type, init) => new Pointer(type, {...base, pointerId:1, pointerType:"mouse", isPrimary:true, width:1, height:1, ...init});
    const mouse = (type, init) => new v.MouseEvent(type, {...base, ...init});
    el.dispatchEvent(pointer("pointerover", {buttons:0}));
    el.dispatchEvent(pointer("pointerenter", {buttons:0, bubbles:false, cancelable:false}));
    el.dispatchEvent(mouse("mouseover", {buttons:0}));
    el.dispatchEvent(pointer("pointerdown", {buttons:1, pressure:0.5}));
    const down = el.dispatchEvent(mouse("mousedown", {buttons:1}));
    if (down) focusable(el).focus?.({preventScroll:true});
    el.dispatchEvent(pointer("pointerup", {buttons:0, pressure:0}));
    el.dispatchEvent(mouse("mouseup", {buttons:0}));
    el.dispatchEvent(mouse("click", {buttons:0}));
}

P.click = function (el) {
    if (disabled(el)) return {ok:false, why:"disabled"};
    if (leftToPerson(el)) return {ok:false, why:"element"};
    const at = centre(el);
    const on = landing(el, at);
    if (!on) return {ok:false, why:"covered"};
    if (on !== el && leftToPerson(on)) return {ok:false, why:"element"};
    press(on, at);
    return {ok:true, result:{done:"click"}};
};

// The field's own value setter, as a person's typing reaches it: frameworks that watch the
// value see it change.
function setValue(el, value) {
    const v = el.ownerDocument.defaultView;
    const proto = el.localName === "textarea" ? v.HTMLTextAreaElement.prototype : el.localName === "select" ? v.HTMLSelectElement.prototype : v.HTMLInputElement.prototype;
    const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
    if (setter) setter.call(el, value);
    else el.value = value;
}
function changed(el, data) {
    const v = el.ownerDocument.defaultView;
    const Input = v.InputEvent || v.Event;
    el.dispatchEvent(new Input("input", {bubbles:true, composed:true, inputType:"insertText", data}));
    el.dispatchEvent(new v.Event("change", {bubbles:true}));
}

P.type = function (el, text) {
    const tag = el.localName;
    const field = tag === "textarea" || (tag === "input" && !NOT_TYPED.includes((el.getAttribute("type") || "text").toLowerCase()));
    if (tag === "input" && ["password", "file"].includes((el.getAttribute("type") || "").toLowerCase())) return {ok:false, why:"element"};
    if (!field && !el.isContentEditable) return {ok:false, why:"not_field"};
    if (disabled(el) || el.readOnly === true) return {ok:false, why:"disabled"};
    el.scrollIntoView({block:"center", inline:"center"});
    el.focus?.({preventScroll:true});
    if (field) {
        setValue(el, text);
        changed(el, text);
        return {ok:true, result:{done:"type"}};
    }
    // An editable element: what it held selected and replaced, as an editor takes typing.
    const doc = el.ownerDocument;
    const selection = doc.defaultView.getSelection?.();
    if (selection && typeof doc.createRange === "function") {
        const range = doc.createRange();
        range.selectNodeContents(el);
        selection.removeAllRanges();
        selection.addRange(range);
    }
    let inserted = false;
    try { inserted = typeof doc.execCommand === "function" && doc.execCommand("insertText", false, text); } catch { inserted = false; }
    if (!inserted) {
        el.textContent = text;
        changed(el, text);
    }
    return {ok:true, result:{done:"type"}};
};

const OPTIONS_SAID = 20;
P.select = function (el, wanted) {
    if (el.localName !== "select") return {ok:false, why:"not_select"};
    if (disabled(el)) return {ok:false, why:"disabled"};
    const options = Array.from(el.options || []);
    const want = P.clean(wanted).toLowerCase();
    const by = (test) => options.filter((o) => !o.disabled && test(o));
    let found = by((o) => o.value === wanted);
    if (!found.length) found = by((o) => P.clean(o.text).toLowerCase() === want);
    if (!found.length) found = by((o) => P.clean(o.text).toLowerCase().includes(want));
    if (found.length !== 1) {
        return {ok:false, why:found.length ? "several_options" : "no_option", options:options.slice(0, OPTIONS_SAID).map((o) => P.clean(o.text).slice(0, 120))};
    }
    el.focus?.({preventScroll:true});
    found[0].selected = true;
    setValue(el, found[0].value);
    changed(el, null);
    return {ok:true, result:{done:"select"}};
};

// The element with the focus, within frames and shadow roots.
function focused(doc) {
    let el = doc.activeElement;
    for (let depth = 0; el && depth < 16; depth++) {
        let inner = null;
        if (el.shadowRoot?.activeElement) inner = el.shadowRoot.activeElement;
        else if (el.localName === "iframe") {
            try { inner = el.contentDocument?.activeElement || null; } catch { inner = null; }
        }
        if (!inner) break;
        el = inner;
    }
    return el || doc.body;
}
function tabbable(doc) {
    return Array.from(doc.querySelectorAll("a[href],button,input,select,textarea,summary,[tabindex],[contenteditable]"))
        .filter((e) => P.visible(e) && !disabled(e) && !(Number(e.getAttribute("tabindex")) < 0) && !(e.localName === "input" && e.type === "hidden"));
}

// `key` on the focused element, or on `el` focused first. Synthetic keys do nothing by
// themselves but what the page does with them, so Tab moves the focus here as a person's would.
P.key = function (el, key) {
    const doc = document;
    if (el) {
        el.scrollIntoView({block:"center", inline:"center"});
        el.focus?.({preventScroll:true});
    }
    const on = el || focused(doc);
    if (on.closest?.("input[type=password]")) return {ok:false, why:"element"};
    const v = on.ownerDocument.defaultView;
    const code = KEY_CODES[key];
    const init = {key, code:key, keyCode:code, which:code, bubbles:true, cancelable:true, composed:true, view:v};
    const down = on.dispatchEvent(new v.KeyboardEvent("keydown", init));
    if (down && key === "Enter") on.dispatchEvent(new v.KeyboardEvent("keypress", {...init, charCode:13}));
    on.dispatchEvent(new v.KeyboardEvent("keyup", init));
    if (down && key === "Tab") {
        const order = tabbable(on.ownerDocument);
        const next = order[(order.indexOf(on) + 1) % Math.max(order.length, 1)];
        next?.focus?.({preventScroll:false});
    }
    return {ok:true, result:{done:"key"}};
};

// The click that starts a download: a link elsewhere or one marked to download is allowed here,
// never a form's submission or a password field.
P.downloadClick = function (el) {
    const control = controlOf(el);
    if (disabled(el) || el.closest("input[type=password]") ||
        (control && ((control.form && SUBMITS.includes(control.type)) || control.type === "password"))) return {ok:false, why:"element"};
    press(el, centre(el));
    return {ok:true, result:true};
};

// One of the chat's files, into a file field (which is often hidden behind the site's own
// button) or dropped on a visible element. Nothing is submitted.
P.upload = function (op) {
    const matches = document.querySelectorAll(op.selector);
    const node = matches.length === 1 ? matches[0] : null;
    if (!node || node.nodeType !== 1 || node.closest("input[type=password]")) return {ok:false, why:"file"};
    const bytes = Uint8Array.from(atob(op.data), (c) => c.charCodeAt(0));
    const transfer = new DataTransfer();
    transfer.items.add(new File([bytes], op.name, {type:op.mime}));
    if (!op.drop) {
        if (node.localName !== "input" || node.type !== "file" || node.disabled) return {ok:false, why:"file"};
        node.files = transfer.files;
        node.dispatchEvent(new Event("input", {bubbles:true}));
        node.dispatchEvent(new Event("change", {bubbles:true}));
        return {ok:true, result:true};
    }
    if (!node.getClientRects().length) return {ok:false, why:"file"};
    for (const type of ["dragenter", "dragover", "drop"]) {
        node.dispatchEvent(new DragEvent(type, {bubbles:true, cancelable:true, dataTransfer:transfer}));
    }
    return {ok:true, result:true};
};
})();
