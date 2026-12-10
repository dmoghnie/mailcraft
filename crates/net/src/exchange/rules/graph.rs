//! Microsoft Graph: the mailbox's Inbox rules (`/me/mailFolders/inbox/messageRules`, gap 26),
//! read as MailCraft's own rules with their exceptions and forwarding beside, and changed as
//! EWS's are: a section MailCraft didn't change isn't sent (the server keeps it), one it changed
//! is sent whole, the predicates and actions MailCraft doesn't show in it as the server gave
//! them. Graph changes one rule a request: a rule another program changed since it was read is
//! left alone, as EWS's are.

use mailcraft_model::organize::{Importance, Rule, RuleAction, ServerExtras, ServerRule, ServerRuleOp, ServerRules};
use serde_json::{Map, Value, json};

use super::{
    Acts, Dest, Field, KEPT_IN_THE_WAY, Person, Pred, acts_of, cant, except_of, filter_of, not_an_address, people_kept, preds_of_except,
    preds_of_filter, texts_read,
};
use crate::graph::{Client, seg};
use crate::{NetError, Result};

/// Where Graph keeps the Inbox's rules.
const RULES: &str = "/me/mailFolders/inbox/messageRules";
/// Rules read at most.
const MAX_RULES: usize = 1000;
/// The most of a rule's conditions, exceptions and actions kept to send back as they came.
const MAX_RAW: usize = 64 * 1024;

impl Client {
    /// The mailbox's rules on the server; `folder_path` says the path here of a folder a rule
    /// names by its id (`None`: one MailCraft doesn't list, and that part is kept as it is).
    pub fn inbox_rules(&self, folder_path: &dyn Fn(&str) -> Option<String>) -> Result<ServerRules> {
        Ok(rules_of(&self.all(RULES, MAX_RULES)?, folder_path))
    }

    /// Change the mailbox's rules on the server, each rule set or deleted first checked against
    /// what the server has now ([`crate::ews::CHANGED_ELSEWHERE`]), every change written before
    /// any is sent (one refused leaves the rest unsent). `folder_id` gives the server's id of a
    /// folder a rule moves mail to.
    pub(crate) fn update_inbox_rules(
        &self,
        ops: &[ServerRuleOp],
        folder_path: &dyn Fn(&str) -> Option<String>,
        folder_id: &dyn Fn(&Dest) -> Option<String>,
    ) -> Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        let now = self.inbox_rules(folder_path)?;
        let mut sends: Vec<(&str, String, Option<Value>)> = Vec::new();
        for op in ops {
            if let ServerRuleOp::Set { was, .. } | ServerRuleOp::Delete { was } = op
                && !now.rules.iter().any(|r| r.id == was.id && r.raw == was.raw)
            {
                return Err(NetError::No(crate::ews::CHANGED_ELSEWHERE.into()));
            }
            sends.push(match op {
                ServerRuleOp::Create { now } => ("POST", RULES.to_string(), Some(rule_json(now, None, folder_id)?)),
                ServerRuleOp::Set { was, now } => ("PATCH", format!("{RULES}/{}", seg(&was.id)), Some(rule_json(now, Some(was), folder_id)?)),
                ServerRuleOp::Delete { was } => ("DELETE", format!("{RULES}/{}", seg(&was.id)), None),
            });
        }
        for (method, path, body) in sends {
            match (method, body) {
                ("POST", Some(b)) => drop(self.post(&path, &b)?),
                (method, body) => {
                    let bytes = body.map(|b| serde_json::to_vec(&b)).transpose().map_err(|e| NetError::Protocol(e.to_string()))?;
                    self.send_raw(method, &path, "application/json", bytes.unwrap_or_default())?;
                }
            }
        }
        Ok(())
    }
}

/// The rules of a listing of them, in the order the server runs them.
fn rules_of(list: &[Value], folder_path: &dyn Fn(&str) -> Option<String>) -> ServerRules {
    let mut rules: Vec<ServerRule> = list.iter().take(MAX_RULES).filter_map(|r| read_rule(r, folder_path)).collect();
    rules.sort_by_key(|r| r.priority);
    ServerRules { rules, ..Default::default() }
}

/// The rules in a listing of them (its JSON) as MailCraft reads them, each folder named by its
/// id: what the fuzz target reads.
pub fn read_rules_answer(json: &str) -> Result<ServerRules> {
    let v: Value = serde_json::from_str(json).map_err(|e| NetError::Protocol(format!("Graph: {e}")))?;
    let list = v.get("value").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    Ok(rules_of(list, &|id| Some(id.to_string())))
}

