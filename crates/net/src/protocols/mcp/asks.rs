//! What an MCP server asks of MailCraft while one of its tools runs, as far as the person lets
//! it (`McpLets`): a model's answer (`sampling/createMessage`) and the person's
//! (`elicitation/create`). Each is hostile input: read into an [`McpAsk`] only within caps (a
//! few text turns, a short answer; a flat form of a few plain fields, a short message), and
//! refused otherwise, so what goes on to a model or into a dialog is small and plain. A form
//! that sends the person to a web address (URL mode) is refused: MailCraft opens no address a
//! server names. What's let nothing is refused as a method MailCraft doesn't answer, as it was
//! never told to the server.

use mailcraft_model::{McpAction, McpAnswer, McpAsk, McpField, McpFieldKind, McpLets, McpTurn};
use serde_json::{Map, Value, json};

use super::cut;

/// The most turns a server's question to a model holds.
pub const TURNS_MOST: usize = 32;
/// The most text a server's question to a model holds, its instructions with it, in bytes.
pub const SAMPLE_TEXT_MOST: usize = 128 << 10;
/// The longest answer a server may ask a model for, in tokens: a longer one is asked shorter.
pub const SAMPLE_TOKENS_MOST: u32 = 4096;
/// The most fields of a form a server asks the person to fill in.
pub const FIELDS_MOST: usize = 16;
/// The longest message a form comes with, in characters.
pub const MESSAGE_MOST: usize = 2_000;
/// The longest field name, title and description, in characters.
const FIELD_NAME_MOST: usize = 64;
const TITLE_MOST: usize = 200;
const ABOUT_MOST: usize = 500;
/// The most choices a field offers, and the longest each, in characters.
const OPTIONS_MOST: usize = 64;
const OPTION_MOST: usize = 200;
/// The longest text a field may ask for, in characters.
const TEXT_FIELD_MOST: u32 = 10_000;
/// The formats of text a field may name: others are taken as plain text.
const FORMATS: [&str; 4] = ["email", "uri", "date", "date-time"];

/// The capabilities MailCraft tells a server it has, as `lets` allows: none, unless let.
pub(super) fn capabilities(lets: McpLets) -> Value {
    let mut c = Map::new();
    if lets.sampling {
        c.insert("sampling".into(), json!({}));
    }
    if lets.ask_person {
        c.insert("elicitation".into(), json!({}));
    }
    Value::Object(c)
}

/// What `method`, with `params`, asks, read and checked; none for a method that asks nothing of
/// these (`ping` and the rest).
pub fn question(method: &str, params: Option<&Value>) -> Option<Result<McpAsk, String>> {
    match method {
        "sampling/createMessage" => Some(sample_of(params)),
        "elicitation/create" => Some(form_of(params)),
        _ => None,
    }
}

