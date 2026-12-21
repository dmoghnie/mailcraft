// Acting in a page as a person would, on the element a ref, a name or a selector gives
// (page-map.js): a click as the full pointer sequence at its centre, text typed through the
// field's own setter, an option chosen, a key pressed. Standard DOM only. The guards stay: no
// password or file field, no form's reset, no link to another site, a new window or a download
// (files move only through download and upload, below). A form is submitted (its submit button
// clicked, Enter in it) only as the policy MailCraft sends with the operation says
// (`submitting`): never when it's off, and never to a site the chat hasn't approved.
(() => {
"use strict";
const P = (globalThis.mailcraftPage ??= {});

const SUBMITS = ["submit", "image"];
// The fields Enter in which submits their form (a person's implicit submission).
const NOT_SUBMITTING = ["button", "reset", "submit", "image", "hidden", "file", "checkbox", "radio"];
const BUTTON_SAID = 120;
const NOT_TYPED = ["password", "file", "checkbox", "radio", "button", "submit", "reset", "image", "hidden"];
const KEY_CODES = {Enter:13, Escape:27, Tab:9, ArrowLeft:37, ArrowUp:38, ArrowRight:39, ArrowDown:40};

function controlOf(el) {
    return el.closest("label")?.control || el.closest("input,button");
}
// The submit button of a form a click on `el` presses; null for another element.
function submitButton(el) {
    const control = controlOf(el);
    return control && control.form && SUBMITS.includes(control.type) ? control : null;
}
// Why a click on `el` is the person's to make, if it is: a password or file field, a form's
// reset, a link elsewhere, to a new window or a download.
function leftToPerson(el) {
    if (el.closest("input[type=password],input[type=file]")) return true;
    const control = controlOf(el);
    if (control && ((control.form && control.type === "reset") || ["password", "file"].includes(control.type))) return true;
    const anchor = el.closest("a[href]");
    if (!anchor) return false;
    const target = anchor.getAttribute("target") || el.ownerDocument.querySelector("base[target]")?.getAttribute("target");
    let elsewhere = true;
    try { elsewhere = new URL(anchor.href).origin !== location.origin; } catch { elsewhere = true; }
    return elsewhere || (target && target !== "_self") || anchor.hasAttribute("download") || anchor.hasAttribute("ping");
}
// Whether `form` may be submitted by `button` (its submit button; null for Enter in a field), as
// MailCraft's policy `forms` says: null when it may, else why not. Off (or no policy) refuses
// it; a form sending elsewhere than HTTPS is the person's; one sending to a site the chat
// hasn't approved, or any while the policy asks, is named (the button, the site it sends to)
// for MailCraft to ask the person.
function submitting(form, button, forms) {
    const policy = forms && typeof forms === "object" ? forms : {};
    if (policy.submit !== "allow" && policy.submit !== "ask") return {ok:false, why:"forms_off"};
    let to;
    try { to = new URL(button?.getAttribute("formaction") || form.getAttribute("action") || location.href, location.href); } catch { return {ok:false, why:"element"}; }
    if (to.protocol !== "https:" || to.username || to.password) return {ok:false, why:"element"};
    const site = to.hostname.toLowerCase();
    const approved = site === location.hostname.toLowerCase() || (Array.isArray(policy.sites) && policy.sites.includes(site));
    if (approved && policy.submit === "allow") return null;
    const named = button ? P.nameOf(button, "button") : "";
    return {ok:false, why:"form", site, button:P.clean(named).slice(0, BUTTON_SAID), ask:policy.submit === "ask"};
}
function disabled(el) {
    return el.disabled === true || el.closest("[aria-disabled=true]") !== null || el.closest("fieldset[disabled]") !== null;
}

function centre(el) {
    el.scrollIntoView({block:"center", inline:"center"});
    const box = el.getBoundingClientRect();
    return {x:box.left + box.width / 2, y:box.top + box.height / 2};
}
// What a person's pointer at the element's centre would land on (`on`): it or something inside
// it; none when something else covers it (an overlay, a dialog), which is `top`.
function landing(el, at) {
    const doc = el.ownerDocument;
    if (typeof doc.elementFromPoint !== "function") return {on:el};
    const top = doc.elementFromPoint(at.x, at.y);
    if (!top) return {on:el};
    return top === el || el.contains(top) ? {on:top} : {on:null, top};
}

const COVER_NAME_MOST = 120;
const DIALOGS = "dialog,[role=dialog],[role=alertdialog],[aria-modal=true]";
// A close button, by what it says or how the page marks it: never one that agrees to something
// (Accept, OK), which is more than closing.
const CLOSES = /^(close|dismiss)\b|^[×✕✖⨯x]$/i;
const CLOSE_MARKS = ["data-dismiss", "data-bs-dismiss", "data-close"];
function closes(item) {
    const el = item.el;
    return !disabled(el) && (CLOSES.test(item.name) || CLOSE_MARKS.some((mark) => el.hasAttribute(mark)) ||
        /(^|[\s_-])close($|[\s_-])/i.test(el.getAttribute("class") || ""));
}
// What covers `el`, where the pointer would land on `top` instead, for the next step to close
// it or wait: the dialog `top` is in (or the one in the overlay around it), else the outermost
// thing around `top` that `el` isn't in. Its role, its name (its label, its heading, else its
// text), its own ref (a map `within` it shows what it offers) and its close button's ref when
// it has one. Null when `top` holds `el` itself: nothing apart from it to name.
function covering(el, top) {
    let over = top;
    for (let up = P.parentOf(over); up && up.nodeType === 1 && !up.contains(el); up = P.parentOf(up)) over = up;
    if (over.contains(el)) return null;
    const around = top.closest?.(DIALOGS);
    const dialog = around && !around.contains(el) ? around : Array.from(over.querySelectorAll?.(DIALOGS) || []).find(P.visible);
    const named = dialog || over;
    const said = P.clean(named.getAttribute("role")).split(" ")[0].toLowerCase().replace(/[^a-z]/g, "");
    const role = said && said !== "presentation" && said !== "none" ? said : named.matches?.(DIALOGS) ? "dialog" : "overlay";
    const heading = Array.from(named.querySelectorAll?.("h1,h2,h3,h4,h5,h6,[role=heading]") || []).find(P.visible);
    const text = P.labelOf(named) || P.clean(heading?.innerText) || P.clean(named.innerText);
    const name = text.length > COVER_NAME_MOST ? text.slice(0, COVER_NAME_MOST - 1) + "…" : text;
    const by = {role, name, ref:P.refOf(named)};
    P.given(by.ref, {el:named, role, name});
    const close = P.collect(over, "interactive").items.find(closes);
    if (close) {
        by.close = P.refOf(close.el);
        P.given(by.close, close);
    }
    return by;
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

P.click = function (el, forms) {
    if (disabled(el)) return {ok:false, why:"disabled"};
    if (leftToPerson(el)) return {ok:false, why:"element"};
    const at = centre(el);
    const {on, top} = landing(el, at);
    if (!on) {
        // Naming it is a help, never a reason to fail: a page it can't be read from is just covered.
        let by = null;
        try { by = covering(el, top); } catch { by = null; }
        return by ? {ok:false, why:"covered", by} : {ok:false, why:"covered"};
    }
    if (on !== el && leftToPerson(on)) return {ok:false, why:"element"};
    const button = submitButton(on) || submitButton(el);
    const refused = button && submitting(button.form, button, forms);
    if (refused) return refused;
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

// What Enter on `on` submits, as a person's Enter does: a form's submit button pressed, or a
// field's form, by its first submit button, or with none when the form has that one field
// alone. Null when it submits nothing (a disabled first button blocks it, as in a browser).
function enterSubmits(on) {
    const button = submitButton(on);
    if (button) return {form:button.form, button, pressed:true};
    const field = on.closest?.("input");
    const form = field?.form;
    if (!form || NOT_SUBMITTING.includes(field.type)) return null;
    const first = Array.from(form.querySelectorAll("button,input")).find((c) => c.form === form && SUBMITS.includes(c.type)) || null;
    if (first ? disabled(first) : Array.from(form.querySelectorAll("input")).filter((c) => !NOT_SUBMITTING.includes(c.type)).length !== 1) return null;
    return {form, button:first, pressed:false};
}
// The submission Enter makes, once the page let the key through.
function submit(by) {
    try {
        if (by.pressed) by.button.click();
        else if (by.button) by.form.requestSubmit(by.button);
        else by.form.requestSubmit();
    } catch { /* A form the page made unsubmittable stays as it is. */ }
}

// `key` on the focused element, or on `el` focused first. Synthetic keys do nothing by
// themselves but what the page does with them, so Tab moves the focus here, and Enter submits a
// form (as the policy `forms` lets it), as a person's would.
P.key = function (el, key, forms) {
    const doc = document;
    if (el) {
        el.scrollIntoView({block:"center", inline:"center"});
        el.focus?.({preventScroll:true});
    }
    const on = el || focused(doc);
    if (on.closest?.("input[type=password]")) return {ok:false, why:"element"};
    const submits = key === "Enter" ? enterSubmits(on) : null;
    const refused = submits && submitting(submits.form, submits.button, forms);
    if (refused) return refused;
    const v = on.ownerDocument.defaultView;
    const code = KEY_CODES[key];
    const init = {key, code:key, keyCode:code, which:code, bubbles:true, cancelable:true, composed:true, view:v};
    const down = on.dispatchEvent(new v.KeyboardEvent("keydown", init));
    if (down && key === "Enter") on.dispatchEvent(new v.KeyboardEvent("keypress", {...init, charCode:13}));
    on.dispatchEvent(new v.KeyboardEvent("keyup", init));
    if (down && submits) submit(submits);
    if (down && key === "Tab") {
        const order = tabbable(on.ownerDocument);
        const next = order[(order.indexOf(on) + 1) % Math.max(order.length, 1)];
        next?.focus?.({preventScroll:false});
    }
    return {ok:true, result:{done:"key"}};
};

// The click that starts a download: a link elsewhere or one marked to download is allowed here,
// a form's submit button as the policy `forms` says, never a password field or a form's reset.
P.downloadClick = function (el, forms) {
    const control = controlOf(el);
    if (disabled(el) || el.closest("input[type=password]") ||
        (control && ((control.form && control.type === "reset") || control.type === "password"))) return {ok:false, why:"element"};
    const button = submitButton(el);
    const refused = button && submitting(button.form, button, forms);
    if (refused) return refused;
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
