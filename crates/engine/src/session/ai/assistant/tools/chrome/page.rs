//! Acting in a Chrome tab's page through its map (owner decision, 2026-12-21): `chrome_snapshot`
//! lists what a person can act on, each with a ref; `chrome_click`, `chrome_type`,
//! `chrome_select` and `chrome_key` act by ref, by an element's text and role, or by a CSS
//! selector; `chrome_wait` waits for the page. All through the extension's `scripting` access,
//! never Chrome's debugger. A map reads the site, so it needs the site approved as a read does.

use mailcraft_model::job::{CHROME_KEYS, CHROME_MAP_ITEMS_MOST, CHROME_WAIT_MOST_MS, ChromeMapMode, ChromeTarget, ChromeWait};

use super::*;

pub(in crate::session::ai::assistant) const CHROME_SNAPSHOT: &str = "chrome_snapshot";
pub(in crate::session::ai::assistant) const CHROME_TYPE: &str = "chrome_type";
pub(in crate::session::ai::assistant) const CHROME_SELECT: &str = "chrome_select";
pub(in crate::session::ai::assistant) const CHROME_KEY: &str = "chrome_key";
pub(in crate::session::ai::assistant) const CHROME_WAIT: &str = "chrome_wait";
/// How long a wait lasts when the model doesn't say, in seconds.
const WAIT_SECONDS: u64 = 10;

/// The ways to name an element, in a tool's schema: by `ref`, by `by` (its text or label, with
/// `role`), or by `selector`.
fn target_props(by: &str, what: &str) -> serde_json::Map<String, Value> {
    let text = |d: &str| json!({"type": "string", "description": d});
    let mut props = serde_json::Map::new();
    props.insert("tab".into(), json!({"type": "integer", "minimum": 1, "description": "The tab's number (the tab used last when not said)"}));
    props.insert("ref".into(), text("The element's ref from chrome_snapshot (e5): best"));
    props.insert(by.into(), text(what));
    props.insert("role".into(), text("With it: the element's role in the map (button, link, row, textbox…)"));
    props.insert("selector".into(), text("Or: a CSS selector"));
    props
}

