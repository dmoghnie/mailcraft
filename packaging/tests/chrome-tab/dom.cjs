// A small DOM for the extension's page code under Node, with no package installed: elements,
// text, attributes, a few selectors, computed styles (display, visibility, opacity, cursor,
// inherited as browsers do), a simple layout (blocks stack, flex rows sit side by side, fixed
// boxes cover the window), events that bubble, a MutationObserver, and the form controls the
// page code uses (a submit button's click, and requestSubmit, submit its form: `doc.submitted`). It is what the page code needs, not a browser: what it can't show (real
// layout, a framework's listeners, focus rules) is on the manual checklist.
"use strict";

const WIDTH = 1000;
const HEIGHT = 800;
const LINE = 20;
const INLINE_TAGS = new Set(["span", "a", "b", "i", "em", "strong", "label", "img", "small", "code"]);
const NO_BOX = new Set(["script", "style", "head", "title", "template", "meta", "link", "noscript"]);
const INHERITED = ["cursor", "visibility"];

class Event {
    constructor(type, init = {}) {
        Object.assign(this, init);
        this.type = type;
        this.bubbles = !!init.bubbles;
        this.cancelable = !!init.cancelable;
        this.defaultPrevented = false;
    }
    preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
    stopPropagation() { this.stopped = true; }
}
class MouseEvent extends Event {}
class PointerEvent extends MouseEvent {}
class KeyboardEvent extends Event {}
class InputEvent extends Event {}

class Node {
    constructor(doc) {
        this.ownerDocument = doc;
        this.parentNode = null;
        this.childNodes = [];
    }
    get isConnected() {
        let n = this;
        while (n.parentNode) n = n.parentNode;
        return n === this.ownerDocument;
    }
}
class Text extends Node {
    constructor(doc, data) {
        super(doc);
        this.nodeType = 3;
        this._data = String(data);
    }
    get data() { return this._data; }
    set data(v) { this._data = String(v); this.ownerDocument._mutated(this); }
    get textContent() { return this._data; }
}

function parseStyle(text) {
    const out = {};
    for (const part of String(text || "").split(";")) {
        const [k, v] = part.split(":").map((s) => s && s.trim());
        if (k && v !== undefined) out[k.toLowerCase()] = v;
    }
    return out;
}

// Selectors: lists, descendants, and compounds of tag, #id, .class, [attr], [attr=value].
function compound(text) {
    const parts = {tag:null, id:null, classes:[], attrs:[]};
    const re = /([a-zA-Z][\w-]*)|#([\w-]+)|\.([\w-]+)|\[([\w-]+)(?:=["']?([^"'\]]*)["']?)?\]|(\*)/g;
    let m;
    let used = 0;
    while ((m = re.exec(text))) {
        if (m.index !== used) throw new SyntaxError("selector");
        used = re.lastIndex;
        if (m[1]) parts.tag = m[1].toLowerCase();
        else if (m[2]) parts.id = m[2];
        else if (m[3]) parts.classes.push(m[3]);
        else if (m[4]) parts.attrs.push([m[4], m[5]]);
    }
    if (used !== text.length) throw new SyntaxError("selector");
    return parts;
}
function matchesCompound(el, c) {
    if (c.tag && el.localName !== c.tag) return false;
    if (c.id && el.getAttribute("id") !== c.id) return false;
    const classes = (el.getAttribute("class") || "").split(/\s+/);
    if (!c.classes.every((k) => classes.includes(k))) return false;
    return c.attrs.every(([name, value]) => (value === undefined ? el.hasAttribute(name) : el.getAttribute(name) === value));
}
function matches(el, selector) {
    return selector.split(",").some((one) => {
        const chain = one.trim().split(/\s+/).map(compound);
        if (!chain.length || !matchesCompound(el, chain[chain.length - 1])) return false;
        let at = el.parentElement;
        for (let i = chain.length - 2; i >= 0; i--) {
            while (at && !matchesCompound(at, chain[i])) at = at.parentElement;
            if (!at) return false;
            at = at.parentElement;
        }
        return true;
    });
}

