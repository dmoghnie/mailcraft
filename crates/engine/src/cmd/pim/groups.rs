//! Commands: contact groups in the address book (gap 25), made, renamed, given members and
//! having them taken out, and deleted, each with Undo; and who's in one.

use super::*;

/// A list of strings from params: an array of them, or one (several as in a recipient box, for
/// addresses).
fn strings(v: &Value, key: &str) -> Vec<String> {
    match v.get(key) {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        Some(Value::String(s)) if !s.trim().is_empty() => vec![s.clone()],
        _ => Vec::new(),
    }
}

/// Addresses from params, as typed in a recipient box (an array's joined).
fn typed(v: &Value) -> String {
    strings(v, "addresses").join("; ")
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("contactGroup.create", "New contact group", "People › New contact group", |s, v| {
            s.create_contact_group(p::str(v, "account"), p::req_str(v, "name")?, &strings(v, "contacts"), &typed(v))
        })
        .params(r#"{"name": string, "contacts"?: [uid] (people or groups of its address book), "addresses"?: string (as in a recipient box) | [string], "account"?: string} (answers {"uid", "account"}; with Undo)"#)
        .undoable(),
        CommandSpec::new("contactGroup.rename", "Rename contact group", "People › Contact group", |s, v| {
            s.rename_contact_group(p::req_str(v, "uid")?, p::req_str(v, "name")?)
        })
        .params(r#"{"uid": string, "name": string} (with Undo)"#)
        .undoable(),
        CommandSpec::new("contactGroup.add", "Add to contact group", "People › Contact group", |s, v| {
            s.add_to_contact_group(p::req_str(v, "uid")?, &strings(v, "contacts"), &typed(v))
        })
        .params(r#"{"uid": string, "contacts"?: [uid], "addresses"?: string (as in a recipient box) | [string]} (with Undo)"#)
        .undoable(),
        CommandSpec::new("contactGroup.remove", "Remove from contact group", "People › Contact group", |s, v| {
            let addresses: Vec<String> = strings(v, "addresses").iter().flat_map(|a| a.split([';', ','])).map(|a| a.trim().to_string()).collect();
            s.remove_from_contact_group(p::req_str(v, "uid")?, &strings(v, "contacts"), &addresses)
        })
        .params(r#"{"uid": string, "contacts"?: [uid] (as contactGroup.members names them), "addresses"?: [string]} (with Undo)"#)
        .undoable(),
        CommandSpec::new("contactGroup.delete", "Delete contact group", "People › Contact group", |s, v| s.delete_contact_group(p::req_str(v, "uid")?))
            .params(r#"{"uid": string} (its people stay; with Undo; answers {"deleted": uid, "name"})"#)
            .undoable(),
        CommandSpec::new("contactGroup.members", "Contact group members", "People › Contact group", |s, v| {
            let uid = p::req_str(v, "uid")?;
            let members = s.contact_group_members(uid).ok_or_else(|| CmdError::Params(format!("no contact group `{uid}`")))?;
            Ok(json!(
                members
                    .iter()
                    .map(|m| json!({"contact": m.contact, "name": m.name, "email": m.email, "group": m.group, "missing": m.missing}))
                    .collect::<Vec<_>>()
            ))
        })
        .params(r#"{"uid": string} (answers [{"contact": uid or "" for an address, "name", "email", "group": bool, "missing": bool (a contact no longer in the address book)}])"#)
        .reads(),
    ]
}
