//! Agents' script drafts over the desktop channel: written, shared, read, reviewed and proposed
//! by an authenticated session; kept or rejected by the window alone (`local.scriptSettle`).
use crate::PGlite;
use crate::scripts::{self, Draft, NewDraft, Target};
use serde_json::{Value, json};

const FAILED: &str = "The storage request failed. Check the session credential, arguments and quota.";

/// A draft as the channel sends it.
fn draft_json(d: &Draft) -> Value {
    let person = |p: &scripts::Person| json!({"session":p.session,"agent":p.agent,"run":p.run});
    json!({
        "id": d.id, "author": person(&d.author), "name": d.name, "about": d.about,
        "params": serde_json::from_str::<Value>(&d.params).unwrap_or_else(|_| json!([])),
        "source": d.source, "baseScript": d.base_script, "baseRevision": d.base_revision, "baseDraft": d.base_draft, "state": d.state, "fromMail": d.from_mail,
        "reviews": d.reviews.iter().map(|r| json!({"id":r.id,"reviewer":person(&r.reviewer),"verdict":r.verdict,"notes":r.notes})).collect::<Vec<_>>(),
    })
}

/// The window's answer to a proposed draft: `kept` true or false, or null when the person never
/// answered (the draft is open again).
pub(super) async fn settle(db: &PGlite, p: &Value) -> Result<Value, &'static str> {
    let draft = p["draft"].as_i64().filter(|n| *n > 0).ok_or("Invalid identifier")?;
    let kept = match p.get("kept") {
        Some(Value::Null) => None,
        Some(Value::Bool(kept)) => Some(*kept),
        _ => return Err("Invalid decision"),
    };
    scripts::local_settle(db, draft, kept).await.map_err(|_| "The draft isn't waiting for an answer")?;
    Ok(Value::Null)
}

/// An `agents.script…` method for the authenticated `session`, or `None` when it's another.
pub(super) async fn call(db: &PGlite, method: &str, session: i64, token: &str, p: &Value) -> Option<Result<Value, &'static str>> {
    let id = |k: &str| p[k].as_i64().filter(|n| *n > 0).ok_or("Invalid identifier");
    Some(match method {
        "agents.scriptWrite" => write(db, session, token, p).await,
        "agents.scriptShare" => share(db, session, token, p).await,
        "agents.scripts" => list(db, session, token, p).await,
        "agents.script" => match id("draft") {
            Ok(draft) => scripts::read(db, session, token, draft).await.map(|d| json!({"draft":draft_json(&d)})).map_err(|_| FAILED),
            Err(e) => Err(e),
        },
        "agents.scriptReview" => review(db, session, token, p).await,
        "agents.scriptPropose" => match id("draft") {
            Ok(draft) => scripts::propose(db, session, token, draft).await.map(|d| json!({"draft":draft_json(&d)})).map_err(|_| FAILED),
            Err(e) => Err(e),
        },
        _ => return None,
    })
}

async fn write(db: &PGlite, session: i64, token: &str, p: &Value) -> Result<Value, &'static str> {
    let text = |k: &str| p[k].as_str().ok_or("Invalid text argument");
    let optional = |k: &str| p.get(k).filter(|v| !v.is_null());
    let base_script = optional("baseScript").map(|v| v.as_str().ok_or("Invalid script name")).transpose()?;
    // Set by the window, never by the agent: the desktop app overwrites what an agent sends.
    let base_revision = optional("baseRevision").map(|v| v.as_str().ok_or("Invalid revision")).transpose()?;
    let base_draft = optional("baseDraft").map(|v| v.as_i64().filter(|n| *n > 0).ok_or("Invalid identifier")).transpose()?;
    let params = match optional("params") {
        None => "[]".to_owned(),
        Some(list) if list.is_array() => serde_json::to_string(list).map_err(|_| "Invalid parameters")?,
        Some(_) => return Err("Invalid parameters"),
    };
    let draft = NewDraft {
        name: text("name")?,
        about: text("about")?,
        params: &params,
        source: text("source")?,
        base_script,
        base_revision,
        base_draft,
        from_mail: p["fromMail"].as_bool().ok_or("Say whether its text came from a message (fromMail)")?,
    };
    let id = scripts::write(db, session, token, &draft).await.map_err(|_| FAILED)?;
    Ok(json!({"draft":id}))
}

async fn share(db: &PGlite, session: i64, token: &str, p: &Value) -> Result<Value, &'static str> {
    let draft = p["draft"].as_i64().filter(|n| *n > 0).ok_or("Invalid identifier")?;
    let positive = |k: &str| p.get(k).map(|v| v.as_i64().filter(|n| *n > 0).ok_or("Invalid identifier")).transpose();
    let with = match (positive("withSession")?, positive("withConversation")?) {
        (Some(other), None) => Target::Session(other),
        (None, Some(group)) => Target::Conversation(group),
        _ => return Err("Share with one session (withSession) or one conversation (withConversation)"),
    };
    scripts::share(db, session, token, draft, with).await.map_err(|_| FAILED)?;
    Ok(json!({"draft":draft,"shared":true}))
}

async fn list(db: &PGlite, session: i64, token: &str, p: &Value) -> Result<Value, &'static str> {
    let before = p.get("before").map(|v| v.as_i64().filter(|n| *n > 0).ok_or("Invalid cursor")).transpose()?;
    let limit = p["limit"].as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| (1..=50).contains(n)).ok_or("Invalid limit")?;
    let rows = scripts::list(db, session, token, before, limit).await.map_err(|_| FAILED)?;
    Ok(
        json!({"drafts":rows.into_iter().map(|d| json!({"id":d.id,"name":d.name,"author":d.author,"state":d.state,"fromMail":d.from_mail})).collect::<Vec<_>>()}),
    )
}

async fn review(db: &PGlite, session: i64, token: &str, p: &Value) -> Result<Value, &'static str> {
    let draft = p["draft"].as_i64().filter(|n| *n > 0).ok_or("Invalid identifier")?;
    let verdict = p["verdict"].as_str().ok_or("Invalid verdict")?;
    let notes = p.get("notes").map_or(Some(""), Value::as_str).ok_or("Invalid notes")?;
    let id = scripts::review(db, session, token, draft, verdict, notes).await.map_err(|_| FAILED)?;
    Ok(json!({"review":id}))
}
