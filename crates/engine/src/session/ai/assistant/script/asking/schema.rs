//! A script's question with a JSON Schema (`ask(question, text, schema)`): the schema made one
//! each server's structured output takes (every object closed and each of its properties
//! required, nothing recursive; one that isn't an object is the property `answer` of one), and
//! the answer, hostile as any model's, read as JSON and checked against it before the script
//! gets it as data.

use serde_json::{Map, Value, json};

/// The largest schema a script gives, in bytes of JSON, and how deep it nests.
const SCHEMA_BYTES_MOST: usize = 16 * 1024;
const SCHEMA_DEPTH_MOST: usize = 8;
/// The property a schema that isn't an object's answer is asked as.
const WRAPPED: &str = "answer";

/// `schema` as it's asked of the model: strict, and an object; or why a script can't ask with it.
pub(super) fn asked(schema: &Value) -> Result<Value, String> {
    if !schema.is_object() {
        return Err("ask(question, text, schema) takes a schema as a map: #{type: \"object\", properties: #{...}}".into());
    }
    if serde_json::to_vec(schema).map_or(true, |b| b.len() > SCHEMA_BYTES_MOST) {
        return Err(format!("a schema is at most {SCHEMA_BYTES_MOST} bytes"));
    }
    let strict = strict(schema, 0)?;
    Ok(if wrapped(schema) {
        json!({"type": "object", "properties": {WRAPPED: strict}, "required": [WRAPPED], "additionalProperties": false})
    } else {
        strict
    })
}

/// Whether `schema` is asked as the property [`WRAPPED`] of an object.
fn wrapped(schema: &Value) -> bool {
    schema.get("type").and_then(Value::as_str) != Some("object")
}

/// `schema` with every object closed and each of its properties required, at `depth`.
fn strict(schema: &Value, depth: usize) -> Result<Value, String> {
    if depth > SCHEMA_DEPTH_MOST {
        return Err(format!("a schema nests at most {SCHEMA_DEPTH_MOST} deep"));
    }
    let Some(map) = schema.as_object() else { return Ok(schema.clone()) };
    if map.contains_key("$ref") || map.contains_key("$defs") || map.contains_key("definitions") {
        return Err("a schema can't refer to itself or to definitions ($ref): write each part out".into());
    }
    let mut out: Map<String, Value> = map.clone();
    if let Some(props) = map.get("properties").and_then(Value::as_object) {
        let mut kept = Map::new();
        for (k, v) in props {
            kept.insert(k.clone(), strict(v, depth.saturating_add(1))?);
        }
        out.insert("required".into(), json!(kept.keys().collect::<Vec<_>>()));
        out.insert("properties".into(), Value::Object(kept));
    }
    if map.get("type").and_then(Value::as_str) == Some("object") {
        out.insert("additionalProperties".into(), json!(false));
        out.entry("properties").or_insert_with(|| json!({}));
        out.entry("required").or_insert_with(|| json!([]));
    }
    if let Some(items) = map.get("items") {
        out.insert("items".into(), strict(items, depth.saturating_add(1))?);
    }
    Ok(Value::Object(out))
}

/// What a script asking with `schema` gets of the model's answer `text`: the JSON it is, kept to
/// the schema (the [`WRAPPED`] property of one that isn't an object's), or why it isn't.
pub(super) fn answer_of(schema: &Value, text: &str) -> Result<Value, String> {
    let said = text.trim();
    // Some servers fence JSON in Markdown even when asked for it alone.
    let said = said.strip_prefix("```json").or_else(|| said.strip_prefix("```")).and_then(|s| s.strip_suffix("```")).unwrap_or(said).trim();
    let value: Value = serde_json::from_str(said).map_err(|_| "the model's answer wasn't JSON".to_string())?;
    let value = if wrapped(schema) { value.get(WRAPPED).cloned().ok_or_else(|| format!("the model's answer had no `{WRAPPED}`"))? } else { value };
    match misfit(schema, &value, "the answer", 0) {
        Some(why) => Err(format!("the model's answer didn't keep to the schema: {why}")),
        None => Ok(value),
    }
}

/// Why `value` (`at`, for the message) doesn't keep to `schema`: its type, an enum, a property
/// required, each nested part; none when it does.
fn misfit(schema: &Value, value: &Value, at: &str, depth: usize) -> Option<String> {
    if depth > SCHEMA_DEPTH_MOST {
        return None;
    }
    if let Some(kind) = schema.get("type").and_then(Value::as_str)
        && !of_type(value, kind)
    {
        return Some(format!("{at} isn't a {kind}"));
    }
    if let Some(one_of) = schema.get("enum").and_then(Value::as_array)
        && !one_of.contains(value)
    {
        return Some(format!("{at} isn't one of those listed"));
    }
    if let (Some(props), Some(given)) = (schema.get("properties").and_then(Value::as_object), value.as_object()) {
        for (k, s) in props {
            match given.get(k) {
                Some(v) => {
                    if let Some(why) = misfit(s, v, &format!("`{k}`"), depth.saturating_add(1)) {
                        return Some(why);
                    }
                }
                None => return Some(format!("`{k}` is missing")),
            }
        }
    }
    if let (Some(items), Some(list)) = (schema.get("items"), value.as_array()) {
        return list.iter().find_map(|v| misfit(items, v, &format!("an item of {at}"), depth.saturating_add(1)));
    }
    None
}

/// Whether `value` is of JSON Schema's type `kind`.
fn of_type(value: &Value, kind: &str) -> bool {
    match kind {
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "null" => value.is_null(),
        _ => true,
    }
}
