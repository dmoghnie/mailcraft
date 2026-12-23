//! Desktop control methods that differ in request or response shape from the phone MCP tools.
use crate::{PGlite, external, mailbox, scratch};
use serde_json::{Value, json};

pub async fn call(db: &PGlite, method: &str, p: &Value) -> Result<Value, &'static str> {
    if method == "local.ready" {
        return Ok(Value::Null);
    }
    if method == "local.directory" {
        return super::local::rows(db, p).await;
    }
    if method == "local.storage" {
        return super::local::storage(db, p).await;
    }
    if method == "local.scriptSettle" {
        return super::scripts::settle(db, p).await;
    }
    if method == "local.hub" {
        return super::hub::local(db, p).await;
    }
    if method == "local.documents" {
        return super::documents::local(db, p).await;
    }
    if let Some(answer) = super::meanings::call(db, method, p).await {
        return answer.map_err(super::meanings::Failure::text);
    }
    let text = |k: &str| p[k].as_str().ok_or("Invalid text argument");
    let id = |k: &str| p[k].as_i64().filter(|n| *n > 0).ok_or("Invalid identifier");
    let cursor = |k: &str| p.get(k).map(|value| value.as_i64().filter(|n| *n >= 0).ok_or("Invalid cursor")).transpose();
    let limit = |max: u8| p["limit"].as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| (1..=max).contains(n)).ok_or("Invalid limit");
    let failed = |_| "The storage request failed. Check the session credential, arguments and quota.";
    if method == "agents.sessionCreate" {
        let label = |k: &str| p.get(k).map_or(Ok(""), |v| v.as_str().ok_or("Invalid session label"));
        let (session, credential) = external::create_named(db, label("agent")?, label("run")?).await.map_err(failed)?;
        return Ok(json!({"session":session,"credential":credential}));
    }
    if method == "agents.sessions" {
        return external_directory(db, p).await;
    }
    let session = id("session")?;
    let token = text("credential")?;
    if method == "agents.sessionEnd" {
        let ended = crate::sessions::end(db, session, token).await.map_err(failed)?;
        return Ok(json!({"ended":true,"freed":ended.freed,"withdrawn":ended.withdrawn,"returned":ended.returned,"left":ended.left}));
    }
    if let Some(answer) = super::tasks::call(db, method, p, session, token).await {
        return answer;
    }
    if let Some(answer) = super::hub::call(db, method, p, session, token).await {
        return answer;
    }
    match method {
        "agents.scratchRead" => Ok(json!({"value":scratch::read(db,session,token,text("key")?).await.map_err(failed)?})),
        "agents.scratchWrite" => {
            let value = match p.get("value") {
                Some(Value::Null) => None,
                Some(Value::String(v)) => Some(v.as_str()),
                _ => return Err("Invalid scratch value"),
            };
            scratch::write(db, session, token, text("key")?, value).await.map_err(|error| match error {
                crate::StoreError::Protocol(reason) if reason == scratch::QUOTA_EXCEEDED => scratch::QUOTA_EXCEEDED,
                other => failed(other),
            })?;
            Ok(json!({"saved":value.is_some()}))
        }
        "agents.conversationCreate" => {
            let rows = p["recipients"].as_array().filter(|v| (1..=31).contains(&v.len())).ok_or("Invalid recipients")?;
            let recipients = rows.iter().map(|v| v.as_i64().filter(|n| *n > 0).ok_or("Invalid recipient")).collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"conversation":mailbox::create(db,session,token,&recipients).await.map_err(failed)?}))
        }
        "agents.messageSend" => {
            let parent = p.get("replyTo").map(|v| v.as_i64().filter(|n| *n > 0).ok_or("Invalid reply identifier")).transpose()?;
            let message = mailbox::send(db, session, token, id("conversation")?, text("requestId")?, text("body")?, parent).await.map_err(failed)?;
            Ok(json!({"message":message}))
        }
        "agents.messageAcknowledge" => {
            let n = mailbox::acknowledge(db, session, token, id("conversation")?, id("message")?).await.map_err(failed)?;
            Ok(json!({"acknowledged":n}))
        }
        "agents.memberSet" => {
            let member = id("member")?;
            let conversation = id("conversation")?;
            let active = p["active"].as_bool().ok_or("Invalid membership state")?;
            mailbox::set_member(db, session, token, conversation, member, active).await.map_err(failed)?;
            Ok(json!({"conversation":conversation,"member":member,"active":active}))
        }
        "agents.conversations" => {
            let rows = mailbox::list(db, session, token, cursor("before")?, limit(50)?).await.map_err(failed)?;
            Ok(json!({"conversations":rows.into_iter().map(|(id,group)|json!({"id":id,"group":group})).collect::<Vec<_>>()}))
        }
        "agents.messages" => {
            let rows = mailbox::read(db, session, token, id("conversation")?, cursor("after")?, limit(8)?).await.map_err(failed)?;
            Ok(
                json!({"messages":rows.into_iter().map(|m|json!({"id":m.id,"sender":m.sender,"body":m.body,"replyTo":m.reply_to})).collect::<Vec<_>>()}),
            )
        }
        "agents.events" => {
            let after = cursor("after")?.ok_or("Missing event cursor")?;
            let rows = external::events_after(db, session, token, after, limit(255)?).await.map_err(failed)?;
            Ok(json!({"events":rows.into_iter().map(|(id,kind)|json!({"id":id,"kind":kind})).collect::<Vec<_>>()}))
        }
        "agents.channelCreate"
        | "agents.channelSubscribe"
        | "agents.channelUnsubscribe"
        | "agents.channelPublish"
        | "agents.channelRead"
        | "agents.channelAcknowledge" => super::channels::call(db, method, p, session, token).await,
        "agents.memorySearch" => {
            let values = p["embedding"].as_array().filter(|v| (1..=16000).contains(&v.len())).ok_or("Invalid vector")?;
            let vector = values
                .iter()
                .map(|v| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite()).ok_or("Invalid vector"))
                .collect::<Result<Vec<_>, _>>()?;
            let rows = external::nearest(db, session, token, text("model")?, &vector, limit(8)?).await.map_err(failed)?;
            Ok(json!({"memories":rows.into_iter().map(|(id,body)|json!({"id":id,"body":body})).collect::<Vec<_>>()}))
        }
        other => super::scripts::call(db, other, session, token, p).await.unwrap_or(Err("Unknown desktop storage method")),
    }
}

async fn external_directory(db: &crate::PGlite, params: &serde_json::Value) -> Result<serde_json::Value, &'static str> {
    let tokens = params["credentials"].as_array().filter(|v| (1..=64).contains(&v.len())).ok_or("invalid directory credentials")?;
    let credentials = tokens.iter().map(|v| v.as_str()).collect::<Option<Vec<_>>>().ok_or("invalid directory credentials")?;
    let search = params.get("search").map_or(Some(""), |v| v.as_str()).ok_or("invalid directory search")?;
    let before = params.get("before").map(|v| v.as_i64().ok_or("invalid directory cursor")).transpose()?;
    let limit = params["limit"].as_u64().and_then(|n| u8::try_from(n).ok()).ok_or("invalid directory limit")?;
    let rows = crate::directory::external_page(db, &credentials, search, before, limit).await.map_err(|_| "session directory unavailable")?;
    Ok(
        json!({"sessions":rows.into_iter().map(|r|json!({"session":r.id,"agent":r.agent,"run":r.run,"started":r.started,"lastActivity":r.last_event})).collect::<Vec<_>>()}),
    )
}