/// A rule's conditions, exceptions and actions as they're written to the server (a JSON object
/// of them), each folder named by its path: the fuzz target's round trip.
pub fn rule_written(rule: &Rule, extras: &ServerExtras) -> Result<String> {
    let (all, _) = sections(rule, extras, None, &by_path)?;
    Ok(Value::Object(all).to_string())
}

/// A rule read from the server (`was`), changed here to `rule` and `extras`, as all it does
/// would be on the server once the change is sent (what wasn't changed as it was), each folder
/// named by its path: the fuzz target's round trip of an edit.
pub fn rule_written_over(was: &ServerRule, rule: &Rule, extras: &ServerExtras) -> Result<String> {
    let (all, _) = sections(rule, extras, Some(was), &by_path)?;
    Ok(Value::Object(all).to_string())
}

/// A folder named by its path (the fuzz target's), a special one by `@` and its role.
fn by_path(d: &Dest) -> Option<String> {
    Some(match d {
        Dest::Path(p) => p.clone(),
        Dest::Role(r) => format!("@{r:?}"),
    })
}

/// Whether a part of a rule says nothing: absent, `null`, `false` or an empty list.
fn nothing(v: &Value) -> bool {
    match v {
        Value::Null | Value::Bool(false) => true,
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

/// A rule's section (`conditions`, `exceptions` or `actions`), its parts that say nothing left out.
fn section<'a>(v: &'a Value, name: &str) -> Vec<(&'a String, &'a Value)> {
    v.get(name).and_then(Value::as_object).map(|m| m.iter().filter(|(_, x)| !nothing(x)).collect()).unwrap_or_default()
}

/// A rule as the server gave it; `None` when it has no id or holds more than is kept.
fn read_rule(v: &Value, folder_path: &dyn Fn(&str) -> Option<String>) -> Option<ServerRule> {
    let id = v.get("id").and_then(Value::as_str).filter(|i| !i.is_empty() && i.len() <= 1024)?.to_string();
    let parts: Map<String, Value> = ["conditions", "exceptions", "actions"]
        .iter()
        .filter_map(|n| v.get(*n).filter(|x| x.is_object()).map(|x| (n.to_string(), x.clone())))
        .collect();
    let raw = Value::Object(parts).to_string();
    if raw.len() > MAX_RAW {
        log::info!("an Inbox rule on the server holds more than MailCraft keeps: left out");
        return None;
    }
    let flag = |name: &str| v.get(name).and_then(Value::as_bool) == Some(true);
    let name: String = v.get("displayName").and_then(Value::as_str).unwrap_or("").chars().take(256).collect();
    let (conditions, kept_c) = predicates(&section(v, "conditions"), false);
    let (exceptions, kept_e) = predicates(&section(v, "exceptions"), true);
    let (acts, kept_a) = actions(&section(v, "actions"), folder_path);
    let mut kept: Vec<String> = Vec::new();
    for k in kept_c.iter().chain(&kept_e).chain(&kept_a) {
        if !kept.contains(k) {
            kept.push((*k).clone());
        }
    }
    let conditions: Vec<Pred> = conditions.into_iter().map(|(p, _)| p).collect();
    let exceptions: Vec<Pred> = exceptions.into_iter().map(|(p, _)| p).collect();
    let enabled = flag("isEnabled");
    let rule =
        Rule { name: name.clone(), enabled, account: None, filter: filter_of(&conditions), actions: acts.actions, stop: acts.stop, sent: false };
    let extras = ServerExtras {
        except: except_of(&exceptions),
        forward_to: acts.forward,
        forward_attached_to: acts.attached,
        redirect_to: acts.redirect,
        kept,
        kept_conditions: !kept_c.is_empty(),
    };
    let priority = v.get("sequence").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok()).unwrap_or(u32::MAX);
    Some(ServerRule { id, name, priority, enabled, in_error: flag("hasError"), not_supported: flag("isReadOnly"), rule: Some(rule), raw, extras })
}

