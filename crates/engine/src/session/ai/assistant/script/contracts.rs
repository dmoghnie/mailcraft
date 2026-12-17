//! What a kept script takes, as a contract: each thing's JSON type (`kind`) and whether the
//! script needs it (`required`), told the model as its tool's JSON Schema and checked as it's
//! called, so a call missing a thing, or giving the wrong kind, fails with why before the
//! script runs.

use serde_json::{Map, Value, json};

use super::kept::ScriptParam;

/// The kinds a thing a kept script takes may be: JSON Schema's types.
pub(super) const PARAM_KINDS: [&str; 6] = ["string", "integer", "number", "boolean", "array", "object"];

/// Whether `kind` is one of [`PARAM_KINDS`].
pub(super) fn kind_ok(kind: &str) -> bool {
    PARAM_KINDS.contains(&kind)
}

/// The schema a kept script taking `params` is told as: each thing with its kind, those it
/// needs required, nothing else taken.
pub(super) fn params_schema(params: &[ScriptParam]) -> Value {
    let properties: Map<String, Value> = params
        .iter()
        .map(|p| {
            let mut one = json!({"description": p.about});
            if let Some(kind) = &p.kind {
                one["type"] = json!(kind);
            }
            (p.name.clone(), one)
        })
        .collect();
    let required: Vec<&str> = params.iter().filter(|p| p.required).map(|p| p.name.as_str()).collect();
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

/// Why `input` doesn't keep the contract `params` make, when it doesn't: a thing it needs not
/// given, or one of the wrong kind. (One it doesn't take is let be, as before contracts: its
/// code may read it.)
pub(super) fn breaks(params: &[ScriptParam], input: &Value) -> Option<String> {
    let given = input.as_object()?;
    if let Some(p) = params.iter().find(|p| p.required && given.get(&p.name).is_none_or(Value::is_null)) {
        return Some(format!("`{}` is needed: {}", p.name, p.about));
    }
    params.iter().find_map(|p| {
        let (kind, value) = (p.kind.as_deref()?, given.get(&p.name).filter(|v| !v.is_null())?);
        (!is_kind(value, kind)).then(|| format!("`{}` is a{} {kind}", p.name, if kind.starts_with(['a', 'i', 'o']) { "n" } else { "" }))
    })
}

/// Whether `value` is of JSON Schema's type `kind`.
fn is_kind(value: &Value, kind: &str) -> bool {
    match kind {
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => true,
    }
}
