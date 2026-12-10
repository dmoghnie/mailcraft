//! The fake's contacts, as Graph's `contact` resource has them: made, changed and read with the
//! properties the resource has (one it hasn't is refused, as Graph refuses a body naming one),
//! and listed with those `$select` asks for alone.

use super::*;

/// The `contact` resource's properties (Microsoft's `contact` page, v1.0).
const PROPERTIES: &[&str] = &[
    "assistantName",
    "birthday",
    "businessAddress",
    "businessHomePage",
    "businessPhones",
    "categories",
    "changeKey",
    "children",
    "companyName",
    "createdDateTime",
    "department",
    "displayName",
    "emailAddresses",
    "fileAs",
    "generation",
    "givenName",
    "homeAddress",
    "homePhones",
    "id",
    "imAddresses",
    "initials",
    "jobTitle",
    "lastModifiedDateTime",
    "manager",
    "middleName",
    "mobilePhone",
    "nickName",
    "officeLocation",
    "otherAddress",
    "parentFolderId",
    "personalNotes",
    "primaryEmailAddress",
    "profession",
    "secondaryEmailAddress",
    "spouseName",
    "surname",
    "tertiaryEmailAddress",
    "title",
    "yomiCompanyName",
    "yomiGivenName",
    "yomiSurname",
];

impl Data {
    /// `GET /me/contacts`: each with the properties `$select` names (and its id), all of them
    /// without one.
    pub(super) fn contacts_listed(&self, query: &str) -> Answer {
        let select = param(query, "$select").or_else(|| param(query, "%24select")).map(|s| crate::oauth::unpct(&s));
        let list: Vec<Value> = self
            .contacts
            .iter()
            .map(|c| match &select {
                Some(fields) => {
                    let mut picked = serde_json::Map::new();
                    for k in fields.split(',').map(str::trim).chain(["id"]) {
                        if let Some(v) = c.get(k) {
                            picked.insert(k.to_string(), v.clone());
                        }
                    }
                    Value::Object(picked)
                }
                None => c.clone(),
            })
            .collect();
        ok(json!({ "value": list }))
    }

    /// `POST /me/contacts`: made, with an id and version of its own.
    pub(super) fn new_contact(&mut self, input: &Value) -> Answer {
        if let Some(bad) = unknown(input) {
            return bad;
        }
        let id = self.id("CT");
        let mut c = input.clone();
        c["id"] = json!(id);
        c["changeKey"] = json!("ck1");
        self.contacts.push(c.clone());
        answer(201, &c)
    }

    /// `PATCH /me/contacts/{id}`: the properties given replace those it had, and it has a new
    /// version.
    pub(super) fn contact_changed(&mut self, id: &str, input: &Value) -> Answer {
        if let Some(bad) = unknown(input) {
            return bad;
        }
        let Some(c) = self.contacts.iter_mut().find(|c| c["id"] == id) else { return not_found() };
        for (k, v) in input.as_object().cloned().unwrap_or_default() {
            c[k.as_str()] = v;
        }
        c["changeKey"] = json!(format!("{}+", c["changeKey"].as_str().unwrap_or("ck")));
        ok(c.clone())
    }
}

/// Graph's answer to a body naming a property the resource hasn't.
fn unknown(input: &Value) -> Option<Answer> {
    let bad = input.as_object()?.keys().find(|k| !PROPERTIES.contains(&k.as_str()) && !k.starts_with('@'))?;
    Some(error(400, "RequestBodyRead", &format!("The property '{bad}' does not exist on type 'microsoft.graph.contact'.")))
}
