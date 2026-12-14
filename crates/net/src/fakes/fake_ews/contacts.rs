//! A contact as Exchange takes and keeps one: its fields in the schema's order (a field out of
//! it, or one the schema hasn't, refuses the item, as Exchange's schema check does), its title
//! taken from the extended property it's written in, and its parts given back together as
//! `CompleteName` (Exchange makes it; it can't be written). Its picture (gap 12) is an attachment
//! of its own, marked `IsContactPhoto`, made and read with `CreateAttachment` and `GetAttachment`.

use super::*;

/// `ContactItemType`'s fields, in the order the schema has them (Microsoft's `Contact` page):
/// an item's own first, then a contact's.
const ORDER: &[&str] = &[
    "MimeContent",
    "ItemId",
    "ParentFolderId",
    "ItemClass",
    "Subject",
    "Sensitivity",
    "Body",
    "Attachments",
    "DateTimeReceived",
    "Size",
    "Categories",
    "Importance",
    "InReplyTo",
    "IsSubmitted",
    "IsDraft",
    "IsFromMe",
    "IsResend",
    "IsUnmodified",
    "InternetMessageHeaders",
    "DateTimeSent",
    "DateTimeCreated",
    "ResponseObjects",
    "ReminderDueBy",
    "ReminderIsSet",
    "ReminderMinutesBeforeStart",
    "DisplayCc",
    "DisplayTo",
    "HasAttachments",
    "ExtendedProperty",
    "Culture",
    "EffectiveRights",
    "LastModifiedName",
    "LastModifiedTime",
    "IsAssociated",
    "WebClientReadFormQueryString",
    "WebClientEditFormQueryString",
    "ConversationId",
    "UniqueBody",
    "FileAs",
    "FileAsMapping",
    "DisplayName",
    "GivenName",
    "Initials",
    "MiddleName",
    "Nickname",
    "CompleteName",
    "CompanyName",
    "EmailAddresses",
    "PhysicalAddresses",
    "PhoneNumbers",
    "AssistantName",
    "Birthday",
    "BusinessHomePage",
    "Children",
    "Companies",
    "ContactSource",
    "Department",
    "Generation",
    "ImAddresses",
    "JobTitle",
    "Manager",
    "Mileage",
    "OfficeLocation",
    "PostalAddressIndex",
    "Profession",
    "SpouseName",
    "Surname",
    "WeddingAnniversary",
];

/// The fields a contact can't be made with: Exchange makes them.
const READ_ONLY: &[&str] = &["ItemId", "CompleteName", "EffectiveRights", "Size", "HasAttachments"];

/// `PidTagDisplayNamePrefix`, the contact's title.
const PREFIX_TAG: &str = "0x3A45";

/// Why a contact to make would be refused (`ErrorSchemaValidation`, as Exchange answers), or
/// `None` when it's taken.
pub(super) fn refused(m: &El) -> Option<&'static str> {
    let mut at = 0;
    for k in &m.kids {
        let i = ORDER.iter().position(|f| *f == k.name);
        if i.is_none_or(|i| i < at) || READ_ONLY.contains(&k.name.as_str()) {
            return Some("ErrorSchemaValidation");
        }
        at = i.unwrap_or(at);
    }
    // IM addresses are three, by their keys (`ImAddressKeyType`).
    let ims = m.child("ImAddresses").map(|l| l.kids.iter().collect::<Vec<_>>()).unwrap_or_default();
    let keys = ["ImAddress1", "ImAddress2", "ImAddress3"];
    if ims.iter().any(|e| e.name != "Entry" || !e.attr("Key").is_some_and(|k| keys.contains(&k))) {
        return Some("ErrorSchemaValidation");
    }
    None
}

/// A contact as Exchange keeps it: the extended property its title came in read as its
/// title, given back with its other parts in `CompleteName` (before its company, the schema's
/// place), not as the property (asked for by name only).
pub(super) fn kept(mut m: El) -> El {
    let is_prefix = |k: &El| k.name == "ExtendedProperty" && k.child("ExtendedFieldURI").and_then(|f| f.attr("PropertyTag")) == Some(PREFIX_TAG);
    let title = m.kids.iter().find(|k| is_prefix(k)).and_then(|k| k.text_of("Value")).unwrap_or("").to_string();
    m.kids.retain(|k| !is_prefix(k));
    let part = |name: &str| m.text_of(name).unwrap_or("").to_string();
    let parts = [
        ("Title", title),
        ("FirstName", part("GivenName")),
        ("MiddleName", part("MiddleName")),
        ("LastName", part("Surname")),
        ("Suffix", part("Generation")),
        ("FullName", part("DisplayName")),
        ("Nickname", part("Nickname")),
    ];
    let inner: String = parts.iter().filter(|(_, v)| !v.is_empty()).map(|(n, v)| format!("<t:{n}>{}</t:{n}>", esc(v))).collect();
    let complete = parse(&format!("<t:CompleteName>{inner}</t:CompleteName>")).kids;
    let at =
        m.kids.iter().position(|k| ORDER.iter().position(|f| *f == k.name) > ORDER.iter().position(|f| *f == "CompleteName")).unwrap_or(m.kids.len());
    m.kids.splice(at..at, complete);
    m
}