/// A list of strings, when it holds strings alone.
fn strings(v: &Value) -> Option<Vec<String>> {
    texts_read(v.as_array()?.iter().map(|s| s.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?)
}

/// A recipient as MailCraft says it: its address, or its name when it has no address people
/// write.
fn recipient_text(r: &Value) -> Option<String> {
    let e = r.get("emailAddress")?;
    let address = e.get("address").and_then(Value::as_str).unwrap_or("").trim();
    let name = e.get("name").and_then(Value::as_str).unwrap_or("").trim();
    let said = if address.contains('@') || name.is_empty() { address } else { name };
    (!said.is_empty()).then(|| said.to_string())
}

/// The people of a list of recipients, each said.
fn people(v: &Value) -> Option<Vec<String>> {
    texts_read(v.as_array()?.iter().map(recipient_text).collect::<Option<Vec<_>>>()?)
}

/// A size range's least and most kilobytes (a 0, or a part not there, says nothing).
fn size(v: &Value) -> Option<Pred> {
    let m = v.as_object()?;
    if m.keys().any(|k| k != "minimumSize" && k != "maximumSize" && k != "@odata.type") {
        return None;
    }
    let kb = |k: &str| m.get(k).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
    let (min, max) = (kb("minimumSize"), kb("maximumSize"));
    (min.is_some() || max.is_some()).then_some(Pred::Size { min, max })
}

/// The predicate a part of a rule's conditions or exceptions is, as MailCraft reads it: `None`
/// for one kept as it is.
fn predicate(name: &str, v: &Value) -> Option<Pred> {
    Some(match name {
        "bodyContains" => Pred::Texts(Field::Body, strings(v)?),
        "recipientContains" => Pred::Texts(Field::To, strings(v)?),
        "senderContains" => Pred::Texts(Field::From, strings(v)?),
        "subjectContains" => Pred::Texts(Field::Subject, strings(v)?),
        "fromAddresses" => Pred::Texts(Field::From, people(v)?),
        "sentToAddresses" => Pred::Texts(Field::To, people(v)?),
        "hasAttachments" if v.as_bool() == Some(true) => Pred::Attachments,
        "importance" => match v.as_str()? {
            "high" => Pred::Importance(Importance::High),
            "low" => Pred::Importance(Importance::Low),
            _ => return None,
        },
        "withinSizeRange" => size(v)?,
        _ => return None,
    })
}

/// A section of predicates: those MailCraft reads (each of a kind once; of exceptions, only
/// those any one of whose tests excepts), each with its name and value as the server gave them;
/// and the names of those kept as they are.
fn predicates<'a>(parts: &[(&'a String, &'a Value)], except: bool) -> (Vec<(Pred, (&'a String, &'a Value))>, Vec<&'a String>) {
    let mut read: Vec<(Pred, (&String, &Value))> = Vec::new();
    let mut kept = Vec::new();
    for (name, v) in parts {
        match predicate(name, v) {
            Some(p) if !read.iter().any(|(q, _)| q.slot() == p.slot()) && (!except || p.exceptable()) => read.push((p, (*name, *v))),
            _ => kept.push(*name),
        }
    }
    (read, kept)
}

/// A rule's actions as MailCraft reads them.
#[derive(Default)]
struct ReadActs {
    actions: Vec<RuleAction>,
    stop: bool,
    forward: Vec<String>,
    attached: Vec<String>,
    redirect: Vec<String>,
}

/// A rule's actions: those MailCraft reads, and the names of those kept as they are.
fn actions<'a>(parts: &[(&'a String, &'a Value)], folder_path: &dyn Fn(&str) -> Option<String>) -> (ReadActs, Vec<&'a String>) {
    let mut r = ReadActs::default();
    let mut kept = Vec::new();
    for (name, v) in parts {
        let on = v.as_bool() == Some(true);
        let read = match name.as_str() {
            "stopProcessingRules" if on => {
                r.stop = true;
                true
            }
            "delete" if on => {
                r.actions.push(RuleAction::Delete);
                true
            }
            "markAsRead" if on => {
                r.actions.push(RuleAction::MarkRead);
                true
            }
            "assignCategories" => strings(v).map(|c| r.actions.extend(c.into_iter().map(RuleAction::Categorize))).is_some(),
            "moveToFolder" => v.as_str().and_then(folder_path).map(|p| r.actions.push(RuleAction::MoveTo(p))).is_some(),
            "forwardTo" => people(v).map(|l| r.forward = l).is_some(),
            "forwardAsAttachmentTo" => people(v).map(|l| r.attached = l).is_some(),
            "redirectTo" => people(v).map(|l| r.redirect = l).is_some(),
            _ => false,
        };
        if !read {
            kept.push(*name);
        }
    }
    (r, kept)
}

