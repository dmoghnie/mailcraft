//! A rule as `UpdateInboxRules` takes it: of a rule read from the server, each section MailCraft
//! didn't change goes back as the server wrote it; one it changed is written again, its parts
//! MailCraft doesn't show put back as they came, in the schema's order (gap 26). A change that
//! can't leave those parts so is refused.

use mailcraft_model::organize::RuleAction;

use super::reading::{actions, address_text, predicates};
use super::*;
use crate::exchange::rules::{
    Acts, Dest, Field, KEPT_IN_THE_WAY, Person, Pred, acts_of, cant, not_an_address, people_kept, preds_of_except, preds_of_filter,
};

/// The order the schema has a rule's predicates in (`RulePredicatesType`).
const PREDICATE_ORDER: [&str; 34] = [
    "Categories",
    "ContainsBodyStrings",
    "ContainsHeaderStrings",
    "ContainsRecipientStrings",
    "ContainsSenderStrings",
    "ContainsSubjectOrBodyStrings",
    "ContainsSubjectStrings",
    "FlaggedForAction",
    "FromAddresses",
    "FromConnectedAccounts",
    "HasAttachments",
    "Importance",
    "IsApprovalRequest",
    "IsAutomaticForward",
    "IsAutomaticReply",
    "IsEncrypted",
    "IsMeetingRequest",
    "IsMeetingResponse",
    "IsNDR",
    "IsPermissionControlled",
    "IsReadReceipt",
    "IsSigned",
    "IsVoicemail",
    "ItemClasses",
    "MessageClassifications",
    "NotSentToMe",
    "SentCcMe",
    "SentOnlyToMe",
    "SentToAddresses",
    "SentToMe",
    "SentToOrCcMe",
    "Sensitivity",
    "WithinDateRange",
    "WithinSizeRange",
];

/// The order the schema has a rule's actions in (`RuleActionsType`).
const ACTION_ORDER: [&str; 13] = [
    "AssignCategories",
    "CopyToFolder",
    "Delete",
    "ForwardAsAttachmentToRecipients",
    "ForwardToRecipients",
    "MarkImportance",
    "MarkAsRead",
    "MoveToFolder",
    "PermanentDelete",
    "RedirectToRecipients",
    "SendSMSAlertToRecipients",
    "ServerReplyWithMessage",
    "StopProcessingRules",
];

/// Why a rule isn't saved when a part MailCraft doesn't show is of a kind it can't place.
const KEPT_UNPLACED: &str = "this rule has a part MailCraft doesn't know: it can't be changed here without losing it, so change it in Outlook";

/// A rule's XML: its id (`None` for a new one), name, order and switch from `now`; what it does
/// from `now.rule` and `now.extras`, each section as `was` had it where that didn't change.
pub(super) fn rule_xml(id: Option<&str>, now: &ServerRule, was: Option<&ServerRule>, folder_id: &dyn Fn(&str) -> Option<String>) -> Result<String> {
    let body = match (&now.rule, was) {
        (Some(rule), was) => written_over(rule, &now.extras, was, folder_id)?,
        // Only its name, order or switch: all it does as the server wrote it.
        (None, Some(was)) => was.raw.clone(),
        (None, None) => return Err(NetError::No("a new rule on the server needs a condition and an action".into())),
    };
    let id = id.map(|i| format!("<t:RuleId>{}</t:RuleId>", esc(i))).unwrap_or_default();
    Ok(format!(
        "<t:Rule>{id}<t:DisplayName>{}</t:DisplayName><t:Priority>{}</t:Priority><t:IsEnabled>{}</t:IsEnabled>{body}</t:Rule>",
        esc(now.name.trim()),
        now.priority.max(1),
        now.enabled
    ))
}