/// MailCraft's reply to the server's request `method`, without its id: `{"result": …}` or
/// `{"error": …}`. What it asks goes to `ask` when `lets` allows it and someone asks (a call);
/// otherwise it's refused.
pub(super) fn reply(method: &str, params: Option<&Value>, lets: McpLets, ask: Option<&mut (dyn FnMut(McpAsk) -> McpAnswer + '_)>) -> Value {
    let allowed = match method {
        "ping" => return json!({"result": {}}),
        "sampling/createMessage" => lets.sampling,
        "elicitation/create" => lets.ask_person,
        _ => false,
    };
    let q = match question(method, params) {
        Some(q) if allowed => q,
        _ => return error(-32601, "MailCraft doesn't answer that"),
    };
    let q = match q {
        Ok(q) => q,
        Err(why) => return error(-32602, &why),
    };
    let Some(ask) = ask else {
        return error(-1, "MailCraft answers this only while one of the server's tools runs");
    };
    let sampling = matches!(q, McpAsk::Sample { .. });
    match (ask(q), sampling) {
        (McpAnswer::Sampled { text, model }, true) => {
            json!({"result": {"role": "assistant", "content": {"type": "text", "text": text}, "model": model, "stopReason": "endTurn"}})
        }
        (McpAnswer::Refused { why }, true) => error(-1, &why),
        (McpAnswer::Elicited { action: McpAction::Accept, content }, false) if content.is_object() => {
            json!({"result": {"action": "accept", "content": content}})
        }
        (McpAnswer::Elicited { action: action @ (McpAction::Decline | McpAction::Cancel), .. }, false) => {
            json!({"result": {"action": action.code()}})
        }
        // A form refused, or answered with what isn't one: put aside.
        (_, false) => json!({"result": {"action": "cancel"}}),
        (_, true) => error(-1, "MailCraft gave no answer"),
    }
}

/// A JSON-RPC error, its message cut.
fn error(code: i64, message: &str) -> Value {
    json!({"error": {"code": code, "message": cut(message, 500)}})
}

/// A server's question to a model (`sampling/createMessage`): its text turns, its instructions
/// and how long an answer; refused past the caps, or with what isn't text.
fn sample_of(params: Option<&Value>) -> Result<McpAsk, String> {
    let p = params.filter(|p| p.is_object()).ok_or("the request holds no params")?;
    let messages = p.get("messages").and_then(Value::as_array).ok_or("the request holds no messages")?;
    if messages.is_empty() || messages.len() > TURNS_MOST {
        return Err(format!("MailCraft answers from 1 to {TURNS_MOST} messages"));
    }
    let system = match p.get("systemPrompt") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(_) => return Err("systemPrompt is text".into()),
    };
    let mut size = system.len();
    let mut turns = Vec::with_capacity(messages.len());
    for m in messages {
        let assistant = match m.get("role").and_then(Value::as_str) {
            Some("user") => false,
            Some("assistant") => true,
            _ => return Err("each message's role is user or assistant".into()),
        };
        let text = text_of(m.get("content"))?;
        size = size.saturating_add(text.len());
        if size > SAMPLE_TEXT_MOST {
            return Err(format!("MailCraft sends a model at most {} KB of a server's text", SAMPLE_TEXT_MOST >> 10));
        }
        turns.push(McpTurn { assistant, text });
    }
    let max_tokens = p.get("maxTokens").and_then(Value::as_u64).filter(|n| *n > 0).ok_or("maxTokens is a number above 0")?;
    let max_tokens = u32::try_from(max_tokens).unwrap_or(u32::MAX).min(SAMPLE_TOKENS_MOST);
    Ok(McpAsk::Sample { system, turns, max_tokens })
}

/// A message's content as text: one text block, or a list of them.
fn text_of(content: Option<&Value>) -> Result<String, String> {
    let block = |b: &Value| match (b.get("type").and_then(Value::as_str), b.get("text").and_then(Value::as_str)) {
        (Some("text"), Some(t)) => Ok(t.to_string()),
        _ => Err("MailCraft sends a model a server's text alone".to_string()),
    };
    match content {
        Some(Value::Array(blocks)) if blocks.len() <= TURNS_MOST => Ok(blocks.iter().map(block).collect::<Result<Vec<_>, _>>()?.join("\n")),
        Some(b @ Value::Object(_)) => block(b),
        _ => Err("each message holds text".into()),
    }
}

/// A server's form for the person (`elicitation/create`): its message and its flat fields;
/// refused past the caps, with a field MailCraft can't show, or to open a web address.
fn form_of(params: Option<&Value>) -> Result<McpAsk, String> {
    let p = params.filter(|p| p.is_object()).ok_or("the request holds no params")?;
    if p.get("mode").and_then(Value::as_str).is_some_and(|m| m != "form") {
        return Err("MailCraft asks the person only with a form: it opens no address a server names".into());
    }
    let message = p.get("message").and_then(Value::as_str).map(str::trim).filter(|m| !m.is_empty()).ok_or("the request holds no message")?;
    if message.chars().count() > MESSAGE_MOST {
        return Err(format!("a form's message is at most {MESSAGE_MOST} characters"));
    }
    let schema = p.get("requestedSchema").filter(|s| s.is_object()).ok_or("the request holds no requestedSchema")?;
    if schema.get("type").is_some_and(|t| t != "object") {
        return Err("a form's schema is an object".into());
    }
    let empty = Map::new();
    let properties = match schema.get("properties") {
        None => &empty,
        Some(Value::Object(p)) => p,
        Some(_) => return Err("a form's properties are an object".into()),
    };
    if properties.len() > FIELDS_MOST {
        return Err(format!("a form has at most {FIELDS_MOST} fields"));
    }
    let required: Vec<&str> = schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let fields = properties.iter().map(|(name, prop)| field_of(name, prop, required.contains(&name.as_str()))).collect::<Result<_, _>>()?;
    Ok(McpAsk::Elicit { message: message.to_string(), fields })
}