class Element extends Node {
    constructor(doc, tag, attrs = {}) {
        super(doc);
        this.nodeType = 1;
        this.localName = tag.toLowerCase();
        this._attrs = new Map();
        this._listeners = new Map();
        this.shadowRoot = null;
        for (const [k, v] of Object.entries(attrs)) if (v !== undefined && v !== false) this._attrs.set(k, v === true ? "" : String(v));
    }
    get tagName() { return this.localName.toUpperCase(); }
    get id() { return this.getAttribute("id") || ""; }
    getAttribute(name) { return this._attrs.has(name) ? this._attrs.get(name) : null; }
    hasAttribute(name) { return this._attrs.has(name); }
    setAttribute(name, value) { this._attrs.set(name, String(value)); this.ownerDocument._mutated(this); }
    removeAttribute(name) { this._attrs.delete(name); this.ownerDocument._mutated(this); }
    get parentElement() { return this.parentNode && this.parentNode.nodeType === 1 ? this.parentNode : null; }
    get children() { return this.childNodes.filter((n) => n.nodeType === 1); }
    appendChild(node) {
        if (node.parentNode) node.remove();
        node.parentNode = this;
        this.childNodes.push(node);
        this.ownerDocument._mutated(this);
        return node;
    }
    append(...nodes) { for (const n of nodes) this.appendChild(typeof n === "string" ? new Text(this.ownerDocument, n) : n); }
    remove() {
        const parent = this.parentNode;
        if (!parent) return;
        parent.childNodes.splice(parent.childNodes.indexOf(this), 1);
        this.parentNode = null;
        this.ownerDocument._mutated(parent);
    }
    contains(node) {
        for (let n = node; n; n = n.parentNode) if (n === this) return true;
        return false;
    }
    matches(selector) { return matches(this, selector); }
    closest(selector) {
        for (let e = this; e; e = e.parentElement) if (matches(e, selector)) return e;
        return null;
    }
    _descendants() {
        const out = [];
        const visit = (e) => { for (const c of e.children) { out.push(c); visit(c); } };
        visit(this);
        return out;
    }
    querySelectorAll(selector) {
        selector.split(",").forEach((one) => one.trim().split(/\s+/).forEach(compound));
        return this._descendants().filter((e) => matches(e, selector));
    }
    querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
    get textContent() { return this.childNodes.map((n) => n.textContent).join(""); }
    set textContent(v) {
        for (const n of this.childNodes) n.parentNode = null;
        this.childNodes = [new Text(this.ownerDocument, v)];
        this.childNodes[0].parentNode = this;
        this.ownerDocument._mutated(this);
    }
    // What a person sees of its text: nothing of what isn't rendered, blocks on lines of their own.
    get innerText() {
        const win = this.ownerDocument.defaultView;
        const text = (node) => {
            if (node.nodeType === 3) return node.data;
            const s = win.getComputedStyle(node);
            if (s.display === "none" || NO_BOX.has(node.localName)) return "";
            const inner = node.childNodes.map(text).join("");
            if (s.visibility === "hidden" && !node.childNodes.some((c) => c.nodeType === 1)) return "";
            return s.display === "inline" ? inner : "\n" + inner + "\n";
        };
        if (win.getComputedStyle(this).display === "none") return "";
        return this.childNodes.map(text).join("").replace(/\n+/g, "\n").trim();
    }
    get isContentEditable() {
        for (let e = this; e; e = e.parentElement) {
            const flag = e.getAttribute("contenteditable");
            if (flag !== null) return flag.toLowerCase() !== "false";
        }
        return false;
    }
    get disabled() { return this.hasAttribute("disabled"); }
    getBoundingClientRect() {
        this.ownerDocument._layout();
        return {...(this._rect || box(0, 0, 0, 0))};
    }
    getClientRects() {
        const r = this.getBoundingClientRect();
        return r.width > 0 || r.height > 0 ? [r] : [];
    }
    checkVisibility(options = {}) {
        const win = this.ownerDocument.defaultView;
        for (let e = this; e; e = e.parentElement) if (win.getComputedStyle(e).display === "none") return false;
        const s = win.getComputedStyle(this);
        if (options.visibilityProperty && s.visibility === "hidden") return false;
        if (options.opacityProperty) for (let e = this; e; e = e.parentElement) if (win.getComputedStyle(e).opacity === "0") return false;
        return true;
    }
    addEventListener(type, fn) { this._listeners.set(type, (this._listeners.get(type) || []).concat(fn)); }
    dispatchEvent(event) {
        event.target = this;
        this.ownerDocument.events.push({type:event.type, target:this, event});
        for (let e = this; e; e = e.parentElement) {
            event.currentTarget = e;
            for (const fn of e._listeners.get(event.type) || []) fn.call(e, event);
            if (!event.bubbles || event.stopped) break;
        }
        // A click's activation, as a browser's: a form's submit button submits it.
        if (event.type === "click" && !event.defaultPrevented && this.form && ["submit", "image"].includes(this.type)) this.form.requestSubmit(this);
        return !event.defaultPrevented;
    }
    focus() {
        this.ownerDocument.activeElement = this;
        this.dispatchEvent(new Event("focus"));
    }
    scrollIntoView() { this.ownerDocument.scrolled.push(this); }
}
function box(left, top, width, height) {
    return {left, top, width, height, x:left, y:top, right:left + width, bottom:top + height};
}