/// `rule` and `extras` (changed here, or new when `was` is `None`) as a rule's conditions,
/// exceptions and actions, written over `was` as the server had it (issues #214, gap 26): each
/// section whose part MailCraft shows is the same goes back as the server wrote it.
pub(super) fn written_over(
    rule: &Rule,
    extras: &ServerExtras,
    was: Option<&ServerRule>,
    folder_id: &dyn Fn(&str) -> Option<String>,
) -> Result<String> {
    let old = match was {
        // Made in another program, all of it kept as it is: nothing here says what it does.
        Some(w) if w.rule.is_none() => {
            return Err(NetError::No("this rule was made in another program: it can be turned on or off, moved or deleted here".into()));
        }
        Some(w) => w.rule.as_ref().map(|r| (r, &w.extras)),
        None => None,
    };
    let parts = parse(was.map_or("", |w| w.raw.as_str()));
    // A section MailCraft's view of which is the same goes back as it was (none, when it had
    // none: a rule with no conditions, run on all mail, is switched and renamed here too).
    let kept = |name: &str, same: bool| same.then(|| parts.child(name).map(|s| s.write("t")).unwrap_or_default());
    let conditions = match kept("Conditions", old.is_some_and(|(r, _)| r.filter == rule.filter)) {
        Some(c) => c,
        None => {
            let c = section("Conditions", &preds_of_filter(&rule.filter)?, parts.child("Conditions"), false)?;
            if c.is_empty() {
                return Err(cant("run without a condition"));
            }
            c
        }
    };
    let exceptions = match kept("Exceptions", old.is_some_and(|(_, x)| x.except == extras.except)) {
        Some(e) => e,
        None => section("Exceptions", &preds_of_except(&extras.except)?, parts.child("Exceptions"), true)?,
    };
    let sends = |x: &ServerExtras| (x.forward_to.clone(), x.forward_attached_to.clone(), x.redirect_to.clone());
    let same_actions = old.is_some_and(|(r, x)| (&r.actions, r.stop, sends(x)) == (&rule.actions, rule.stop, sends(extras)));
    let actions = match kept("Actions", same_actions) {
        Some(a) => a,
        None => {
            let moved = old.is_some_and(|(r, _)| r.actions.iter().any(|a| matches!(a, RuleAction::MoveTo(_))));
            actions_section(&acts_of(rule, extras)?, parts.child("Actions"), moved, folder_id)?
        }
    };
    Ok(format!("{conditions}{exceptions}{actions}"))
}

/// Elements made here, and those of `kept` (as the server wrote them), in the schema's `order`;
/// refused when a made one is of a kind kept (it would change that part), or a kept one is of a
/// kind the schema MailCraft knows doesn't have.
fn in_order(order: &[&str], made: &[(String, String)], kept: &[&El]) -> Result<String> {
    if kept.iter().any(|k| !order.contains(&k.name.as_str())) {
        return Err(NetError::No(KEPT_UNPLACED.into()));
    }
    if made.iter().any(|(name, _)| kept.iter().any(|k| k.name == *name)) {
        return Err(NetError::No(KEPT_IN_THE_WAY.into()));
    }
    let mut out = String::new();
    for name in order {
        for (_, xml) in made.iter().filter(|(n, _)| n == name) {
            out.push_str(xml);
        }
        for k in kept.iter().filter(|k| k.name == *name) {
            out.push_str(&k.write("t"));
        }
    }
    Ok(out)
}

/// A list of strings, as an element named `name`.
fn strings(name: &str, texts: &[String]) -> String {
    format!("<t:{name}>{}</t:{name}>", texts.iter().map(|s| format!("<t:String>{}</t:String>", esc(s.trim()))).collect::<String>())
}

/// People as an element named `name`: those of `was` (the same element as the server wrote it)
/// as they came, their names and kinds that MailCraft doesn't show kept; a new one by its
/// address. The first text that's neither, when one is.
fn people(name: &str, texts: &[String], was: Option<&El>) -> std::result::Result<String, String> {
    let old: Vec<&El> = was.map(|w| w.children("Address").collect()).unwrap_or_default();
    let each = people_kept(texts, &old, |a| address_text(a))?;
    let inner: String = each
        .into_iter()
        .map(|p| match p {
            Person::Kept(a) => a.write("t"),
            Person::New(address) => {
                format!("<t:Address><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType></t:Address>", esc(&address))
            }
        })
        .collect();
    Ok(format!("<t:{name}>{inner}</t:{name}>"))
}

