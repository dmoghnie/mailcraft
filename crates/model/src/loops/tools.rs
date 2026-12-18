//! The agent's tools for open loops, as the model is told them. A loop's own chat (a wake) is
//! given the tools that move it on: `send_in_loop` (through the gate), `wait_in_loop`,
//! `finish_loop`, `escalate_loop`, `loop_note` and `loop_status`. Any other chat is given
//! `start_loop`, always a proposal that carries the thread approval (owner decision 1), and
//! `loop_status`. What they do is the engine's (`mailcraft_engine::loops`, and the assistant's
//! side of them).

use serde_json::{Value, json};

use super::{APPROVAL_DAYS, FOLLOW_UPS_MOST, PEOPLE_MOST, SEND_IN_LOOP};
use crate::AiTool;

pub const START_LOOP: &str = "start_loop";
pub const WAIT_IN_LOOP: &str = "wait_in_loop";
pub const FINISH_LOOP: &str = "finish_loop";
pub const ESCALATE_LOOP: &str = "escalate_loop";
pub const LOOP_NOTE: &str = "loop_note";
pub const LOOP_STATUS: &str = "loop_status";

/// The tools whose proposal sends a loop's message, a proposed loop's first one too, and with
/// it says what more may go without asking (owner decision 1): each is approved on its own card,
/// never with others (Approve all, Waiting for you).
pub const APPROVED_ALONE: [&str; 2] = [SEND_IN_LOOP, START_LOOP];

/// Whether `name` is one of the loops' tools.
pub fn is_loop_tool(name: &str) -> bool {
    matches!(name, SEND_IN_LOOP | START_LOOP | WAIT_IN_LOOP | FINISH_LOOP | ESCALATE_LOOP | LOOP_NOTE | LOOP_STATUS)
}

/// Whether `name` acts on a loop at once, unasked (it finds nothing, as a write to memory
/// doesn't): its call doesn't put off changes proposed beside it.
pub fn acts_at_once(name: &str) -> bool {
    matches!(name, SEND_IN_LOOP | WAIT_IN_LOOP | FINISH_LOOP | ESCALATE_LOOP | LOOP_NOTE)
}

fn tool(name: &str, description: &str, schema: Value) -> AiTool {
    AiTool { name: name.into(), description: description.into(), schema }
}

/// A loop's id, said for its own chat's tools: the chat's loop when not given.
fn loop_param() -> Value {
    json!({"type": "string", "description": "The loop's id (this chat's loop when not said)"})
}

/// A time a tool takes, as the person's own: a day or a day and a time.
fn when(what: &str) -> Value {
    json!({"type": "string", "description": format!("{what}: YYYY-MM-DD, or YYYY-MM-DDTHH:MM in the person's time")})
}

