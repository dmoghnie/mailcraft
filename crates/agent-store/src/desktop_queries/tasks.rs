//! The task board's control methods, each for the session whose credential it carries.
use crate::PGlite;
use crate::tasks::{self, Claim, DEFAULT_LEASE_SECONDS, For, Offer, State, Task};
use serde_json::{Value, json};

const FAILED: &str = "The storage request failed. Check the session credential, arguments and quota.";

/// `Some` answer when `method` is one of the task board's.
pub(super) async fn call(db: &PGlite, method: &str, p: &Value, session: i64, token: &str) -> Option<Result<Value, &'static str>> {
    let answer = match method {
        "agents.taskOffer" => offer(db, p, session, token).await,
        "agents.tasks" => list(db, p, session, token).await,
        "agents.task" => read(db, p, session, token).await,
        "agents.taskClaim" => claim(db, p, session, token).await,
        "agents.taskRenew" => match (id(p, "task"), lease(p)) {
            (Ok(task), Ok(lease)) => tasks::renew(db, session, token, task, lease).await.map(|until| json!({"leaseUntil":until})).map_err(|_| FAILED),
            (Err(e), _) | (_, Err(e)) => Err(e),
        },
        "agents.taskRelease" => match id(p, "task") {
            Ok(task) => tasks::release(db, session, token, task).await.map(|()| json!({"state":"offered"})).map_err(|_| FAILED),
            Err(e) => Err(e),
        },
        "agents.taskFinish" => finish(db, p, session, token).await,
        "agents.taskReply" => match (id(p, "task"), p["body"].as_str().ok_or("Invalid reply")) {
            (Ok(task), Ok(body)) => tasks::reply(db, session, token, task, body).await.map(|reply| json!({"reply":reply})).map_err(|_| FAILED),
            (Err(e), _) | (_, Err(e)) => Err(e),
        },
        "agents.taskWithdraw" => match id(p, "task") {
            Ok(task) => tasks::withdraw(db, session, token, task).await.map(|()| json!({"state":"withdrawn"})).map_err(|_| FAILED),
            Err(e) => Err(e),
        },
        _ => return None,
    };
    Some(answer)
}

fn id(p: &Value, key: &str) -> Result<i64, &'static str> {
    p[key].as_i64().filter(|n| *n > 0).ok_or("Invalid identifier")
}

fn optional_id(p: &Value, key: &str) -> Result<Option<i64>, &'static str> {
    p.get(key).filter(|v| !v.is_null()).map(|_| id(p, key)).transpose()
}

fn lease(p: &Value) -> Result<i32, &'static str> {
    match p.get("leaseSeconds").filter(|v| !v.is_null()) {
        None => Ok(DEFAULT_LEASE_SECONDS),
        Some(v) => v.as_i64().and_then(|n| i32::try_from(n).ok()).filter(|n| tasks::LEASE_SECONDS.contains(n)).ok_or("Invalid lease"),
    }
}

async fn offer(db: &PGlite, p: &Value, session: i64, token: &str) -> Result<Value, &'static str> {
    let title = p["title"].as_str().ok_or("Invalid title")?;
    let body = match p.get("body").filter(|v| !v.is_null()) {
        None => "",
        Some(v) => v.as_str().ok_or("Invalid body")?,
    };
    let for_whom = match (optional_id(p, "forSession")?, optional_id(p, "forConversation")?) {
        (None, None) => For::Anyone,
        (Some(target), None) => For::Session(target),
        (None, Some(conversation)) => For::Conversation(conversation),
        (Some(_), Some(_)) => return Err("Offer a task to one session or one conversation, not both"),
    };
    let offer = Offer { title, body, for_whom, origin: optional_id(p, "conversation")?, parent: optional_id(p, "parent")? };
    let task = tasks::offer(db, session, token, &offer).await.map_err(|_| FAILED)?;
    Ok(json!({"task":task}))
}

async fn list(db: &PGlite, p: &Value, session: i64, token: &str) -> Result<Value, &'static str> {
    let state = match p.get("state").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(v.as_str().and_then(State::from_code).ok_or("Invalid task state")?),
    };
    let before = optional_id(p, "before")?;
    let limit = p["limit"].as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| (1..=50).contains(n)).ok_or("Invalid limit")?;
    let rows = tasks::list(db, session, token, state, before, limit).await.map_err(|_| FAILED)?;
    Ok(json!({"tasks":rows.iter().map(task_json).collect::<Vec<_>>()}))
}

async fn read(db: &PGlite, p: &Value, session: i64, token: &str) -> Result<Value, &'static str> {
    let detail = tasks::read(db, session, token, id(p, "task")?).await.map_err(|_| FAILED)?;
    Ok(json!({
        "task": task_json(&detail.task),
        "replies": detail.replies.iter().map(|r| json!({"id":r.id,"author":r.author,"body":r.body,"at":r.at})).collect::<Vec<_>>(),
        "history": detail.history.iter().map(|h| json!({"kind":h.kind,"session":h.session,"at":h.at})).collect::<Vec<_>>(),
    }))
}

async fn claim(db: &PGlite, p: &Value, session: i64, token: &str) -> Result<Value, &'static str> {
    let task = id(p, "task")?;
    Ok(match tasks::claim(db, session, token, task, lease(p)?).await.map_err(|_| FAILED)? {
        Claim::Claimed { lease_until } => json!({"claimed":true,"task":task,"leaseUntil":lease_until}),
        Claim::Taken { claimer } => json!({"claimed":false,"task":task,"claimer":claimer}),
        Claim::Closed(state) => json!({"claimed":false,"task":task,"state":state.code()}),
    })
}

async fn finish(db: &PGlite, p: &Value, session: i64, token: &str) -> Result<Value, &'static str> {
    let task = id(p, "task")?;
    let done = match p["outcome"].as_str() {
        Some("done") => true,
        Some("failed") => false,
        _ => return Err("Invalid outcome"),
    };
    let result = match p.get("result").filter(|v| !v.is_null()) {
        None => "",
        Some(v) => v.as_str().ok_or("Invalid result")?,
    };
    let state = tasks::finish(db, session, token, task, done, result).await.map_err(|_| FAILED)?;
    Ok(json!({"state":state.code()}))
}

fn task_json(t: &Task) -> Value {
    let for_whom = match t.for_whom {
        For::Anyone => json!("anyone"),
        For::Session(id) => json!({"session":id}),
        For::Conversation(id) => json!({"conversation":id}),
    };
    json!({
        "id":t.id,"offerer":t.offerer,"title":t.title,"body":t.body,"for":for_whom,"conversation":t.origin,"parent":t.parent,
        "depth":t.depth,"state":t.state.code(),"claimer":t.claimer,"leaseUntil":t.lease_until,"result":t.result,"offered":t.offered_at,
    })
}