/// A rule's body for `POST` (new) or `PATCH` (`was` changed): its name, order and switch, and
/// the sections of what it does that changed (all of them for a new rule).
fn rule_json(now: &ServerRule, was: Option<&ServerRule>, folder_id: &dyn Fn(&Dest) -> Option<String>) -> Result<Value> {
    let mut body = Map::new();
    body.insert("displayName".into(), json!(now.name.trim()));
    body.insert("sequence".into(), json!(now.priority.max(1)));
    body.insert("isEnabled".into(), json!(now.enabled));
    match (&now.rule, was) {
        (Some(rule), was) => {
            let (all, changed) = sections(rule, &now.extras, was, folder_id)?;
            body.extend(all.into_iter().filter(|(k, _)| changed.contains(&k.as_str())));
        }
        // Only its name, order or switch.
        (None, Some(_)) => {}
        (None, None) => return Err(NetError::No("a new rule on the server needs a condition and an action".into())),
    }
    Ok(Value::Object(body))
}

/// `rule` and `extras` (changed here, or new when `was` is `None`) as a rule's sections: each
/// whose part MailCraft shows is the same as the server had it, and the names of those changed.
fn sections(
    rule: &Rule,
    extras: &ServerExtras,
    was: Option<&ServerRule>,
    folder_id: &dyn Fn(&Dest) -> Option<String>,
) -> Result<(Map<String, Value>, Vec<&'static str>)> {
    let old = match was {
        Some(w) if w.rule.is_none() => {
            return Err(NetError::No("this rule was made in another program: it can be turned on or off, moved or deleted here".into()));
        }
        Some(w) => w.rule.as_ref().map(|r| (r, &w.extras)),
        None => None,
    };
    let parts: Value = was.and_then(|w| serde_json::from_str(&w.raw).ok()).unwrap_or(Value::Null);
    let mut all = Map::new();
    let mut changed = Vec::new();
    let mut keep = |name: &'static str, same: bool, make: &dyn Fn() -> Result<Map<String, Value>>| -> Result<()> {
        // The same as the server had it: as it was (none, when it had none).
        match (same, parts.get(name)) {
            (true, Some(v)) => drop(all.insert(name.into(), v.clone())),
            (true, None) => {}
            (false, _) => {
                all.insert(name.into(), Value::Object(make()?));
                changed.push(name);
            }
        }
        Ok(())
    };
    keep("conditions", old.is_some_and(|(r, _)| r.filter == rule.filter), &|| {
        let made = predicates_json(&preds_of_filter(&rule.filter)?, &section(&parts, "conditions"), false)?;
        if made.is_empty() { Err(cant("run without a condition")) } else { Ok(made) }
    })?;
    keep("exceptions", old.is_some_and(|(_, x)| x.except == extras.except), &|| {
        predicates_json(&preds_of_except(&extras.except)?, &section(&parts, "exceptions"), true)
    })?;
    let sends = |x: &ServerExtras| (x.forward_to.clone(), x.forward_attached_to.clone(), x.redirect_to.clone());
    let same_actions = old.is_some_and(|(r, x)| (&r.actions, r.stop, sends(x)) == (&rule.actions, rule.stop, sends(extras)));
    let moved = old.is_some_and(|(r, _)| r.actions.iter().any(|a| matches!(a, RuleAction::MoveTo(_))));
    keep("actions", same_actions, &|| actions_json(&acts_of(rule, extras)?, &section(&parts, "actions"), moved, folder_id))?;
    // A new rule without exceptions says none.
    if was.is_none() && all.get("exceptions").is_some_and(|e| e.as_object().is_some_and(Map::is_empty)) {
        all.remove("exceptions");
        changed.retain(|c| *c != "exceptions");
    }
    Ok((all, changed))
}

/// Parts made here and those kept (as the server gave them) as one section; refused when a made
/// one is of a kind kept (it would change that part).
fn merged(made: Vec<(String, Value)>, kept: &[(&String, &Value)]) -> Result<Map<String, Value>> {
    if made.iter().any(|(n, _)| kept.iter().any(|(k, _)| *k == n)) {
        return Err(NetError::No(KEPT_IN_THE_WAY.into()));
    }
    let mut out: Map<String, Value> = kept.iter().map(|(k, v)| ((*k).clone(), (*v).clone())).collect();
    out.extend(made);
    Ok(out)
}

