//! The tools for the business hub's deals (fork issue 127): the person's data, kept in the
//! agents' store. An agent session reads them with its credential, less any deal naming an
//! account kept from agents; saving one or linking it to a task or a conversation waits for the
//! person's answer in MailCraft's window, one change at a time.
use serde_json::{Value, json};

/// Each tool, and the window's method it asks.
const TOOLS: [(&str, &str); 3] = [("list_deals", "agents.deals"), ("save_deal", "agents.dealSave"), ("link_deal", "agents.dealLink")];

/// The window's method for a deal tool.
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
    let deal = json!({"type":"object","properties":{
        "uid":{"type":"string","maxLength":128,"description":"The deal's uid, to change one (from list_deals); left out, a new deal"},
        "title":{"type":"string","minLength":1,"maxLength":200},
        "organisation":{"type":"string","maxLength":200},
        "contact":{"type":"object","properties":{"account":{"type":"string"},"uid":{"type":"string"}},"required":["account","uid"],
            "additionalProperties":false,"description":"A contact already in MailCraft: its account and uid (find_people)"},
        "stage":{"type":"string","enum":["lead","proposal","won","lost"]},
        "value":{"type":"string","pattern":"^[0-9]{1,15}([.][0-9]{1,4})?$","description":"What it's worth, with currency"},
        "currency":{"type":"string","pattern":"^[A-Z]{3}$"},
        "nextStep":{"type":"string","description":"The day of its next step, YYYY-MM-DD"}
    },"required":["title"],"additionalProperties":false});
    let tool = |name: &str, title: &str, description: &str, schema: Value, read_only: bool| {
        json!({"name":name,"title":title,"description":description,"inputSchema":schema,
            "annotations":{"title":title,"readOnlyHint":read_only,"destructiveHint":false,"idempotentHint":read_only,"openWorldHint":false}})
    };
    vec![
        tool(
            "list_deals",
            "Deals",
            "The person's deals in MailCraft's business hub: each one's uid, title, organisation, contact, stage (lead, proposal, won, lost), value and currency, next step, and the tasks (account and uid) and messages (account and key) it links to. Deals naming an account kept from agents are left out.",
            with(json!({}), &[]),
            true,
        ),
        tool(
            "save_deal",
            "Save a deal",
            "Ask to save a deal: a new one, or the one its uid names. Send it whole: what's left out is cleared, so read it with list_deals first to change one field. The person approves it in MailCraft's window first; your session is recorded as whose change it was.",
            with(json!({"deal": deal}), &["deal"]),
            false,
        ),
        tool(
            "link_deal",
            "Link a deal",
            "Ask to link a deal to one of MailCraft's tasks (kind task: its account and uid, from list_tasks) or to a conversation (kind message: its account and a message's key, from search_mail). The task or message stays where it is; the deal names it. The person approves it in MailCraft's window first.",
            with(
                json!({"deal":{"type":"string","minLength":1,"maxLength":128},"kind":{"type":"string","enum":["task","message"]},
                    "account":{"type":"string","minLength":1},"item":{"type":"string","minLength":1,"maxLength":2048}}),
                &["deal", "kind", "account", "item"],
            ),
            false,
        ),
    ]
}