/// `FileAttachmentType`'s fields, in the schema's order (`AttachmentType`'s first).
const ATTACHMENT_ORDER: &[&str] =
    &["AttachmentId", "Name", "ContentType", "ContentId", "ContentLocation", "Size", "LastModifiedTime", "IsInline", "IsContactPhoto", "Content"];

/// The id the fake gives a contact's picture: its contact's, marked.
fn picture_id(contact: &str) -> String {
    format!("PA-{contact}")
}

impl Data {
    /// A contact as `GetItem` gives it: whether it has a picture (`HasPicture`), and the picture
    /// among its attachments.
    pub(super) fn with_picture(&self, id: &str, el: &mut El) {
        let picture = self.contact_pictures.iter().find(|(c, _)| c == id);
        if let Some((_, p)) = picture {
            let x = format!(
                "<t:Attachments><t:FileAttachment><t:AttachmentId Id=\"{}\"/><t:Name>ContactPicture.jpg</t:Name>\
                 <t:ContentType>image/jpeg</t:ContentType><t:Size>{}</t:Size><t:IsInline>false</t:IsInline>\
                 <t:IsContactPhoto>true</t:IsContactPhoto></t:FileAttachment></t:Attachments>",
                picture_id(id),
                p.len()
            );
            el.kids.extend(parse(&x).kids);
        }
        el.kids.extend(parse(&format!("<t:HasPicture>{}</t:HasPicture>", picture.is_some())).kids);
    }

    /// `CreateAttachment` on a contact: a file marked `IsContactPhoto` is its picture (in place of
    /// the one it had); its fields out of the schema's order are refused, as Exchange's schema
    /// check refuses them.
    pub(super) fn create_attachment(&mut self, op: &El) -> Vec<String> {
        let Some(parent) = op.child("ParentItemId").and_then(|p| p.attr("Id")).map(str::to_string) else { return vec![err("ErrorInvalidRequest")] };
        if !self.pim.iter().any(|p| p.id == parent && p.el.name == "Contact") {
            return vec![err("ErrorItemNotFound")];
        }
        let mut out = Vec::new();
        for a in op.child("Attachments").map(|l| l.kids.clone()).unwrap_or_default() {
            let order: Vec<usize> = a.kids.iter().filter_map(|k| ATTACHMENT_ORDER.iter().position(|f| *f == k.name)).collect();
            if a.name != "FileAttachment" || order.len() != a.kids.len() || order.windows(2).any(|w| w[0] >= w[1]) {
                out.push(err("ErrorSchemaValidation"));
                continue;
            }
            let data = a.text_of("Content").and_then(unb64).unwrap_or_default();
            if a.text_of("IsContactPhoto") == Some("true") && !data.is_empty() {
                self.contact_pictures.retain(|(c, _)| *c != parent);
                self.contact_pictures.push((parent.clone(), data));
            }
            out.push(ok(format!(
                "<m:Attachments><t:FileAttachment><t:AttachmentId Id=\"{}\" RootItemId=\"{parent}\" RootItemChangeKey=\"ck-pictured\"/></t:FileAttachment></m:Attachments>",
                picture_id(&parent)
            )));
        }
        out
    }

    /// `GetAttachment`: a contact's picture, with its content.
    pub(super) fn get_attachment(&self, op: &El) -> Vec<String> {
        ids(op.child("AttachmentIds"))
            .into_iter()
            .map(|id| match self.contact_pictures.iter().find(|(c, _)| picture_id(c) == id) {
                Some((_, p)) => ok(format!(
                    "<m:Attachments><t:FileAttachment><t:AttachmentId Id=\"{id}\"/><t:Name>ContactPicture.jpg</t:Name>\
                     <t:ContentType>image/jpeg</t:ContentType><t:IsContactPhoto>true</t:IsContactPhoto><t:Content>{}</t:Content>\
                     </t:FileAttachment></m:Attachments>",
                    mailcraft_model::base64::encode(p)
                )),
                None => err("ErrorItemNotFound"),
            })
            .collect()
    }
}