class FormControl extends Element {
    get form() { return this.closest("form"); }
    click() { this.dispatchEvent(new MouseEvent("click", {bubbles:true, cancelable:true})); }
    get type() { return (this.getAttribute("type") || (this.localName === "button" ? "submit" : "text")).toLowerCase(); }
    get labels() {
        const doc = this.ownerDocument;
        const out = this.id ? doc.querySelectorAll("label").filter((l) => l.getAttribute("for") === this.id) : [];
        const wrapping = this.closest("label");
        return wrapping && !out.includes(wrapping) ? out.concat(wrapping) : out;
    }
    get readOnly() { return this.hasAttribute("readonly"); }
}
class HTMLInputElement extends FormControl {
    constructor(doc, tag, attrs) {
        super(doc, tag, attrs);
        this._value = this.getAttribute("value") || "";
        this.checked = this.hasAttribute("checked");
    }
}
Object.defineProperty(HTMLInputElement.prototype, "value", {
    get() { return this._value; },
    set(v) { this._value = String(v); this.ownerDocument.setterCalls.push(this); },
    configurable:true,
});
class HTMLTextAreaElement extends FormControl {
    constructor(doc, tag, attrs) { super(doc, tag, attrs); this._value = ""; }
}
Object.defineProperty(HTMLTextAreaElement.prototype, "value", {
    get() { return this._value; },
    set(v) { this._value = String(v); this.ownerDocument.setterCalls.push(this); },
    configurable:true,
});
class HTMLOptionElement extends Element {
    constructor(doc, tag, attrs) { super(doc, tag, attrs); this.selected = this.hasAttribute("selected"); }
    get text() { return this.textContent; }
    get value() { return this.getAttribute("value") ?? this.textContent; }
}
class HTMLSelectElement extends FormControl {
    get options() { return this.querySelectorAll("option"); }
    get multiple() { return this.hasAttribute("multiple"); }
    get size() { return Number(this.getAttribute("size") || 0); }
}
Object.defineProperty(HTMLSelectElement.prototype, "value", {
    get() { return this.options.find((o) => o.selected)?.value ?? ""; },
    set(v) {
        for (const o of this.options) o.selected = o.value === v;
        this.ownerDocument.setterCalls.push(this);
    },
    configurable:true,
});
class HTMLAnchorElement extends Element {
    get href() { return new URL(this.getAttribute("href"), this.ownerDocument.location.href).href; }
}
class HTMLLabelElement extends Element {
    get control() {
        const id = this.getAttribute("for");
        return id ? this.ownerDocument.getElementById(id) : this.querySelector("input") || this.querySelector("select") || this.querySelector("textarea");
    }
}
// A form: submitted (its submit event, then recorded with its button) unless a listener stops it.
class HTMLFormElement extends Element {
    requestSubmit(submitter) {
        if (submitter && (submitter.form !== this || !["submit", "image"].includes(submitter.type))) throw new TypeError("not this form's submit button");
        const event = new Event("submit", {bubbles:true, cancelable:true, submitter});
        if (this.dispatchEvent(event)) this.ownerDocument.submitted.push({form:this, submitter:submitter || null});
    }
}
class HTMLIFrameElement extends Element {
    get contentDocument() { return this._content || null; }
}
const CLASSES = {input:HTMLInputElement, textarea:HTMLTextAreaElement, select:HTMLSelectElement, option:HTMLOptionElement,
    a:HTMLAnchorElement, label:HTMLLabelElement, iframe:HTMLIFrameElement, button:FormControl, form:HTMLFormElement};

class MutationObserver {
    constructor(callback) { this.callback = callback; this.root = null; }
    observe(root) { this.root = root; (root.ownerDocument || root)._observers.add(this); }
    disconnect() { if (this.root) (this.root.ownerDocument || this.root)._observers.delete(this); }
}

