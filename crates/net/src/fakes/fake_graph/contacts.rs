//! The fake's contacts, as Graph's `contact` resource has them: made, changed and read with the
//! properties the resource has (one it hasn't is refused, as Graph refuses a body naming one),
//! and listed with those `$select` asks for alone; their pictures (gap 12) kept apart, each
//! contact saying whether it has one by `PidLidHasPicture` when that's asked for.

use super::*;

/// `PidLidHasPicture`, as Graph names it back (its own case).
const HAS_PICTURE: &str = "Boolean {00062004-0000-0000-c000-000000000046} Id 0x8015";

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
            .map(|mut v| {
                let id = v["id"].as_str().unwrap_or_default().to_string();
                if self.asked_props && self.contact_photos.iter().any(|(c, _)| *c == id) {
                    v["singleValueExtendedProperties"] = json!([{"id": HAS_PICTURE, "value": "true"}]);
                }
                v
            })
            .collect();
        ok(json!({ "value": list }))
    }

    /// `/me/contacts/{id}/photo/$value`: the contact's picture read (404 when it has none) or
    /// given (`PUT` or `PATCH`, a picture of at most 4 MB, as Microsoft's reference has it), its
    /// version new. It can't be deleted: Microsoft's delete is for users' and groups' photos.
    pub(super) fn contact_photo(&mut self, method: &str, id: &str, body: &[u8]) -> Answer {
        let Some(at) = self.contacts.iter().position(|c| c["id"] == id) else { return not_found() };
        match method {
            "GET" => match self.contact_photos.iter().find(|(c, _)| c == id) {
                Some((_, p)) => (200, p.clone(), "image/jpeg"),
                None => error(404, "ErrorItemNotFound", "The photo wasn't found."),
            },
            "PUT" | "PATCH" => {
                let kind = self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("Content-Type")).map(|(_, v)| v.clone()).unwrap_or_default();
                if !kind.starts_with("image/") || body.is_empty() || body.len() > 4 << 20 {
                    return self.refuse(format!("a contact's picture sent as {kind:?}, {} bytes", body.len()));
                }
                self.contact_photos.retain(|(c, _)| c != id);
                self.contact_photos.push((id.to_string(), body.to_vec()));
                if let Some(c) = self.contacts.get_mut(at) {
                    c["changeKey"] = json!(format!("{}+", c["changeKey"].as_str().unwrap_or("ck")));
                }
                (200, Vec::new(), "text/plain")
            }
            _ => self.refuse(format!("{method} on a contact's picture")),
        }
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
