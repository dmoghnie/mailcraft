use crate::{PGlite, external, mailbox, scratch};
use serde_json::{Value, json};

pub fn catalog() -> Vec<Value> {
    let text = json!({"type":"string"});
    let id = json!({"type":"integer","minimum":1});
    let vector = json!({"type":"array","items":{"type":"number"},"minItems":1,"maxItems":16000});
    let fields = json!({"conversation":id,"recipients":{"type":"array","items":id,"minItems":1,"maxItems":31},"request":text,"session":id,"credential":text,"name":text,"value":text,"model":text,"body":text,"embedding":vector,"limit":{"type":"integer","minimum":1,"maximum":20},"agent":text,"run":text,"after":{"type":"integer","minimum":0}});
    [
        ("start_session", "Create a private storage session. Keep its credential for later calls.", &["agent","run"][..], false),
        ("read_scratch","Read a scratch value from this session.", &["session","credential","name"],true),
        ("write_scratch","Save a scratch value within the session's storage quota.", &["session","credential","name","value"],false),
        ("remember","Save a memory with its model and embedding.", &["session","credential","model","body","embedding"],false),
        ("nearest","Find memories in this session with the same model and embedding dimensions.", &["session","credential","model","embedding","limit"],true),
        ("create_conversation","Open a direct or group conversation with the listed sessions.", &["session","credential","recipients"],false),
        ("send_message","Send a message once per request ID.", &["session","credential","conversation","request","body"],false),
        ("read_messages","Read conversation messages after a message ID.", &["session","credential","conversation","after","limit"],true),
        ("conversations","List conversations this session belongs to, newest first. Use after=0 for the first page, then the last returned ID.", &["session","credential","after","limit"],true),
        ("events","Read committed events following an event ID.", &["session","credential","after","limit"],true),
    ].into_iter().map(|(name,description,keys,read_only)| {
        let properties:serde_json::Map<String,Value>=keys.iter().map(|k| (k.to_string(),fields[*k].clone())).collect();
        json!({"name":name,"description":description,"annotations":{"readOnlyHint":read_only},"inputSchema":{"type":"object","properties":properties,"required":keys,"additionalProperties":false}})
    }).collect()
}

pub async fn call(db: &PGlite, params: &Value) -> Result<Value, &'static str> {
    let name = params["name"].as_str().ok_or("Missing tool name")?;
    let args = &params["arguments"];
    let text = |key: &str| args[key].as_str().ok_or("Missing text argument");
    let positive = |key: &str| args[key].as_i64().filter(|x| *x > 0).ok_or("Expected a positive identifier");
    let limit = || args["limit"].as_u64().filter(|n| (1..=20).contains(n)).map(|n| n as u8).ok_or("Choose 1 to 20 results");
    let embedding = || {
        let items = args["embedding"].as_array().filter(|v| (1..=16000).contains(&v.len())).ok_or("Invalid embedding")?;
        items.iter().map(|v| v.as_f64().map(|x| x as f32).filter(|x| x.is_finite()).ok_or("Invalid embedding")).collect::<Result<Vec<_>, _>>()
    };
    let failed = |_: crate::StoreError| "The storage request failed. Check the session credential, arguments and quota.";
    if name == "start_session" {
        let (id, credential) = external::create_named(db, text("agent")?, text("run")?).await.map_err(failed)?;
        return Ok(json!({"session":id,"credential":credential}));
    }
    let session = positive("session")?;
    let credential = text("credential")?;
    let after = || args["after"].as_i64().filter(|id| *id >= 0).ok_or("Invalid cursor");
    let value = match name {
        "create_conversation" => {
            let recipients = args["recipients"]
                .as_array()
                .filter(|ids| (1..=31).contains(&ids.len()))
                .ok_or("Choose one to 31 recipients")?
                .iter()
                .map(|id| id.as_i64().filter(|v| *v > 0).ok_or("Invalid recipient"))
                .collect::<Result<Vec<_>, _>>()?;
            json!({"conversation":mailbox::create(db, session, credential, &recipients).await.map_err(failed)?})
        }
        "send_message" => {
            json!({"message":mailbox::send(db, session, credential, positive("conversation")?, text("request")?, text("body")?, None).await.map_err(failed)?})
        }
        "read_messages" => {
            let messages = mailbox::read(db, session, credential, positive("conversation")?, Some(after()?), limit()?).await.map_err(failed)?;
            let messages: Vec<_> = messages.into_iter().map(|m| json!({"id":m.id,"sender":m.sender,"body":m.body,"replyTo":m.reply_to})).collect();
            json!({"messages":messages})
        }
        "conversations" => {
            let cursor = after()?;
            json!({"conversations":mailbox::list(db,session,credential,(cursor>0).then_some(cursor),limit()?).await.map_err(failed)?})
        }
        "read_scratch" => json!({"value":scratch::read(db,session,credential,text("name")?).await.map_err(failed)?}),
        "write_scratch" => {
            scratch::write(db, session, credential, text("name")?, Some(text("value")?)).await.map_err(failed)?;
            json!({"saved":true})
        }
        "remember" => json!({"id":external::remember(db,session,credential,text("model")?,text("body")?,&embedding()?).await.map_err(failed)?}),
        "nearest" => json!({"memories":external::nearest(db,session,credential,text("model")?,&embedding()?,limit()?).await.map_err(failed)?}),
        "events" => {
            let after = args["after"].as_i64().filter(|id| *id >= 0).ok_or("Invalid event cursor")?;
            json!({"events":external::events_after(db,session,credential,after,limit()?).await.map_err(failed)?})
        }
        _ => return Err("Unknown storage operation"),
    };
    Ok(value)
}
