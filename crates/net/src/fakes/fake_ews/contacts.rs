//! A contact as Exchange takes and keeps one: its fields in the schema's order (a field out of
//! it, or one the schema hasn't, refuses the item, as Exchange's schema check does), its title
//! taken from the extended property it's written in, and its parts given back together as
//! `CompleteName` (Exchange makes it; it can't be written). Its picture is a file attached to it
//! ([`super::attachments`]).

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