/// The tools a loop's own chat is given (a wake): to move it on.
pub fn wake_tools() -> Vec<AiTool> {
    let addresses = json!({"type": "array", "items": {"type": "string"}, "maxItems": PEOPLE_MOST});
    vec![
        tool(
            SEND_IN_LOOP,
            "Write the loop's next message in its conversation: by default an answer to its newest message, to whom that needs answering, under its subject. Within what the person approved for this conversation it's held in the Outbox for some minutes, then goes; anything else (other people, another conversation, past the count, Bcc, attachments) is proposed for the person to approve. Example: {\"body\": \"Hi Dana, any news on the signed contract?\"}.",
            json!({"type": "object", "properties": {
                "loop": loop_param(),
                "body": {"type": "string", "description": "Its text, as plain text (the signature is added)"},
                "to": addresses,
                "cc": addresses,
                "subject": {"type": "string", "description": "Only to change it; a first message needs one"},
                "reply_to": {"type": "string", "description": "The id of the message it answers, when not the newest"},
                "files": {"type": "array", "items": {"type": "string"}, "description": "Files make_file made in this chat, by their ids: the person approves it"},
                "forward_files": {"type": "array", "maxItems": 20, "description": "Files of messages you read, each by the message's id and the file's name: the person approves it", "items": {"type": "object", "properties": {
                    "id": {"type": "string"}, "name": {"type": "string"}, "index": {"type": "integer", "minimum": 0}}, "required": ["id", "name"]}}}, "required": ["body"]}),
        ),
        tool(
            WAIT_IN_LOOP,
            "Wait for a reply in the loop's conversation, and say when to wake if none comes: `reply_by`, the deadline the people were given, or `until`, a date to look again. A reply wakes you sooner. After send_in_loop, call it after, not before. Example: {\"reply_by\": \"2026-03-13\", \"note\": \"Asked Dana for the signed contract\"}.",
            json!({"type": "object", "properties": {
                "loop": loop_param(),
                "reply_by": when("No reply by then: you're woken to chase"),
                "until": when("Woken then, reply or not"),
                "note": {"type": "string", "description": "What it waits for, for its timeline"}}}),
        ),
        tool(
            FINISH_LOOP,
            "Close the loop: its goal met (`done`), or out of reach (`failed`), saying what it came to. Example: {\"outcome\": \"done\", \"summary\": \"Dana sent the signed contract\"}.",
            json!({"type": "object", "properties": {
                "loop": loop_param(),
                "outcome": {"type": "string", "enum": ["done", "failed"]},
                "summary": {"type": "string", "description": "What it came to, in a line"}}, "required": ["outcome", "summary"]}),
        ),
        tool(
            ESCALATE_LOOP,
            "Hand the loop to the person: what's next is theirs to decide (a question only they can answer, a request outside the goal, anything you're unsure of). Example: {\"why\": \"Dana asks for a lower price\"}.",
            json!({"type": "object", "properties": {"loop": loop_param(), "why": {"type": "string", "description": "What the person needs to decide"}}, "required": ["why"]}),
        ),
        tool(
            LOOP_NOTE,
            "Keep the loop's working notes, for its next wake: what you know and plan. They replace the notes it had. Example: {\"text\": \"Dana is away until the 12th; Lee can sign instead.\"}.",
            json!({"type": "object", "properties": {"loop": loop_param(), "text": {"type": "string", "description": "All of its notes"}}, "required": ["text"]}),
        ),
        status_tool(),
    ]
}

/// `loop_status`.
fn status_tool() -> AiTool {
    tool(
        LOOP_STATUS,
        "Read an open loop whole: its goal, state, people, what it may send, its notes and its latest timeline. With no loop named in a loop's own chat, its loop; elsewhere, the open loops listed. Example: {\"loop\": \"l0123456789\"}.",
        json!({"type": "object", "properties": {"loop": {"type": "string", "description": "The loop's id"}}}),
    )
}

/// The tools any chat but a loop's own is given: starting one, and reading them.
pub fn chat_tools() -> Vec<AiTool> {
    let addresses = json!({"type": "array", "items": {"type": "string"}, "maxItems": PEOPLE_MOST});
    vec![
        tool(
            START_LOOP,
            "Propose an open loop: a piece of work that owns an email conversation until its goal is met, worked on by MailCraft's AI as replies come and deadlines pass. Give its first message (body, to, subject; or reply_to to answer a message), or only reply_to to follow a conversation already under way. Approved, the person allows its follow-ups and answers to the same people in that conversation, up to `follow_ups` more, for `days`; anything else is asked again. Example: {\"goal\": \"Get the signed contract back from Dana\", \"to\": [\"dana@client.example\"], \"subject\": \"Contract\", \"body\": \"Hi Dana, could you sign and return the contract by Friday?\", \"reply_by\": \"2026-03-13\"}.",
            json!({"type": "object", "properties": {
                "goal": {"type": "string", "description": "What it's for, as the person would say it"},
                "body": {"type": "string", "description": "Its first message's text, as plain text"},
                "to": addresses,
                "cc": addresses,
                "subject": {"type": "string"},
                "reply_to": {"type": "string", "description": "The id of the message it answers, or of the conversation it follows"},
                "account": {"type": "string", "description": "The account it writes from (its id)"},
                "follow_ups": {"type": "integer", "minimum": 0, "maximum": FOLLOW_UPS_MOST, "description": "Messages it may send after the first without asking again (3 when not said)"},
                "days": {"type": "integer", "minimum": APPROVAL_DAYS.start(), "maximum": APPROVAL_DAYS.end(), "description": "For how many days (30 when not said)"},
                "reply_by": when("No reply by then: it chases")}, "required": ["goal"]}),
        ),
        status_tool(),
    ]
}
