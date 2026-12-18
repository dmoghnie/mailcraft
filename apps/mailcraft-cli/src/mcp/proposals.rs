//! Proposals as MCP tools (design G, section 4): `propose_command` asks MailCraft's window to run a
//! command without waiting on the person, and answers at once with the proposal's id;
//! `get_proposal` reads what came of it (waiting up to `waitMs` for an answer, the CLI asking
//! again every half second), `withdraw_proposal` takes it back, and `list_proposals` lists them.
//! `execute_command` still waits, as before. With MailCraft closed, a proposal starts it as a
//! command does; reading one then answers `gone` (its window is where proposals are kept), and
//! starts nothing.

use super::*;

/// Each tool and the window's control method it asks.
pub(super) const TOOLS: [(&str, &str); 4] = [
    ("propose_command", "engine.propose"),
    ("get_proposal", "engine.proposal"),
    ("withdraw_proposal", "engine.withdraw"),
    ("list_proposals", "engine.proposals"),
];
/// The tool that may wait for a proposal's answer.
pub(super) const GET: &str = "get_proposal";
/// The longest `get_proposal` waits, in milliseconds: under the clients' own time limits.
pub(super) const WAIT_MOST: u64 = 50_000;
/// How often a proposal waited on is read again.
const POLL: Duration = Duration::from_millis(500);
/// The longest proposal id sent on.
const ID_MOST: usize = 40;

/// The control method `tool` asks, when it is one of the proposals'.
pub(super) fn method(tool: &str) -> Option<&'static str> {
    TOOLS.iter().find(|(name, _)| *name == tool).map(|(_, method)| *method)
}

/// What `tool` sends its control method, from `args`.
pub(super) fn params(tool: &str, args: &Value) -> Value {
    let id = || args.get("proposal").and_then(Value::as_str).unwrap_or_default().chars().take(ID_MOST).collect::<String>();
    match tool {
        "propose_command" => json!({
            "command": args.get("command").and_then(Value::as_str).unwrap_or_default(),
            "params": args.get("params").cloned().unwrap_or_else(|| json!({})),
        }),
        "get_proposal" | "withdraw_proposal" => json!({"proposal": id()}),
        _ => json!({}),
    }
}

/// What a proposal tool answers with no MailCraft open: there is no record of any proposal then.
/// None for `propose_command`, which starts MailCraft as a command does.
pub(super) fn without_window(tool: &str, args: &Value) -> Option<Result<Value, String>> {
    let id = args.get("proposal").and_then(Value::as_str).unwrap_or_default().chars().take(ID_MOST).collect::<String>();
    match tool {
        "get_proposal" | "withdraw_proposal" => Some(Ok(json!({"proposal": id, "state": "gone",
            "error": "MailCraft isn't open: proposals are kept only while its window is, so this one is gone"}))),
        "list_proposals" => Some(Ok(json!({"proposals": []}))),
        _ => None,
    }
}

/// Whether a proposal's answer still waits for the person.
fn undecided(v: &Value) -> bool {
    matches!(v.get("state").and_then(Value::as_str), Some("waiting" | "running"))
}

/// The tools' definitions, as MCP lists them.
pub(super) fn list() -> Vec<Value> {
    let id = json!({"type": "string", "minLength": 1, "maxLength": ID_MOST, "description": "The proposal's id, as propose_command gave it."});
    let read = |name: &str, title: &str, description: &str, schema: Value| {
        json!({"name": name, "title": title, "description": description, "inputSchema": schema,
            "annotations": {"title": title, "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false}})
    };
    vec![
        json!({
            "name": "propose_command",
            "title": "Propose a MailCraft command",
            "description": "Propose one of MailCraft's commands (list_commands has them) without waiting for the user's answer: it returns a proposal id at once, with state \"waiting\" (or \"ran\" where the user always allows that change). Read what came of it with get_proposal. The user answers in MailCraft's window whenever they choose, within a day; proposals are kept only while MailCraft is open.",
            "inputSchema": {"type": "object", "properties": {
                "command": {"type": "string", "description": "The command's id (`mail.flag`, `task.create`…)."},
                "params": {"type": "object", "description": "Its params, as list_commands describes them. Name the messages it acts on in `keys`."}
            }, "required": ["command"], "additionalProperties": false},
            "annotations": {"title": "Propose a MailCraft command", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true},
        }),
        read(
            "get_proposal",
            "What came of a proposal",
            "A proposal's state: waiting, running, ran (with the command's result), denied, failed, expired, withdrawn, or gone (MailCraft closed since, or it was decided over a day ago). With waitMs, waits up to that long (at most 50000) for the user's answer.",
            json!({"type": "object", "properties": {
                "proposal": id.clone(),
                "waitMs": {"type": "integer", "minimum": 0, "maximum": WAIT_MOST, "description": "How long to wait for an answer, in milliseconds (none: answer at once)."}
            }, "required": ["proposal"], "additionalProperties": false}),
        ),
        json!({
            "name": "withdraw_proposal",
            "title": "Withdraw a proposal",
            "description": "Take back a proposal still waiting for the user: nothing of it runs. One already answered keeps its answer, which this returns.",
            "inputSchema": {"type": "object", "properties": {"proposal": id}, "required": ["proposal"], "additionalProperties": false},
            "annotations": {"title": "Withdraw a proposal", "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
        }),
        read(
            "list_proposals",
            "Proposals",
            "The proposals MailCraft keeps, newest first, each with its command and state.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        ),
    ]
}

impl MailTools {
    /// `get_proposal`'s answer `first`, read again till the user answered, `waitMs` passed, or
    /// the client cancelled; gone once MailCraft's window went (proposals are kept only there).
    pub(super) fn proposal_waited(&mut self, args: &Value, first: Result<Value, String>) -> Result<Value, String> {
        let wait = Duration::from_millis(args.get("waitMs").and_then(Value::as_u64).unwrap_or(0).min(WAIT_MOST));
        let start = std::time::Instant::now();
        let mut last = first;
        let ask = params(GET, args);
        while last.as_ref().is_ok_and(undecided) && start.elapsed() + POLL <= wait {
            if self.cancelled.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(POLL);
            let cancelled = self.cancelled.clone();
            match self.find_window() {
                Ok(Some(w)) => last = Self::ask_window(w, &cancelled, "engine.proposal", ask.clone()),
                // MailCraft closed meanwhile: the proposal went with its window.
                Ok(None) => return without_window(GET, args).unwrap_or(last),
                Err(_) => break,
            }
        }
        last
    }
}
