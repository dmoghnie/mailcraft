//! The `agents.channel…` methods: their arguments checked, then the channel store asked.
use crate::PGlite;
use crate::channel::{self, Access, LISTED_SESSIONS};
use serde_json::{Value, json};

/// Who may publish or subscribe: `"everyone"`, or a list of other sessions. Left out, only the
/// owner may.
fn access(value: Option<&Value>) -> Result<Access, &'static str> {
    match value {
        None => Ok(Access::Listed(Vec::new())),
        Some(Value::String(word)) if word == "everyone" => Ok(Access::Everyone),
        Some(Value::Array(ids)) if ids.len() <= LISTED_SESSIONS => {
            ids.iter().map(|id| id.as_i64().filter(|n| *n > 0).ok_or("Invalid channel session")).collect::<Result<_, _>>().map(Access::Listed)
        }
        Some(_) => Err("Invalid channel access"),
    }
}

pub(super) async fn call(db: &PGlite, method: &str, p: &Value, session: i64, token: &str) -> Result<Value, &'static str> {
    let name = p["channel"].as_str().filter(|name| channel::valid_name(name)).ok_or("Invalid channel name")?;
    let failed = |_| "The storage request failed. Check the session credential, arguments and quota.";
    match method {
        "agents.channelCreate" => {
            let (publishers, subscribers) = (access(p.get("publishers"))?, access(p.get("subscribers"))?);
            let (id, created) = channel::create(db, session, token, name, &publishers, &subscribers).await.map_err(failed)?;
            Ok(json!({"channel":name,"id":id,"created":created}))
        }
        "agents.channelSubscribe" => {
            let (id, position) = channel::subscribe(db, session, token, name).await.map_err(failed)?;
            Ok(json!({"channel":name,"id":id,"subscribed":true,"acknowledged":position}))
        }
        "agents.channelUnsubscribe" => {
            let id = channel::unsubscribe(db, session, token, name).await.map_err(failed)?;
            Ok(json!({"channel":name,"id":id,"subscribed":false}))
        }
        "agents.channelPublish" => {
            let request = p["requestId"].as_str().ok_or("Invalid request identifier")?;
            let body = p["body"].as_str().ok_or("Invalid message body")?;
            let sent = channel::publish(db, session, token, name, request, body).await.map_err(failed)?;
            Ok(json!({"channel":name,"id":sent.channel,"message":sent.message,"position":sent.position}))
        }
        "agents.channelRead" => {
            let after = p.get("after").map(|v| v.as_i64().filter(|n| *n >= 0).ok_or("Invalid cursor")).transpose()?;
            let limit = p["limit"].as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| (1..=8).contains(n)).ok_or("Invalid limit")?;
            let page = channel::read(db, session, token, name, after, limit).await.map_err(failed)?;
            let messages: Vec<Value> =
                page.messages.into_iter().map(|m| json!({"id":m.id,"position":m.position,"sender":m.sender,"body":m.body})).collect();
            Ok(json!({"channel":name,"id":page.channel,"messages":messages,"missed":page.missed}))
        }
        "agents.channelAcknowledge" => {
            let position = p["position"].as_i64().filter(|n| *n > 0).ok_or("Invalid channel position")?;
            let acknowledged = channel::acknowledge(db, session, token, name, position).await.map_err(failed)?;
            Ok(json!({"channel":name,"acknowledged":acknowledged}))
        }
        _ => Err("Unknown desktop storage method"),
    }
}
