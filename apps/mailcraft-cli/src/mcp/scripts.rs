//! The tools for agents' script drafts (fork issue 125): written, shared, read, reviewed,
//! proposed to the person and run, each by an agent session with its credential. Kept scripts
//! stay in MailCraft's plugin library; a draft joins it only when the person keeps it.
use serde_json::{Value, json};

/// Each tool, and the window's method it asks.
const TOOLS: [(&str, &str); 7] = [
    ("write_agent_script", "agents.scriptWrite"),
    ("share_agent_script", "agents.scriptShare"),
    ("list_agent_scripts", "agents.scripts"),
    ("read_agent_script", "agents.script"),
    ("review_agent_script", "agents.scriptReview"),
    ("propose_agent_script", "agents.scriptPropose"),
    ("run_agent_script", "agents.scriptRun"),
];

/// The window's method for a script-draft tool.
pub(super) fn method(tool: &str) -> Option<&'static str> {
    TOOLS.iter().find(|(name, _)| *name == tool).map(|(_, method)| *method)
}

/// The tools, as the client is told them.
pub(super) fn list() -> Vec<Value> {
    let who = json!({"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36}});
    let with = |fields: Value, required: &[&str]| {
        let mut properties = who.clone();
        if let (Some(all), Some(more)) = (properties.as_object_mut(), fields.as_object()) {
            all.extend(more.clone());
        }
        let mut needed = vec!["session", "credential"];
        needed.extend_from_slice(required);
        json!({"type":"object","properties":properties,"required":needed,"additionalProperties":false})
    };
    let draft = json!({"draft":{"type":"integer","minimum":1}});
    let tool = |name: &str, title: &str, description: &str, schema: Value, read_only: bool, destructive: bool| {
        json!({"name":name,"title":title,"description":description,"inputSchema":schema,
            "annotations":{"title":title,"readOnlyHint":read_only,"destructiveHint":destructive,"idempotentHint":read_only,"openWorldHint":false}})
    };
    vec![
        tool(
            "write_agent_script",
            "Write a script draft",
            "Ask to save a draft script under your session: its name, what it does, what it takes and its Rhai code (a function's body reading `params`). Set baseScript to change a kept script, or baseDraft to revise a draft you can read. Set fromMail when any of its text came from a message's content: such a draft never runs without the person seeing it. A draft changes nothing until the person keeps it.",
            with(
                json!({
                    "name":{"type":"string","pattern":"^[a-z][a-z0-9_]{0,39}$"},
                    "about":{"type":"string","minLength":1,"maxLength":500},
                    "params":{"type":"array","maxItems":8,"items":{"type":"object","properties":{"name":{"type":"string"},"about":{"type":"string"}},"required":["name"],"additionalProperties":false}},
                    "source":{"type":"string","minLength":1,"maxLength":20000},
                    "baseScript":{"type":"string","pattern":"^[a-z][a-z0-9_]{0,39}$"},
                    "baseDraft":{"type":"integer","minimum":1},
                    "fromMail":{"type":"boolean"}
                }),
                &["name", "about", "source", "fromMail"],
            ),
            false,
            false,
        ),
        tool(
            "share_agent_script",
            "Share a script draft",
            "Ask to let one other session (withSession), or every active member of a conversation you are in (withConversation), read and review your draft.",
            with(
                json!({"draft":{"type":"integer","minimum":1},"withSession":{"type":"integer","minimum":1},"withConversation":{"type":"integer","minimum":1}}),
                &["draft"],
            ),
            false,
            false,
        ),
        tool(
            "list_agent_scripts",
            "Script drafts",
            "List the drafts you wrote or that were shared with you, newest first. Pass the last draft ID as before for the next page.",
            with(json!({"before":{"type":"integer","minimum":1},"limit":{"type":"integer","minimum":1,"maximum":50}}), &["limit"]),
            true,
            false,
        ),
        tool(
            "read_agent_script",
            "Read a script draft",
            "Read one draft you can see: its code, its author, its state (draft, reviewed, proposed, kept or rejected) and its reviews.",
            with(draft.clone(), &["draft"]),
            true,
            false,
        ),
        tool(
            "review_agent_script",
            "Review a script draft",
            "Ask to review a draft shared with you: keep, change or reject, with notes. Your session is recorded as the reviewer. You can't review your own draft; a second review of yours replaces the first.",
            with(
                json!({"draft":{"type":"integer","minimum":1},"verdict":{"type":"string","enum":["keep","change","reject"]},"notes":{"type":"string","maxLength":8192}}),
                &["draft", "verdict"],
            ),
            false,
            false,
        ),
        tool(
            "propose_agent_script",
            "Propose keeping a script draft",
            "Put your own draft to the person in MailCraft's window, whole, with its reviews. Kept, it becomes a kept script with your name and its reviewers'; not, it is marked rejected. The call waits for their answer.",
            with(draft.clone(), &["draft"]),
            false,
            false,
        ),
        tool(
            "run_agent_script",
            "Run a script draft",
            "Ask to run a draft you can see, as script.run runs a script: it only reads, with the same limits and approvals. A draft from a message's content is always shown to the person first.",
            with(json!({"draft":{"type":"integer","minimum":1},"params":{"type":"object"}}), &["draft"]),
            false,
            false,
        ),
    ]
}
