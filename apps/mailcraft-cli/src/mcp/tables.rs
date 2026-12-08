//! The tools for a session's scratch tables: SQL in the session's own PostgreSQL schema, and
//! sharing one of its tables to read. Each asks the open window's `agents.sql…` method; all but
//! reading wait for the person to allow them.
use serde_json::{Value, json};

/// Each tool, the window's method it asks, and whether it changes something.
const TOOLS: &[(&str, &str, bool)] = &[
    ("query_agent_tables", "agents.sqlQuery", false),
    ("change_agent_tables", "agents.sqlExecute", true),
    ("share_agent_table", "agents.sqlShare", true),
    ("unshare_agent_table", "agents.sqlUnshare", true),
];

/// The window's method a table tool asks.
pub(super) fn method(tool: &str) -> Option<&'static str> {
    TOOLS.iter().find(|(name, ..)| *name == tool).map(|(_, method, _)| *method)
}

/// Whether a table tool changes something, so the person may be asked first.
pub(super) fn changes(tool: &str) -> bool {
    TOOLS.iter().any(|(name, _, changes)| *name == tool && *changes)
}

/// The tools as `tools/list` gives them.
pub(super) fn list() -> Vec<Value> {
    let schema = |extra: Value, required: &[&str]| {
        let mut properties = json!({"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36}});
        if let (Some(all), Some(more)) = (properties.as_object_mut(), extra.as_object()) {
            all.extend(more.clone());
        }
        let required: Vec<&str> = ["session", "credential"].iter().chain(required).copied().collect();
        json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
    };
    let statement = json!({
        "sql":{"type":"string","minLength":1,"maxLength":100000,"description":"One PostgreSQL statement; a second one after a semicolon is refused"},
        "timeoutMs":{"type":"integer","minimum":1,"maximum":10000,"description":"Stop it after this long. Left out, 10000"}
    });
    let share = json!({
        "table":{"type":"string","minLength":1,"maxLength":63,"description":"A table or view in your own schema, by its name"},
        "withSession":{"type":"integer","minimum":1,"description":"The session to share it with"},
        "withConversation":{"type":"integer","minimum":1,"description":"Or the conversation whose active members share it; you must be one"}
    });
    let tool = |name: &str, title: &str, description: &str, input: Value, changes: bool, destructive: bool| {
        json!({"name":name,"title":title,"description":description,"inputSchema":input,
            "annotations":{"title":title,"readOnlyHint":!changes,"destructiveHint":destructive,"idempotentHint":!destructive,"openWorldHint":false}})
    };
    vec![
        tool(
            "query_agent_tables",
            "Query agent tables",
            "Run one read-only SQL statement as your session, in a read-only transaction. Your session has a PostgreSQL schema of its own, first in the search path, with pgvector's vector type; it can read other sessions' tables only once they share them (as mc_agent_<session>.<table>). An answer has at most 500 rows and 512 KiB of text, and a statement runs at most 10 seconds: past any of them it is refused with a message naming the limit.",
            schema(statement.clone(), &["sql"]),
            false,
            false,
        ),
        tool(
            "change_agent_tables",
            "Change agent tables",
            "Ask to run one SQL statement that creates, alters, fills or drops tables in your session's own schema. Each call is a transaction of its own, kept only within your run's and your agent's scratch quotas, which count the tables' real size beside your scratch values. Functions, rules, extensions, COPY, LISTEN and NOTIFY aren't available, and nothing outside your schema can be changed.",
            schema(statement, &["sql"]),
            true,
            true,
        ),
        tool(
            "share_agent_table",
            "Share an agent table",
            "Ask to let another session, or the active members of a conversation you belong to, read one of your tables (by name: a table made again under that name is shared again). Sharing a table only ever lets others read it.",
            schema(share.clone(), &["table"]),
            true,
            false,
        ),
        tool(
            "unshare_agent_table",
            "Stop sharing an agent table",
            "Ask to take back a share made with share_agent_table: from the session's or the members' next statement, they can't read the table.",
            schema(share, &["table"]),
            true,
            false,
        ),
    ]
}
