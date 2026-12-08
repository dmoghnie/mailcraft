//! The `agents.sql…` methods: a session's statements on its own scratch tables, and its shares
//! of them. Their refusals say which limit or rule, so they travel as text, not a fixed code.
use crate::PGlite;
use crate::scratch::tables::{self, Grantee, Limits, Refusal};
use serde_json::{Value, json};
use std::time::Duration;

/// The methods answered here.
pub const METHODS: [&str; 4] = ["agents.sqlQuery", "agents.sqlExecute", "agents.sqlShare", "agents.sqlUnshare"];

/// The methods that run a statement, which can take the statement's time limit and more: the
/// helper runs them apart from its other requests (`unix_worker`'s statements).
pub const STATEMENTS: [&str; 2] = ["agents.sqlQuery", "agents.sqlExecute"];

/// The session a statement call names, once its credential is checked.
pub async fn admit(db: &PGlite, p: &Value) -> Result<i64, String> {
    let session = p["session"].as_i64().filter(|n| *n > 0).ok_or("Invalid session")?;
    let credential = p["credential"].as_str().ok_or("Invalid credential")?;
    crate::external::authorized_owner(db, session, credential).await.map_err(|_| Refusal::Session.to_string())?;
    Ok(session)
}

/// Whom a share names: exactly one of `withSession` and `withConversation`.
fn grantee(p: &Value) -> Result<Grantee, String> {
    let id = |key: &str| p.get(key).map(|v| v.as_i64().filter(|n| *n > 0).ok_or(format!("{key} must be a positive ID"))).transpose();
    match (id("withSession")?, id("withConversation")?) {
        (Some(session), None) => Ok(Grantee::Session(session)),
        (None, Some(conversation)) => Ok(Grantee::Conversation(conversation)),
        _ => Err("Name exactly one of withSession and withConversation.".into()),
    }
}

fn limits(p: &Value) -> Result<Limits, String> {
    let most = Limits::default();
    let time = match p.get("timeoutMs") {
        None => most.time,
        Some(v) => v
            .as_u64()
            .filter(|ms| (1..=u64::try_from(most.time.as_millis()).unwrap_or(u64::MAX)).contains(ms))
            .map(Duration::from_millis)
            .ok_or_else(|| Refusal::Invalid("The time limit must be between 1 and 10000 ms.").to_string())?,
    };
    Ok(Limits { time, ..most })
}

/// Answer one of [`METHODS`]; `None` for any other method.
pub async fn call(db: &PGlite, method: &str, p: &Value) -> Option<Result<Value, String>> {
    if !METHODS.contains(&method) {
        return None;
    }
    Some(answer(db, method, p).await)
}

async fn answer(db: &PGlite, method: &str, p: &Value) -> Result<Value, String> {
    let session = p["session"].as_i64().filter(|n| *n > 0).ok_or("Invalid session")?;
    let credential = p["credential"].as_str().ok_or("Invalid credential")?;
    if method == "agents.sqlQuery" || method == "agents.sqlExecute" {
        let sql = p["sql"].as_str().ok_or("Invalid statement")?;
        let limits = limits(p)?;
        let answer = if method == "agents.sqlQuery" {
            tables::query(db, session, credential, sql, limits).await
        } else {
            tables::execute(db, session, credential, sql, limits).await
        };
        let answer = answer.map_err(|refusal| refusal.to_string())?;
        return Ok(json!({"columns":answer.columns,"rows":answer.rows,"command":answer.command}));
    }
    let table = p["table"].as_str().ok_or("Invalid table name")?;
    let with = grantee(p)?;
    let refused = |_| {
        "The share was refused: name a table or view in your own schema, and a session that exists or a conversation you are an active member of (at most 256 shares)."
            .to_owned()
    };
    if method == "agents.sqlShare" {
        let added = tables::share(db, session, credential, table, with).await.map_err(refused)?;
        Ok(json!({"table":table,"shared":true,"added":added}))
    } else {
        let removed = tables::unshare(db, session, credential, table, with).await.map_err(refused)?;
        Ok(json!({"table":table,"shared":false,"removed":removed}))
    }
}
