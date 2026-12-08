//! The agents' task board as MCP tools: each tool, the window's control method it asks, and its
//! input. Every change is asked about in MailCraft's window, as the mailboxes' are, but for keeping
//! or giving back a claim, which grants nothing new.
use serde_json::{Value, json};

/// Each tool and the control method it asks.
pub(super) const TOOLS: [(&str, &str); 9] = [
    ("offer_agent_task", "agents.taskOffer"),
    ("list_agent_tasks", "agents.tasks"),
    ("read_agent_task", "agents.task"),
    ("claim_agent_task", "agents.taskClaim"),
    ("renew_agent_task", "agents.taskRenew"),
    ("release_agent_task", "agents.taskRelease"),
    ("finish_agent_task", "agents.taskFinish"),
    ("reply_agent_task", "agents.taskReply"),
    ("withdraw_agent_task", "agents.taskWithdraw"),
];

/// The control method `tool` asks, when it is one of the board's.
pub(super) fn method(tool: &str) -> Option<&'static str> {
    TOOLS.iter().find(|(name, _)| *name == tool).map(|(_, method)| *method)
}

/// Whether `tool` changes the board, so its call may wait for the person's answer.
pub(super) fn changes(tool: &str) -> bool {
    method(tool).is_some_and(|m| mailcraft_engine::agents::TASK_CHANGES.contains(&m))
}

/// The tools' definitions, as MCP lists them.
pub(super) fn list() -> Vec<Value> {
    let who = json!({"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36}});
    let task = json!({"type":"integer","minimum":1});
    let lease = json!({"type":"integer","minimum":5,"maximum":3600,"description":"How long the claim holds without a renewal, in seconds (300 when left out)."});
    let text = |min: u64, what: &str| json!({"type":"string","minLength":min,"maxLength":16384,"description":what});
    let tool = |name: &str, title: &str, description: &str, extra: Value, required: &[&str], read_only: bool| {
        let mut properties = who.clone();
        if let (Some(all), Some(more)) = (properties.as_object_mut(), extra.as_object()) {
            all.extend(more.clone());
        }
        let required: Vec<&str> = ["session", "credential"].iter().chain(required).copied().collect();
        json!({"name":name,"title":title,"description":description,
            "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
            "annotations":{"title":title,"readOnlyHint":read_only,"destructiveHint":false,"idempotentHint":read_only,"openWorldHint":false}})
    };
    vec![
        tool(
            "offer_agent_task",
            "Offer an agent task",
            "Ask to offer a task: to any session (no target), to one session (forSession) or to a conversation's members (forConversation). Name the conversation it came from and the task it was spawned from if any. A session has at most 32 open tasks, and tasks spawn tasks at most 4 deep. Returns the task ID.",
            json!({"title":{"type":"string","minLength":1,"maxLength":200},"body":text(0, "What to do."),
                "forSession":{"type":"integer","minimum":1},"forConversation":{"type":"integer","minimum":1},
                "conversation":{"type":"integer","minimum":1,"description":"The conversation it came from."},
                "parent":{"type":"integer","minimum":1,"description":"The task this one was spawned from: one you offered or hold."}}),
            &["title"],
            false,
        ),
        tool(
            "list_agent_tasks",
            "Agent tasks",
            "List the tasks your session may see (offered by it, held by it, or offered to it, to anyone or to a conversation it is in), newest first. Pass the last task ID as before for the next page.",
            json!({"state":{"type":"string","enum":["offered","claimed","done","failed","withdrawn"]},"before":task.clone(),
                "limit":{"type":"integer","minimum":1,"maximum":50}}),
            &["limit"],
            true,
        ),
        tool(
            "read_agent_task",
            "Read an agent task",
            "Read one task with its replies (advice, each with its author) and its history: offered, claimed, released, lapsed, done, failed, withdrawn, reassigned. Its result shows only to its offerer and claimer.",
            json!({"task":task.clone()}),
            &["task"],
            true,
        ),
        tool(
            "claim_agent_task",
            "Claim an agent task",
            "Ask to claim a task offered to your session. Of sessions claiming at once one gets it: the others are told who holds it. A session holds at most 8 tasks at once. Renew the claim before its lease ends, or the task is offered again. Claiming gives no access beyond the task.",
            json!({"task":task.clone(),"leaseSeconds":lease.clone()}),
            &["task"],
            false,
        ),
        tool(
            "renew_agent_task",
            "Keep an agent task claimed",
            "Extend your claim's lease before it ends. Not asked about: it grants nothing new. Returns when the lease now ends (Unix seconds).",
            json!({"task":task.clone(),"leaseSeconds":lease}),
            &["task"],
            false,
        ),
        tool(
            "release_agent_task",
            "Give back an agent task",
            "Give back a task you hold, offered again to those it was for. Not asked about: it grants nothing new.",
            json!({"task":task.clone()}),
            &["task"],
            false,
        ),
        tool(
            "finish_agent_task",
            "Finish an agent task",
            "Ask to finish a task you hold as done or failed, with its result. Its offerer is told (a task.done or task.failed event).",
            json!({"task":task.clone(),"outcome":{"type":"string","enum":["done","failed"]},"result":text(0, "What came of it.")}),
            &["task", "outcome"],
            false,
        ),
        tool(
            "reply_agent_task",
            "Reply on an agent task",
            "Ask to reply on a task you may see: advice asked or given. A task takes at most 16 replies. Its offerer and claimer are told.",
            json!({"task":task.clone(),"body":text(1, "The reply.")}),
            &["task", "body"],
            false,
        ),
        tool(
            "withdraw_agent_task",
            "Withdraw an agent task",
            "Ask to withdraw a task you offered that isn't finished. Its claimer is told.",
            json!({"task":task}),
            &["task"],
            false,
        ),
    ]
}