/// A form's field, named `name`: plain text, a number, yes or no, or one of a list.
fn field_of(name: &str, prop: &Value, required: bool) -> Result<McpField, String> {
    let fits = (1..=FIELD_NAME_MOST).contains(&name.chars().count()) && !name.chars().any(char::is_control);
    if !fits {
        return Err(format!("a field's name is 1 to {FIELD_NAME_MOST} characters"));
    }
    let text = |k: &str, most: usize| prop.get(k).and_then(Value::as_str).map(|s| cut(s.trim(), most)).unwrap_or_default();
    let title = Some(text("title", TITLE_MOST)).filter(|t| !t.is_empty()).unwrap_or_else(|| name.to_string());
    let kind = kind_of(prop).ok_or_else(|| format!("MailCraft can't show the field {}", cut(name, FIELD_NAME_MOST)))?;
    Ok(McpField { name: name.to_string(), title, about: text("description", ABOUT_MOST), kind, required })
}

/// What a field takes, if it's one MailCraft shows.
fn kind_of(prop: &Value) -> Option<McpFieldKind> {
    let count = |k: &str| prop.get(k).and_then(Value::as_u64).map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    let number = |k: &str| prop.get(k).and_then(Value::as_number).cloned();
    match prop.get("type").and_then(Value::as_str)? {
        "string" => match choices(prop) {
            Some(c) => c,
            None => {
                let max = count("maxLength").map_or(TEXT_FIELD_MOST, |m| m.min(TEXT_FIELD_MOST));
                let format = prop.get("format").and_then(Value::as_str).filter(|f| FORMATS.contains(f)).map(str::to_string);
                Some(McpFieldKind::Text { min: count("minLength").filter(|m| *m <= max), max: Some(max), format })
            }
        },
        t @ ("number" | "integer") => Some(McpFieldKind::Number { integer: t == "integer", min: number("minimum"), max: number("maximum") }),
        "boolean" => Some(McpFieldKind::Boolean),
        _ => None,
    }
}

/// A text field's choices (`enum` with `enumNames`, or `oneOf` of `const` and `title`); none
/// when it offers none, and a field MailCraft can't show when they're past the caps.
fn choices(prop: &Value) -> Option<Option<McpFieldKind>> {
    let option = |v: &Value| v.as_str().filter(|o| !o.is_empty() && o.chars().count() <= OPTION_MOST).map(str::to_string);
    let (options, names): (Vec<Option<String>>, Vec<String>) = if let Some(all) = prop.get("enum").and_then(Value::as_array) {
        let names: Vec<&Value> = prop.get("enumNames").and_then(Value::as_array).map(|n| n.iter().collect()).unwrap_or_default();
        all.iter().enumerate().map(|(i, o)| (option(o), names.get(i).and_then(|n| option(n)).or_else(|| option(o)).unwrap_or_default())).unzip()
    } else {
        let all = prop.get("oneOf").and_then(Value::as_array)?;
        all.iter()
            .map(|c| {
                (c.get("const").and_then(option), c.get("title").and_then(option).or_else(|| c.get("const").and_then(option)).unwrap_or_default())
            })
            .unzip()
    };
    if options.is_empty() || options.len() > OPTIONS_MOST {
        return Some(None);
    }
    let options: Option<Vec<String>> = options.into_iter().collect();
    Some(options.map(|options| McpFieldKind::Choice { options, names }))
}
