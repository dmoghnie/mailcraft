//! A rule as `GetInboxRules` gives it, read: its conditions and exceptions as tests MailCraft
//! has, its actions as MailCraft's and the forwards beside them, and the parts it doesn't show,
//! kept by their names (gap 26).

use mailcraft_model::organize::{Importance, KEPT_REPLY, RuleAction};

use super::*;
use crate::exchange::rules::{Field, Pred, except_of, filter_of, texts_read};

/// The most of a rule's conditions, exceptions and actions kept to send back as they came.
const MAX_RAW: usize = 64 * 1024;

/// A rule as the server gave it; `None` when it has no id, holds more than is kept, or holds
/// what can't be sent back as it came (fork issue 140: a name that isn't one, from an answer
/// cut off, written back read as another rule).
pub(super) fn read_rule(el: &El, folder_path: &dyn Fn(RuleFolder<'_>) -> Option<String>) -> Option<ServerRule> {
    let id = el.text_of("RuleId").filter(|i| !i.is_empty())?.to_string();
    let flag = |name: &str| el.text_of(name) == Some("true");
    let parts: Vec<&El> = ["Conditions", "Exceptions", "Actions"].iter().filter_map(|n| el.child(n)).collect();
    if !parts.iter().all(|p| p.writable()) {
        log::info!("an Inbox rule on the server holds what MailCraft can't send back as it came: left out");
        return None;
    }
    let raw: String = parts.iter().map(|p| p.write("t")).collect();
    if raw.len() > MAX_RAW {
        log::info!("an Inbox rule on the server holds more than MailCraft keeps: left out");
        return None;
    }
    let name: String = el.text_of("DisplayName").unwrap_or("").chars().take(256).collect();
    let (rule, extras) = said(el, &name, flag("IsEnabled"), folder_path);
    // What isn't changed in an edit is read again from `raw` and written back. Damaged XML that
    // comes back otherwise each time it's written, or reads as another rule there, would send a
    // rule that isn't the one shown: such a rule is left out too.
    let again = parse(&raw);
    let steady = again.kids.iter().map(|p| p.write("t")).collect::<String>() == raw;
    if !steady || said(&again, &name, flag("IsEnabled"), folder_path) != (rule.clone(), extras.clone()) {
        log::info!("an Inbox rule on the server doesn't read back as it came: left out");
        return None;
    }
    Some(ServerRule {
        id,
        name,
        priority: el.text_of("Priority").and_then(|p| p.trim().parse().ok()).unwrap_or(u32::MAX),
        enabled: flag("IsEnabled"),
        in_error: flag("IsInError"),
        not_supported: flag("IsNotSupported"),
        rule: Some(rule),
        raw,
        extras,
    })
}

/// A rule's conditions, exceptions and actions (`el`'s parts) as MailCraft's rule named `name`,
/// and the forwards and kept parts beside it.
fn said(el: &El, name: &str, enabled: bool, folder_path: &dyn Fn(RuleFolder<'_>) -> Option<String>) -> (Rule, ServerExtras) {
    let (conditions, kept_conditions) = predicates(el.child("Conditions"), false);
    let (exceptions, kept_exceptions) = predicates(el.child("Exceptions"), true);
    let (acts, kept_actions) = actions(el.child("Actions"), folder_path);
    let mut kept: Vec<String> = Vec::new();
    for k in kept_conditions.iter().chain(&kept_exceptions).chain(&kept_actions) {
        let name = kept_name(k);
        if !kept.contains(&name) {
            kept.push(name);
        }
    }
    let conditions: Vec<Pred> = conditions.into_iter().map(|(p, _)| p).collect();
    let exceptions: Vec<Pred> = exceptions.into_iter().map(|(p, _)| p).collect();
    let rule =
        Rule { name: name.to_string(), enabled, account: None, filter: filter_of(&conditions), actions: acts.actions, stop: acts.stop, sent: false };
    let extras = ServerExtras {
        except: except_of(&exceptions),
        forward_to: acts.forward,
        forward_attached_to: acts.attached,
        redirect_to: acts.redirect,
        kept,
        kept_conditions: !kept_conditions.is_empty(),
    };
    (rule, extras)
}

/// A kept part's name as MailCraft says what it is: a reply with a saved message by
/// [`KEPT_REPLY`], else the server's own name.
fn kept_name(el: &El) -> String {
    match el.name.as_str() {
        "ServerReplyWithMessage" => KEPT_REPLY.to_string(),
        name => name.to_string(),
    }
}

/// The texts of a list of strings, when it holds strings alone.
fn strings(el: &El) -> Option<Vec<String>> {
    let texts = el.kids.iter().map(|s| (s.name == "String").then(|| s.text.clone())).collect::<Option<Vec<_>>>()?;
    texts_read(texts)
}

/// An address of a rule (`FromAddresses`, `ForwardToRecipients`…) as MailCraft says it: its
/// email address, or the name when the address isn't one people write (an Exchange directory
/// path).
pub(super) fn address_text(a: &El) -> Option<String> {
    let email = a.text_of("EmailAddress").unwrap_or("").trim();
    let name = a.text_of("Name").unwrap_or("").trim();
    let said = if email.contains('@') || name.is_empty() { email } else { name };
    (!said.is_empty()).then(|| said.to_string())
}

/// The people of a list of addresses, when it holds addresses alone, each said.
pub(super) fn people(el: &El) -> Option<Vec<String>> {
    let texts = el.kids.iter().map(|a| if a.name == "Address" { address_text(a) } else { None }).collect::<Option<Vec<_>>>()?;
    texts_read(texts)
}

/// A size range's least and most kilobytes, when it holds those alone.
fn size(el: &El) -> Option<Pred> {
    let (mut min, mut max) = (None, None);
    for k in &el.kids {
        let kb: u32 = k.text.trim().parse().ok()?;
        let slot = match k.name.as_str() {
            "MinimumSize" => &mut min,
            "MaximumSize" => &mut max,
            _ => return None,
        };
        if slot.replace(kb).is_some() {
            return None;
        }
    }
    (min.is_some() || max.is_some()).then_some(Pred::Size { min, max })
}

/// The predicate an element of a rule's conditions or exceptions is, as MailCraft reads it:
/// `None` for one kept as it is.
fn predicate(el: &El) -> Option<Pred> {
    Some(match el.name.as_str() {
        "ContainsBodyStrings" => Pred::Texts(Field::Body, strings(el)?),
        "ContainsRecipientStrings" => Pred::Texts(Field::To, strings(el)?),
        "ContainsSenderStrings" => Pred::Texts(Field::From, strings(el)?),
        "ContainsSubjectStrings" => Pred::Texts(Field::Subject, strings(el)?),
        // Outlook's "from people or public group" and "sent to people or public group" (#214).
        "FromAddresses" => Pred::Texts(Field::From, people(el)?),
        "SentToAddresses" => Pred::Texts(Field::To, people(el)?),
        "HasAttachments" if el.text.trim() == "true" && el.kids.is_empty() => Pred::Attachments,
        "Importance" if el.kids.is_empty() => match el.text.trim() {
            "High" => Pred::Importance(Importance::High),
            "Low" => Pred::Importance(Importance::Low),
            _ => return None,
        },
        "WithinSizeRange" => size(el)?,
        _ => return None,
    })
}

/// A section of predicates (a rule's conditions, or its exceptions): those MailCraft reads,
/// each of a kind once (a second, such as the sender's addresses beside words of the sender,
/// can't be told apart from the first) and, of exceptions, only those any one of whose tests
/// excepts; each with the element it came from. And the elements kept as they are.
pub(super) fn predicates(section: Option<&El>, except: bool) -> (Vec<(Pred, &El)>, Vec<&El>) {
    let mut read: Vec<(Pred, &El)> = Vec::new();
    let mut kept = Vec::new();
    for el in section.map(|s| s.kids.as_slice()).unwrap_or_default() {
        match predicate(el) {
            Some(p) if !read.iter().any(|(q, _)| q.slot() == p.slot()) && (!except || p.exceptable()) => read.push((p, el)),
            _ => kept.push(el),
        }
    }
    (read, kept)
}

/// A rule's actions as MailCraft reads them.
#[derive(Default)]
pub(super) struct ReadActs {
    pub actions: Vec<RuleAction>,
    pub stop: bool,
    pub forward: Vec<String>,
    pub attached: Vec<String>,
    pub redirect: Vec<String>,
}

/// The folder a `MoveToFolder` names, by its path here.
fn folder(el: &El, folder_path: &dyn Fn(RuleFolder<'_>) -> Option<String>) -> Option<String> {
    let [f] = el.kids.as_slice() else { return None };
    match (f.name.as_str(), f.attr("Id")) {
        ("FolderId", Some(id)) => folder_path(RuleFolder::Id(id)),
        ("DistinguishedFolderId", Some(id)) => folder_path(RuleFolder::Distinguished(id)),
        _ => None,
    }
}

/// A rule's actions: those MailCraft reads, and the elements kept as they are.
pub(super) fn actions<'a>(section: Option<&'a El>, folder_path: &dyn Fn(RuleFolder<'_>) -> Option<String>) -> (ReadActs, Vec<&'a El>) {
    let mut r = ReadActs::default();
    let mut kept = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for a in section.map(|s| s.kids.as_slice()).unwrap_or_default() {
        let on = a.text.trim() == "true" && a.kids.is_empty();
        // A second of a kind (the schema has each once) is kept as it is, apart from the first.
        let read = !seen.contains(&a.name.as_str())
            && match a.name.as_str() {
                "StopProcessingRules" if on => {
                    r.stop = true;
                    true
                }
                "Delete" if on => {
                    r.actions.push(RuleAction::Delete);
                    true
                }
                "MarkAsRead" if on => {
                    r.actions.push(RuleAction::MarkRead);
                    true
                }
                "AssignCategories" => strings(a).map(|c| r.actions.extend(c.into_iter().map(RuleAction::Categorize))).is_some(),
                "MoveToFolder" => folder(a, folder_path).map(|p| r.actions.push(RuleAction::MoveTo(p))).is_some(),
                "ForwardToRecipients" => people(a).map(|l| r.forward = l).is_some(),
                "ForwardAsAttachmentToRecipients" => people(a).map(|l| r.attached = l).is_some(),
                "RedirectToRecipients" => people(a).map(|l| r.redirect = l).is_some(),
                _ => false,
            };
        if read {
            seen.push(&a.name);
        } else {
            kept.push(a);
        }
    }
    (r, kept)
}