fn schema(mut props: serde_json::Map<String, Value>, extra: Value, required: &[&str]) -> Value {
    if let Value::Object(more) = extra {
        props.extend(more);
    }
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

/// The page map's tools, as the model is told them.
pub(super) fn tools(approve: &str) -> [AiTool; 6] {
    let tool = |name: &str, description: String, schema: Value| AiTool { name: name.into(), description, schema };
    let tab = json!({"type": "integer", "minimum": 1, "description": "The tab's number (the tab used last when not said)"});
    [
        tool(
            CHROME_SNAPSHOT,
            format!(
                "Take a tab's page map: what a person can act on (links, buttons, fields, list rows, other controls), in reading order, each with a ref (e5) to act on and its state. `mode` text adds headings and text, for reading. Refs hold until the page goes elsewhere or the map is taken again. {approve} Example: {{\"tab\": 12}}."
            ),
            json!({"type": "object", "properties": {
                "tab": tab,
                "mode": {"type": "string", "enum": ["interactive", "text"]},
                "within": {"type": "string", "description": "Only inside this element: a ref or a CSS selector"},
                "max": {"type": "integer", "minimum": 1, "maximum": CHROME_MAP_ITEMS_MOST, "description": "The most items (300 when not said)"}},
                "additionalProperties": false}),
        ),
        tool(
            CHROME_CLICK,
            format!(
                "Click an element of a tab's page as a person's pointer does: by `ref` from chrome_snapshot, by its `text` (and `role`), or by a CSS `selector`. Says what changed: the address, new tabs, the page map's items added and removed, with refs. A form's submit button submits the form as AI settings say: on approved sites unasked, or once the person approves a card naming the button (a form sending to another site has that site approved first), or never. Never a password or file field, a form's reset, or a link to another site, a new window or a download: go elsewhere with chrome_navigate, move files with chrome_download and chrome_upload. {approve} Example: {{\"tab\": 12, \"ref\": \"e5\"}}."
            ),
            schema(target_props("text", "Or: the element's text or name"), json!({}), &[]),
        ),
        tool(
            CHROME_TYPE,
            format!(
                "Type text into a field or editable area of a tab's page, in place of what it holds: by `ref`, by its label (`field`) or `selector`. Never a password field; nothing is submitted. {approve} Example: {{\"tab\": 12, \"ref\": \"e7\", \"text\": \"invoice 4471\"}}."
            ),
            schema(target_props("field", "Or: the field's label"), json!({"text": {"type": "string"}}), &["text"]),
        ),
        tool(
            CHROME_SELECT,
            format!(
                "Choose an option of a select in a tab's page, by its text or value: the select by `ref`, label (`field`) or `selector`. {approve} Example: {{\"tab\": 12, \"ref\": \"e9\", \"option\": \"Archive\"}}."
            ),
            schema(target_props("field", "Or: the select's label"), json!({"option": {"type": "string"}}), &["option"]),
        ),
        tool(
            CHROME_KEY,
            format!(
                "Press a key in a tab's page, on the focused element or on `ref` (focused first): Enter, Escape, Tab or an arrow. Enter in a form's field submits the form, as chrome_click on its submit button does. {approve} Example: {{\"tab\": 12, \"ref\": \"e3\", \"key\": \"Enter\"}}."
            ),
            json!({"type": "object", "properties": {
                "tab": tab,
                "key": {"type": "string", "enum": CHROME_KEYS},
                "ref": {"type": "string", "description": "The element's ref from chrome_snapshot"}},
                "required": ["key"], "additionalProperties": false}),
        ),
        tool(
            CHROME_WAIT,
            format!(
                "Wait in a tab, at most `seconds` (10 when not said, at most 30), for one thing: `text` to appear, `gone` text to go (a \"Please wait\"), an element (`ref` or `selector`) to appear, the address to change (`url_changes`) or hold `url_has`, or the page to load (`load`). Use it after anything that loads. {approve} Example: {{\"tab\": 12, \"gone\": \"Loading\"}}."
            ),
            json!({"type": "object", "properties": {
                "tab": tab,
                "text": {"type": "string"}, "gone": {"type": "string"}, "ref": {"type": "string"}, "selector": {"type": "string"},
                "url_changes": {"type": "boolean"}, "url_has": {"type": "string"}, "load": {"type": "boolean"},
                "seconds": {"type": "integer", "minimum": 1, "maximum": CHROME_WAIT_MOST_MS / 1000}},
                "additionalProperties": false}),
        ),
    ]
}

/// The call's string `key`, trimmed, when it gives one.
fn given(call: &AiToolCall, key: &str) -> Option<String> {
    call.input.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// The element `call` names: by `ref`, by `by` (and `role`), or by `selector`, exactly one.
fn target_of(call: &AiToolCall, by: &str) -> Result<ChromeTarget, String> {
    let role = given(call, "role").map(|r| r.to_ascii_lowercase());
    let target = match (given(call, "ref"), given(call, by), given(call, "selector")) {
        (Some(r), None, None) => ChromeTarget::reference(r.trim_start_matches('@')),
        (None, Some(text), None) => ChromeTarget::text(&text, role.as_deref()),
        (None, None, Some(selector)) => ChromeTarget::selector(&selector),
        _ => return Err(format!("give one of `ref` (from chrome_snapshot), `{by}` or `selector`")),
    };
    target.ok().then_some(target).ok_or_else(|| format!("`ref` is a ref from chrome_snapshot (e5); `{by}` one line; `role` one word"))
}

/// What a wait `call` waits for, and how long, in milliseconds.
fn wait_of(call: &AiToolCall) -> Result<(ChromeWait, u32), String> {
    let flag = |k: &str| call.input.get(k).and_then(Value::as_bool).unwrap_or(false);
    let mut asked = Vec::new();
    if let Some(text) = given(call, "text") {
        asked.push(ChromeWait::Text { text });
    }
    if let Some(text) = given(call, "gone") {
        asked.push(ChromeWait::Gone { text });
    }
    if let Some(r) = given(call, "ref") {
        asked.push(ChromeWait::Element { target: ChromeTarget::reference(r.trim_start_matches('@')) });
    }
    if let Some(s) = given(call, "selector") {
        asked.push(ChromeWait::Element { target: ChromeTarget::selector(&s) });
    }
    if let Some(text) = given(call, "url_has") {
        asked.push(ChromeWait::UrlContains { text });
    }
    if flag("url_changes") {
        asked.push(ChromeWait::UrlChanges {});
    }
    if flag("load") {
        asked.push(ChromeWait::Load {});
    }
    let [until] = <[ChromeWait; 1]>::try_from(asked)
        .map_err(|_| "wait for one thing: `text`, `gone`, `ref`, `selector`, `url_changes`, `url_has` or `load`")?;
    let seconds = call.input.get("seconds").and_then(Value::as_u64).unwrap_or(WAIT_SECONDS).clamp(1, u64::from(CHROME_WAIT_MOST_MS / 1000));
    Ok((until, u32::try_from(seconds * 1000).unwrap_or(CHROME_WAIT_MOST_MS)))
}

/// What a call to one of the page map's tools asks Chrome, in tab `tab` on `host`; none for
/// another tool.
pub(super) fn op_of(call: &AiToolCall, tab: u32, host: String) -> Option<Result<ChromeOp, String>> {
    let op = match call.name.as_str() {
        CHROME_SNAPSHOT => {
            let mode = match given(call, "mode").as_deref() {
                None | Some("interactive") => ChromeMapMode::Interactive,
                Some("text") => ChromeMapMode::Text,
                Some(_) => return Some(Err("`mode` is interactive or text".into())),
            };
            let within = given(call, "within").map(|w| {
                let w = w.trim_start_matches('@');
                if mailcraft_model::job::chrome_ref_ok(w) { ChromeTarget::reference(w) } else { ChromeTarget::selector(w) }
            });
            let most = call
                .input
                .get("max")
                .and_then(Value::as_u64)
                .map(|m| u16::try_from(m.clamp(1, u64::from(CHROME_MAP_ITEMS_MOST))).unwrap_or(CHROME_MAP_ITEMS_MOST));
            Ok(ChromeOp::Snapshot { tab, host, mode, within, most })
        }
        CHROME_CLICK => target_of(call, "text").map(|target| ChromeOp::Click { tab, host, target }),
        CHROME_TYPE => target_of(call, "field").and_then(|target| {
            let text = call.input.get("text").and_then(Value::as_str).ok_or("give `text`: what to type")?.to_string();
            Ok(ChromeOp::Type { tab, host, target, text })
        }),
        CHROME_SELECT => target_of(call, "field").and_then(|target| {
            let option = given(call, "option").ok_or("give `option`: the option's text or value")?;
            Ok(ChromeOp::Select { tab, host, target, option })
        }),
        CHROME_KEY => {
            let key = given(call, "key").unwrap_or_default();
            let target = given(call, "ref").map(|r| ChromeTarget::reference(r.trim_start_matches('@')));
            Ok(ChromeOp::Key { tab, host, key, target })
        }
        CHROME_WAIT => wait_of(call).map(|(until, timeout_ms)| ChromeOp::Wait { tab, host, until, timeout_ms }),
        _ => return None,
    };
    Some(op)
}