/// A predicate as an element, named as the server named it where it had one of that kind
/// (people by their addresses, issue #214), else by words.
fn predicate_xml(p: &Pred, was: &[(Pred, &El)]) -> (String, String) {
    let had = was.iter().find(|(q, _)| q.slot() == p.slot()).map(|(_, el)| *el);
    match p {
        Pred::Texts(field, texts) => {
            if let Some(el) = had.filter(|el| matches!(el.name.as_str(), "FromAddresses" | "SentToAddresses"))
                && let Ok(xml) = people(&el.name, texts, Some(el))
            {
                return (el.name.clone(), xml);
            }
            let name = match field {
                Field::Body => "ContainsBodyStrings",
                Field::To => "ContainsRecipientStrings",
                Field::From => "ContainsSenderStrings",
                Field::Subject => "ContainsSubjectStrings",
            };
            (name.into(), strings(name, texts))
        }
        Pred::Attachments => ("HasAttachments".into(), "<t:HasAttachments>true</t:HasAttachments>".into()),
        Pred::Importance(i) => {
            let said = match i {
                mailcraft_model::organize::Importance::High => "High",
                mailcraft_model::organize::Importance::Low => "Low",
            };
            ("Importance".into(), format!("<t:Importance>{said}</t:Importance>"))
        }
        Pred::Size { min, max } => {
            let min = min.map(|kb| format!("<t:MinimumSize>{kb}</t:MinimumSize>")).unwrap_or_default();
            let max = max.map(|kb| format!("<t:MaximumSize>{kb}</t:MaximumSize>")).unwrap_or_default();
            ("WithinSizeRange".into(), format!("<t:WithinSizeRange>{min}{max}</t:WithinSizeRange>"))
        }
    }
}

/// A section of predicates (`Conditions` or `Exceptions`) written again: `preds`, and what
/// `was` (the section as the server had it) holds that MailCraft doesn't show. Empty when it
/// holds nothing.
fn section(name: &str, preds: &[Pred], was: Option<&El>, except: bool) -> Result<String> {
    let (read, kept) = predicates(was, except);
    let made: Vec<(String, String)> = preds.iter().map(|p| predicate_xml(p, &read)).collect();
    let inner = in_order(&PREDICATE_ORDER, &made, &kept)?;
    Ok(if inner.is_empty() { String::new() } else { format!("<t:{name}>{inner}</t:{name}>") })
}

/// A rule's actions written again: `acts`, and what `was` (the actions as the server had them)
/// holds that MailCraft doesn't show. `moved`: the rule as read moved mail (its folder one
/// listed here), its move one MailCraft showed; else a move it has is kept as it is.
fn actions_section(acts: &Acts, was: Option<&El>, moved: bool, folder_id: &dyn Fn(&str) -> Option<String>) -> Result<String> {
    // Read as at first: which parts were kept is what matters here, not where it moves mail
    // (the folders may have been listed again since).
    let (_, kept) = actions(was, &|_| moved.then(String::new));
    let mut made: Vec<(String, String)> = Vec::new();
    if !acts.categories.is_empty() {
        made.push(("AssignCategories".into(), strings("AssignCategories", &acts.categories)));
    }
    if acts.delete {
        made.push(("Delete".into(), "<t:Delete>true</t:Delete>".into()));
    }
    for (name, list) in
        [("ForwardAsAttachmentToRecipients", &acts.attached), ("ForwardToRecipients", &acts.forward), ("RedirectToRecipients", &acts.redirect)]
    {
        if !list.is_empty() {
            let xml = people(name, list, was.and_then(|w| w.child(name))).map_err(|bad| not_an_address(&bad))?;
            made.push((name.to_string(), xml));
        }
    }
    if acts.read {
        made.push(("MarkAsRead".into(), "<t:MarkAsRead>true</t:MarkAsRead>".into()));
    }
    match &acts.move_to {
        Some(Dest::Path(path)) => {
            let id = folder_id(path).ok_or_else(|| NetError::No(format!("there is no folder {path} on the server")))?;
            made.push(("MoveToFolder".into(), format!("<t:MoveToFolder><t:FolderId Id=\"{}\"/></t:MoveToFolder>", esc(&id))));
        }
        Some(Dest::Role(role)) => {
            let known = SPECIAL.iter().find(|(_, r)| r == role).map(|(n, _)| *n).or(matches!(role, FolderRole::Archive).then_some("archive"));
            let known = known.ok_or_else(|| cant("move mail to that folder"))?;
            made.push(("MoveToFolder".into(), format!("<t:MoveToFolder><t:DistinguishedFolderId Id=\"{known}\"/></t:MoveToFolder>")));
        }
        None => {}
    }
    if acts.stop {
        made.push(("StopProcessingRules".into(), "<t:StopProcessingRules>true</t:StopProcessingRules>".into()));
    }
    if acts.idle() && kept.is_empty() {
        return Err(cant("run without an action"));
    }
    Ok(format!("<t:Actions>{}</t:Actions>", in_order(&ACTION_ORDER, &made, &kept)?))
}
