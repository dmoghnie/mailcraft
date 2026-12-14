//! The business hub's deals over the desktop channel: the window saves the changes the person
//! made or approved and reads every deal back (`local.hub`); an agent session reads them and, once
//! the person allowed it, saves one or links it to a task or a message.
use crate::PGlite;
use crate::hub::{self, Deal, Fields, Link, Write};
use serde_json::{Value, json};

const FAILED: &str = "The storage request failed. Check the session credential, arguments and quota.";

/// A deal as the channel sends it.
fn deal_json(d: &Deal) -> Value {
    let f = &d.fields;
    json!({
        "uid": d.uid, "title": f.title, "organisation": f.organisation,
        "contact": f.contact.as_ref().map(|(account, uid)| json!({"account": account, "uid": uid})),
        "stage": f.stage,
        "value": f.value.as_ref().map(|(value, _)| value), "currency": f.value.as_ref().map(|(_, currency)| currency),
        "nextStep": f.next_step, "by": d.changed_by,
        "links": d.links.iter().map(|l| {
            let mut link = json!({"kind": l.kind, "account": l.account, "item": l.item});
            if let Some(id) = &l.message_id {
                link["messageId"] = json!(id);
            }
            link
        }).collect::<Vec<_>>(),
    })
}

fn deals_json(deals: &[Deal]) -> Value {
    json!({"deals": deals.iter().map(deal_json).collect::<Vec<_>>()})
}

/// A deal's fields as the channel gives them: every one as it should be.
fn fields(v: &Value) -> Result<Fields, &'static str> {
    let text = |k: &str| match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err("Invalid deal"),
    };
    let contact = match v.get("contact") {
        None | Some(Value::Null) => None,
        Some(c) => Some((c["account"].as_str().ok_or("Invalid contact")?.to_owned(), c["uid"].as_str().ok_or("Invalid contact")?.to_owned())),
    };
    let value = match (text("value")?, text("currency")?) {
        (Some(value), Some(currency)) => Some((value, currency)),
        (None, None) => None,
        _ => return Err("A value comes with its currency"),
    };
    Ok(Fields {
        title: text("title")?.ok_or("Invalid deal")?,
        organisation: text("organisation")?.unwrap_or_default(),
        contact,
        stage: text("stage")?.unwrap_or_else(|| "lead".into()),
        value,
        next_step: text("nextStep")?.filter(|day| !day.is_empty()),
    })
}

fn link(v: &Value) -> Result<Link, &'static str> {
    let text = |k: &str| v[k].as_str().map(str::to_owned).ok_or("Invalid link");
    let message_id = match v.get("messageId") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) => Some(id.clone()),
        Some(_) => return Err("Invalid link"),
    };
    Ok(Link { kind: text("kind")?, account: text("account")?, item: text("item")?, message_id })
}

/// `local.hub`: the window's writes saved, all or none, and every deal read back.
pub(super) async fn local(db: &PGlite, p: &Value) -> Result<Value, &'static str> {
    let rows = p["writes"].as_array().filter(|w| w.len() <= hub::WRITES_MOST).ok_or("Invalid hub writes")?;
    let writes = rows
        .iter()
        .map(|w| match w["op"].as_str() {
            Some("save") => Ok(Write::Save { uid: w["deal"]["uid"].as_str().ok_or("Invalid deal")?.to_owned(), fields: fields(&w["deal"])? }),
            Some("link") => Ok(Write::Link { deal: w["deal"].as_str().ok_or("Invalid deal")?.to_owned(), link: link(&w["link"])? }),
            Some("unlink") => Ok(Write::Unlink { deal: w["deal"].as_str().ok_or("Invalid deal")?.to_owned(), link: link(&w["link"])? }),
            Some("follow") => {
                let text = |k: &str| w[k].as_str().map(str::to_owned).ok_or("Invalid hub write");
                Ok(Write::Follow { deal: text("deal")?, from: text("from")?, to: text("to")?, message_id: text("messageId")? })
            }
            _ => Err("Invalid hub write"),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let deals = hub::local_apply(db, &writes).await.map_err(|_| "The deals couldn't be saved")?;
    Ok(deals_json(&deals))
}

/// An `agents.deal…` method for the authenticated `session`, or `None` when it's another.
pub(super) async fn call(db: &PGlite, method: &str, p: &Value, session: i64, token: &str) -> Option<Result<Value, &'static str>> {
    Some(match method {
        "agents.deals" => read(db, p, session, token).await,
        "agents.dealSave" => save(db, p, session, token).await,
        "agents.dealLink" => match (p["deal"].as_str(), link(p), hidden(p)) {
            (Some(uid), Ok(l), Ok(hidden)) => {
                hub::agent_link(db, session, token, uid, &l, &hidden).await.map(|added| json!({"deal": uid, "linked": added})).map_err(|_| FAILED)
            }
            (.., Err(e)) => Err(e),
            _ => Err("Invalid link"),
        },
        _ => return None,
    })
}

/// The accounts kept from agents: the desktop app names them (`hidden`), over whatever the agent
/// sent. A deal naming one is left out of what agents read, and they can't change it.
fn hidden(p: &Value) -> Result<Vec<String>, &'static str> {
    match p.get("hidden") {
        None => Ok(Vec::new()),
        Some(v) => v
            .as_array()
            .filter(|a| a.len() <= 256)
            .and_then(|a| a.iter().map(|s| s.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>())
            .ok_or("Invalid hidden accounts"),
    }
}

/// The deals, less those naming an account kept from agents.
async fn read(db: &PGlite, p: &Value, session: i64, token: &str) -> Result<Value, &'static str> {
    let deals = hub::read(db, session, token, &hidden(p)?).await.map_err(|_| FAILED)?;
    Ok(deals_json(&deals))
}

async fn save(db: &PGlite, p: &Value, session: i64, token: &str) -> Result<Value, &'static str> {
    let deal = p.get("deal").filter(|d| d.is_object()).ok_or("Invalid deal")?;
    let uid = match deal.get("uid") {
        None | Some(Value::Null) => None,
        Some(Value::String(uid)) if hub::uid_ok(uid) => Some(uid.as_str()),
        Some(_) => return Err("Invalid deal"),
    };
    let uid = hub::agent_save(db, session, token, uid, &fields(deal)?, &hidden(p)?).await.map_err(|_| FAILED)?;
    Ok(json!({"deal": uid}))
}
