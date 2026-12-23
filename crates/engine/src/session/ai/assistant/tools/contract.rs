//! The tools' contracts made tight as they're told the model: no field past those a schema
//! names (`additionalProperties: false`), and a call as an example in each description, so a
//! small model calls them as they're meant to be called. The ids in the examples are made up,
//! in the tools' own form (a message's `m` and ten hex digits).

use mailcraft_model::AiTool;
use serde_json::json;

/// A call to `tool` as an example, as JSON; none for one that takes nothing.
fn example(tool: &str) -> Option<&'static str> {
    Some(match tool {
        "list_folders" => r#"{"account": "work"}"#,
        "find_messages" => r#"{"query": "invoice march from:anna", "folder": "inbox", "limit": 20}"#,
        "grep_messages" => r#"{"pattern": "INV-\\d+", "query": "received:this year"}"#,
        "read_message" => r#"{"id": "m0123456789"}"#,
        "find_events" => r#"{"query": "attendee:zoe", "when": "upcoming"}"#,
        "find_people" => r#"{"query": "Zoe"}"#,
        "find_tasks" | "find_notes" => r#"{"query": "storyboard", "limit": 10}"#,
        "move_messages" => r#"{"ids": ["m0123456789"], "folder": "archive"}"#,
        "create_folder" => r#"{"name": "Receipts", "parent": "inbox"}"#,
        "add_rule" => {
            r#"{"name": "Receipts", "account": "work", "where": {"if": "from", "op": "endsWith", "value": "shop.example"}, "actions": [{"do": "moveTo", "value": "Receipts"}]}"#
        }
        "list_rules" => r#"{"account": "work"}"#,
        "change_rule" => r#"{"id": "r0123456789", "on": false}"#,
        "delete_rule" => r#"{"id": "r0123456789"}"#,
        "delete_messages" => r#"{"ids": ["m0123456789", "m9876543210"]}"#,
        "mark_messages" => r#"{"ids": ["m0123456789"], "read": true, "flagged": false}"#,
        "categorize_messages" => r#"{"ids": ["m0123456789"], "category": "Clients", "on": true}"#,
        "follow_up_messages" => r#"{"ids": ["m0123456789"], "due": "tomorrow", "reminder": "2026-03-12T09:00"}"#,
        "write_message" => r#"{"reply_to": "m0123456789", "body": "Thursday at 2 works for me."}"#,
        "add_event" => r#"{"summary": "Storyboard review", "start": "2026-03-12T14:00", "end": "2026-03-12T15:00", "reminder": 15}"#,
        "change_event" => r#"{"id": "e0123456789", "start": "2026-03-13T10:00"}"#,
        "add_person" => r#"{"name": "Zoe Park", "emails": "zoe@studio.example", "organization": "Studio"}"#,
        "change_person" => r#"{"id": "p0123456789", "phones": "+44 20 7946 0000"}"#,
        "add_task" => r#"{"title": "Send the revised frames", "due": "2026-03-11", "priority": "high"}"#,
        "change_task" => r#"{"id": "t0123456789", "done": true}"#,
        "add_note" => r#"{"text": "Screening room\nBooked from 2 pm on Thursday"}"#,
        "change_note" => r#"{"id": "n0123456789", "text": "Screening room\nMoved to 3 pm"}"#,
        "delete_items" => r#"{"ids": ["t0123456789", "n0123456789"]}"#,
        "find_deals" => r#"{"query": "Acme", "stage": "open"}"#,
        "add_deal" => r#"{"title": "Acme rebrand", "value": "12500.00", "conversation": "m0123456789"}"#,
        "change_deal" => r#"{"deal": "d0123456789", "stage": "won"}"#,
        "link_deal" => r#"{"deal": "d0123456789", "ids": ["t0123456789", "m0123456789"]}"#,
        "keep_script" => {
            r#"{"name": "waiting_on_me", "about": "Mail waiting on an answer", "params": [{"name": "days", "about": "How many days old at least", "kind": "integer"}], "script": "params.days"}"#
        }
        "inspect-script" => r#"{"name": "waiting_on_me"}"#,
        "check_script" => r#"{"script": "let n = find_messages(#{query: \"is:unread\"}).total;\nn"}"#,
        "update_plan" => {
            r#"{"items": [{"text": "Find the March invoices", "state": "done"}, {"text": "Draft the reminders", "state": "in_progress"}]}"#
        }
        "change_instructions" => r#"{"text": "Sign off as Sam. Quotes go out in euros.", "account": "work"}"#,
        "propose_agent" => {
            r#"{"name": "Invoices", "about": "Files invoices, says which are unpaid", "instructions": "File each invoice by its sender, and say which are unpaid.", "accounts": ["work"], "schedule": {"cron": "0 9 * * 1-5", "job": "File the invoices that came in"}}"#
        }
        _ => return None,
    })
}

/// `tool` as the model is told it: nothing past what its schema names, and an example.
pub(in crate::session::ai::assistant) fn tightened(tool: AiTool) -> AiTool {
    let mut tool = tool;
    if let Some(schema) = tool.schema.as_object_mut()
        && schema.get("type").and_then(|t| t.as_str()) == Some("object")
    {
        schema.entry("additionalProperties").or_insert(json!(false));
    }
    if !tool.description.contains("Example:")
        && let Some(e) = example(&tool.name)
    {
        tool.description = format!("{} Example: {e}.", tool.description.trim_end());
    }
    tool
}