class Document {
    constructor(url) {
        this.nodeType = 9;
        this.ownerDocument = this;
        this.childNodes = [];
        this.location = new URL(url);
        this.events = [];
        this.scrolled = [];
        this.setterCalls = [];
        this.submitted = [];
        this._observers = new Set();
        this.title = "";
        this.documentElement = new Element(this, "html");
        this.documentElement.parentNode = this;
        this.childNodes.push(this.documentElement);
        this.body = new Element(this, "body");
        this.documentElement.appendChild(this.body);
        this.activeElement = this.body;
    }
    _mutated(target) {
        this._dirty = true;
        for (const o of this._observers) setTimeout(() => o.callback([{target}], o), 0);
    }
    createElement(tag, attrs) { return new (CLASSES[tag] || Element)(this, tag, attrs); }
    getElementById(id) { return this.body._descendants().find((e) => e.id === id) || null; }
    querySelectorAll(selector) { return this.documentElement.querySelectorAll(selector); }
    querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
    execCommand() { return false; }
    // Blocks stack; a flex row's children sit side by side; fixed boxes cover the window.
    _layout() {
        if (!this._dirty && this._laid) return;
        const win = this.defaultView;
        const lay = (el, x, y, width) => {
            const s = win.getComputedStyle(el);
            if (s.display === "none" || NO_BOX.has(el.localName)) {
                for (const d of [el, ...el._descendants()]) d._rect = box(0, 0, 0, 0);
                return 0;
            }
            const own = parseStyle(el.getAttribute("style"));
            if (own.position === "fixed") {
                el._rect = box(0, 0, WIDTH, HEIGHT);
                let at = 0;
                for (const c of el.children) at += lay(c, 0, at, WIDTH);
                return 0;
            }
            let height = 0;
            if (s.display === "flex") {
                const kids = el.children;
                const each = kids.length ? width / kids.length : 0;
                kids.forEach((c, i) => { height = Math.max(height, lay(c, x + i * each, y, each)); });
            } else {
                for (const c of el.children) height += lay(c, x, y + height, width);
            }
            const leaf = el.childNodes.some((n) => n.nodeType === 3 && n.data.trim()) || ["input", "button", "select", "textarea", "img", "iframe"].includes(el.localName);
            if (leaf) height = Math.max(height, LINE);
            const w = own.width === "0" || own.width === "0px" ? 0 : width;
            const h = own.height === "0" || own.height === "0px" ? 0 : height;
            el._rect = box(x, y, w, h);
            return h;
        };
        lay(this.body, 0, 0, WIDTH);
        this._dirty = false;
        this._laid = true;
    }
    elementFromPoint(x, y) {
        this._layout();
        const inside = (e) => e._rect && e._rect.width > 0 && e._rect.height > 0 &&
            x >= e._rect.left && x < e._rect.right && y >= e._rect.top && y < e._rect.bottom &&
            this.defaultView.getComputedStyle(e).visibility !== "hidden" && parseStyle(e.getAttribute("style"))["pointer-events"] !== "none";
        const all = this.body._descendants().filter(inside);
        return all[all.length - 1] || this.body;
    }
}

// The window and document for `url`, its body built by `build(h)`: `h(tag, attrs, ...children)`
// makes an element (attrs.on: listeners by event), a string a text node.
function page(url, build = () => []) {
    const doc = new Document(url);
    const styleOf = (el) => {
        const own = parseStyle(el.getAttribute("style"));
        const parent = el.parentElement;
        const inherited = parent ? styleOf(parent) : {cursor:"auto", visibility:"visible"};
        const display = el.hasAttribute("hidden") ? "none" : own.display ||
            (NO_BOX.has(el.localName) ? "none" : INLINE_TAGS.has(el.localName) ? "inline" : "block");
        const out = {display, opacity:own.opacity || "1"};
        for (const k of INHERITED) out[k] = own[k] || inherited[k];
        if (!own.cursor && (el.localName === "a" && el.hasAttribute("href"))) out.cursor = "pointer";
        return out;
    };
    const win = {
        document:doc, location:doc.location, scrollX:0, scrollY:0, screenX:0, screenY:0, innerWidth:WIDTH, innerHeight:HEIGHT,
        getComputedStyle:styleOf, Event, MouseEvent, PointerEvent, KeyboardEvent, InputEvent, MutationObserver,
        HTMLInputElement, HTMLTextAreaElement, HTMLSelectElement, URL, setTimeout, clearTimeout, setInterval, clearInterval,
    };
    doc.defaultView = win;
    const h = (tag, attrs = {}, ...children) => {
        const {on, ...rest} = attrs || {};
        const el = doc.createElement(tag, rest);
        for (const [type, fn] of Object.entries(on || {})) el.addEventListener(type, fn);
        el.append(...children.flat());
        return el;
    };
    doc.body.append(...[].concat(build(h)));
    doc.events.length = 0;
    return {win, doc, h};
}

module.exports = {page};
