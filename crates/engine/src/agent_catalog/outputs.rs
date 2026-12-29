//! What each of the agents' reading tools answers, as a JSON schema (MCP's `outputSchema`):
//! every key at the top named, and the items of its lists as far as they're the same for every
//! one. An answer is always an object, as MCP's `structuredContent` must be.

use serde_json::{Value, json};

/// An object with these `props`, the `required` ones, and no other keys.
fn exactly(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

/// A list of `items`.
fn list(items: Value) -> Value {
    json!({"type": "array", "items": items})
}

fn string() -> Value {
    json!({"type": "string"})
}

fn integer() -> Value {
    json!({"type": "integer"})
}

fn boolean() -> Value {
    json!({"type": "boolean"})
}

/// Any object: one whose keys vary from one to another.
fn any_object() -> Value {
    json!({"type": "object"})
}

/// The opaque cursor of the next page, when there's one: of the tools that page several lists
/// together, and of a folder's mail, a search and the tasks (which take `offset` too).
fn next_cursor() -> Value {
    json!({"type": "string", "description": "Pass it back as `cursor` for the next page; absent on the last."})
}

/// A message as the lists give it (`agent_summary`).
fn summary_props() -> serde_json::Map<String, Value> {
    let v = json!({
        "key": string(),
        "account": string(),
        "folder": string(),
        "folderName": string(),
        "date": integer(),
        "when": string(),
        "from": string(),
        "to": string(),
        "cc": string(),
        "subject": string(),
        "preview": string(),
        "unread": boolean(),
        "flagged": boolean(),
        "attachments": boolean(),
    });
    v.as_object().cloned().unwrap_or_default()
}

fn summary() -> Value {
    let props = Value::Object(summary_props());
    json!({"type": "object", "properties": props, "required": ["key", "account", "folder", "subject"]})
}

pub(crate) fn list_accounts() -> Value {
    exactly(json!({"accounts": list(any_object())}), &["accounts"])
}

pub(crate) fn list_messages() -> Value {
    exactly(
        json!({"account": string(), "folder": string(), "total": integer(), "messages": list(summary()), "nextCursor": next_cursor()}),
        &["account", "folder", "total", "messages"],
    )
}

pub(crate) fn search_mail() -> Value {
    exactly(
        json!({
            "query": string(),
            "found": integer(),
            "messages": list(summary()),
            "textsRead": integer(),
            "textsNotRead": integer(),
            "searchIndex": any_object(),
            "note": string(),
            "nextCursor": next_cursor(),
        }),
        &["query", "found", "messages", "textsRead", "textsNotRead"],
    )
}

/// A message as `read_message` gives it: its keys.
fn message_props() -> serde_json::Map<String, Value> {
    let mut props = summary_props();
    for (k, v) in [
        ("downloaded", boolean()),
        ("text", string()),
        // Downloaded, its files; else whether it has any.
        ("attachments", json!({"type": ["array", "boolean"], "items": file()})),
        // Downloaded alone: where replies go, and who else it went to.
        ("bcc", string()),
        ("replyTo", string()),
        // Its place in a conversation: the last two absent where the server didn't list them.
        ("messageId", string()),
        ("inReplyTo", string()),
        ("references", list(string())),
        ("hiddenWords", json!({"type": "integer", "description": "How many words it hides from its reader; absent when few or none."})),
    ] {
        props.insert(k.into(), v);
    }
    props
}

pub(crate) fn read_message() -> Value {
    exactly(Value::Object(message_props()), &["key", "downloaded"])
}

pub(crate) fn read_messages() -> Value {
    // Each as `read_message` gives it, or its key (as it was given) and why it couldn't be read.
    let mut props = message_props();
    props.insert("key".into(), json!({}));
    props.insert("error".into(), string());
    let item = json!({"type": "object", "properties": Value::Object(props), "required": ["key"]});
    exactly(
        json!({"messages": list(item), "notRead": {"type": "array", "description": "The keys not read, for another call; absent when all were."}}),
        &["messages"],
    )
}

/// A file attached to a message, as `read_message` lists it.
fn file() -> Value {
    json!({"type": "object", "properties": {"index": integer(), "name": string(), "mime": string(), "size": integer()}, "required": ["index", "name"]})
}

pub(crate) fn list_events() -> Value {
    exactly(json!({"from": integer(), "to": integer(), "total": integer(), "events": list(any_object())}), &["from", "to", "total", "events"])
}

pub(crate) fn list_tasks() -> Value {
    let task = json!({"type": "object", "properties": {
        "uid": string(), "account": string(), "list": string(), "title": string(), "due": {"type": ["integer", "null"]}, "done": boolean(), "notes": string()
    }, "required": ["uid", "account", "title", "done"]});
    exactly(json!({"tasks": list(task), "nextCursor": next_cursor()}), &["tasks"])
}

pub(crate) fn find_people() -> Value {
    let person = json!({"type": "object", "properties": {"name": string(), "email": string()}, "required": ["email"]});
    exactly(json!({"people": list(person)}), &["people"])
}

pub(crate) fn everything_with() -> Value {
    let file = json!({"type": "object", "properties": {
        "name": string(), "size": integer(), "key": string(), "index": integer(), "date": integer(), "fromThem": boolean(), "readable": boolean()
    }, "required": ["name", "key", "index", "readable"]});
    let conversation = json!({"type": "object", "properties": {"subject": string(), "latest": integer(), "messages": list(summary())}, "required": ["subject", "messages"]});
    exactly(
        json!({
            "email": string(),
            "messages": integer(),
            "conversations": list(conversation),
            "files": list(file),
            "links": list(any_object()),
            "meetings": list(any_object()),
            "people": list(any_object()),
            "nextCursor": next_cursor(),
        }),
        &["email", "messages", "conversations", "files", "links", "meetings", "people"],
    )
}

pub(crate) fn open_loops() -> Value {
    exactly(
        json!({
            "loop": any_object(),
            "loops": list(any_object()),
            "waitingOn": list(any_object()),
            "commitments": {"type": "object", "properties": {"mine": list(any_object()), "theirs": list(any_object())}},
            "locked": boolean(),
            "nextCursor": next_cursor(),
        }),
        &["locked"],
    )
}

pub(crate) fn read_thread() -> Value {
    let mut props = summary_props();
    props.insert("downloaded".into(), boolean());
    props.insert("text".into(), string());
    let message = json!({"type": "object", "properties": Value::Object(props), "required": ["key", "downloaded", "text"]});
    exactly(
        json!({"key": string(), "subject": string(), "total": integer(), "leftOut": integer(), "messages": list(message)}),
        &["key", "subject", "total", "leftOut", "messages"],
    )
}

pub(crate) fn read_attachment() -> Value {
    exactly(
        json!({
            "key": string(),
            "index": integer(),
            "name": string(),
            "mime": string(),
            "size": integer(),
            "text": string(),
            "truncated": boolean(),
            "picture": exactly(json!({"mimeType": string(), "data": string()}), &["mimeType", "data"]),
            "scan": {"type": "boolean", "description": "A PDF with no text, as a scan is: its pages aren't given."},
            "note": string(),
        }),
        &["key", "index", "name", "mime", "size"],
    )
}