/// People as recipients: those of `was` (the same part as the server gave it) as they came, a
/// new one by its address. The first text that's neither, when one is.
fn recipients(texts: &[String], was: Option<&Value>) -> std::result::Result<Value, String> {
    let old: Vec<Value> = was.and_then(Value::as_array).cloned().unwrap_or_default();
    let each = people_kept(texts, &old, recipient_text)?;
    Ok(Value::Array(
        each.into_iter()
            .map(|p| match p {
                Person::Kept(r) => r.clone(),
                Person::New(address) => json!({"emailAddress": {"address": address}}),
            })
            .collect(),
    ))
}

/// A section of predicates written again: `preds` (each as the server gave it where it's the
/// same, people kept as they came), and what `was` holds that MailCraft doesn't show.
fn predicates_json(preds: &[Pred], was: &[(&String, &Value)], except: bool) -> Result<Map<String, Value>> {
    let (read, kept) = predicates(was, except);
    let kept: Vec<(&String, &Value)> = was.iter().filter(|(k, _)| kept.contains(k)).copied().collect();
    let mut made = Vec::new();
    for p in preds {
        let had = read.iter().find(|(q, _)| q.slot() == p.slot());
        if let Some((q, (name, v))) = had
            && q == p
        {
            made.push(((*name).clone(), (*v).clone()));
            continue;
        }
        made.push(match p {
            Pred::Texts(field, texts) => {
                let people_name = match field {
                    Field::From => Some("fromAddresses"),
                    Field::To => Some("sentToAddresses"),
                    _ => None,
                };
                let by_people =
                    had.and_then(|(_, (n, v))| (Some(n.as_str()) == people_name).then_some(*v)).and_then(|v| recipients(texts, Some(v)).ok());
                match (by_people, people_name) {
                    (Some(list), Some(n)) => (n.to_string(), list),
                    _ => {
                        let name = match field {
                            Field::Body => "bodyContains",
                            Field::To => "recipientContains",
                            Field::From => "senderContains",
                            Field::Subject => "subjectContains",
                        };
                        (name.to_string(), json!(texts.iter().map(|t| t.trim()).collect::<Vec<_>>()))
                    }
                }
            }
            Pred::Attachments => ("hasAttachments".into(), json!(true)),
            Pred::Importance(i) => ("importance".into(), json!(if *i == Importance::High { "high" } else { "low" })),
            Pred::Size { min, max } => {
                let mut range = Map::new();
                if let Some(kb) = min {
                    range.insert("minimumSize".into(), json!(kb));
                }
                if let Some(kb) = max {
                    range.insert("maximumSize".into(), json!(kb));
                }
                ("withinSizeRange".into(), Value::Object(range))
            }
        });
    }
    merged(made, &kept)
}

/// A rule's actions written again: `acts`, and what `was` holds that MailCraft doesn't show.
/// `moved`: the rule as read moved mail to a folder listed here (else its move is kept as it is).
fn actions_json(acts: &Acts, was: &[(&String, &Value)], moved: bool, folder_id: &dyn Fn(&Dest) -> Option<String>) -> Result<Map<String, Value>> {
    let (_, kept) = actions(was, &|_| moved.then(String::new));
    let kept: Vec<(&String, &Value)> = was.iter().filter(|(k, _)| kept.contains(k)).copied().collect();
    let before = |name: &str| was.iter().find(|(k, _)| k.as_str() == name).map(|(_, v)| *v);
    let mut made: Vec<(String, Value)> = Vec::new();
    if !acts.categories.is_empty() {
        made.push(("assignCategories".into(), json!(acts.categories)));
    }
    if acts.delete {
        made.push(("delete".into(), json!(true)));
    }
    if acts.read {
        made.push(("markAsRead".into(), json!(true)));
    }
    for (name, list) in [("forwardTo", &acts.forward), ("forwardAsAttachmentTo", &acts.attached), ("redirectTo", &acts.redirect)] {
        if !list.is_empty() {
            made.push((name.into(), recipients(list, before(name)).map_err(|bad| not_an_address(&bad))?));
        }
    }
    if let Some(d) = &acts.move_to {
        let id = folder_id(d).ok_or_else(|| match d {
            Dest::Path(p) => NetError::No(format!("there is no folder {p} on the server")),
            Dest::Role(_) => cant("move mail to that folder"),
        })?;
        made.push(("moveToFolder".into(), json!(id)));
    }
    if acts.stop {
        made.push(("stopProcessingRules".into(), json!(true)));
    }
    if acts.idle() && kept.is_empty() {
        return Err(cant("run without an action"));
    }
    merged(made, &kept)
}
