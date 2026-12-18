//! `list_rules`, `change_rule` and `delete_rule`: the rules MailCraft runs on mail as it arrives
//! (Home › Rules), as MailCraft's AI sees them in a chat, and a change to one or its deletion,
//! made only once the person approves it. It sees only the rules of one account whose mail may
//! go to the chat's model, never those for every account, which act on mail it may not see.
//! Each rule is named by a hash of all of it: one changed since it was listed has another name,
//! so a change proposed for it, or approved after it changed, never lands on a rule the person
//! didn't see. A rule changed is checked as one `add_rule` proposes is (`new_rule.rs`); a change
//! and a deletion are put back with Undo.

use mailcraft_model::organize::Rule;

use super::super::context::cut;
use super::super::links::name;
use super::super::tools::Outcome;
use super::new_folder::short;
use super::new_rule::{no_folder, rule_said};
use super::*;
use crate::session::Undo;

/// The tools' names.
pub(in crate::session::ai::assistant) const LIST_RULES: &str = "list_rules";
pub(in crate::session::ai::assistant) const CHANGE_RULE: &str = "change_rule";
pub(in crate::session::ai::assistant) const DELETE_RULE: &str = "delete_rule";

/// The most rules listed at once (a person may have 500).
const LISTED_MOST: usize = 100;
/// The most of what a listed rule does said in its line, in characters (its tests can say
/// thousands).
const DOES_CHARS: usize = 600;
/// What a rule changed keeps, when the change doesn't give it.
const KEPT: [&str; 5] = ["name", "where", "actions", "stop", "sent"];

/// Why a chat begun by arriving mail changes no rule.
const BY_MAIL: &str = "a chat begun by arriving mail doesn't change or delete rules: a rule acts on all the mail that comes after. Say what should change in the report instead";
/// Why a rule changed or deleted can't be, approved: it isn't there as it was proposed.
const GONE: &str = "the rule has changed since, or was deleted: nothing changed";

/// What the tools call rule `r`: a hash of all of it, so one changed has another name.
pub(in crate::session::ai::assistant) fn rule_name(r: &Rule) -> String {
    name('r', &format!("rule:{}", serde_json::to_string(r).unwrap_or_default()))
}

/// What `change_rule` takes: a rule as `add_rule` does, all of it but its id optional, and
/// whether it's on; never its account. Its conditions and actions are said as `add_rule`'s
/// schema has them, which is loaded with it ([`super::super::tools`]), not said twice.
pub(in crate::session::ai::assistant) fn change_rule_schema() -> Value {
    let mut schema = add_rule_schema();
    if let Some(o) = schema.as_object_mut() {
        o.remove("$defs");
    }
    if let Some(p) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        p.remove("account");
        p.insert("where".into(), json!({"type": "object", "description": "All of what it looks at, as add_rule's `where`"}));
        p.insert("actions".into(), json!({"type": "array", "items": {"type": "object"}, "description": "All it does, as add_rule's `actions`"}));
        p.insert("id".into(), json!({"type": "string", "description": "The rule's id, as list_rules gives it"}));
        p.insert("on".into(), json!({"type": "boolean", "description": "false: turned off (kept, but not run); true: turned on"}));
    }
    schema["required"] = json!(["id"]);
    schema
}

/// How a rule reads on a card, before or after a change: its name when that changes, what it
/// does, and whether it's off.
fn as_it_reads(s: &Session, r: &Rule, renamed: bool) -> String {
    let name = if renamed { format!("“{}”, ", r.name) } else { String::new() };
    let off = if r.enabled { "" } else { " (off)" };
    format!("{name}{}{off}", rule_said(s, r))
}

/// A rule changed, in a line for its card: what it does before, and after.
pub(super) fn change_line(s: &Session, was: &Rule, now: &Rule) -> Phrase {
    let renamed = was.name != now.name;
    phrase!(
        "Change rule “{name}” for account {account}. Before: {before}. After: {after}",
        name = was.name.as_str(),
        account = was.account.as_deref().unwrap_or_default(),
        before = as_it_reads(s, was, renamed),
        after = as_it_reads(s, now, renamed)
    )
}

/// A rule deleted, in a line for its card: what it did, and that Undo puts it back.
pub(super) fn delete_line(s: &Session, r: &Rule) -> Phrase {
    let account = r.account.as_deref().unwrap_or_default();
    phrase!(
        "Delete rule “{name}” for account {account}: {rule}. Undo puts it back",
        name = r.name.as_str(),
        account = account,
        rule = as_it_reads(s, r, false)
    )
}

impl Session {
    /// The rules `profile` may see, each with its place among them all: those of one account
    /// whose mail may go to it.
    fn rules_for(&self, profile: &AiProfile) -> Vec<(usize, &Rule)> {
        let seen = |r: &Rule| r.account.as_deref().is_some_and(|a| self.unreadable(a, profile).is_none());
        self.rules.iter().enumerate().filter(|(_, r)| seen(r)).collect()
    }

    /// The account of the rule the tools call `id`, of any account: for a plugin's grant to
    /// say whether a change to it is the plugin's to propose.
    pub(in crate::session::ai::assistant) fn rule_account(&self, id: &str) -> Option<&str> {
        self.rules.iter().find(|r| rule_name(r) == id.trim()).and_then(|r| r.account.as_deref())
    }

    /// `list_rules`: the rules the model may see, in the order they run (each one's account is
    /// in the chat then).
    pub(in crate::session::ai::assistant) fn tool_list_rules(&self, chat: &mut Chat, profile: &AiProfile, input: &Value) -> Outcome {
        let only = input.get("account").and_then(Value::as_str).map(str::trim).filter(|a| !a.is_empty());
        if let Some(why) = only.and_then(|a| self.unreadable(a, profile)) {
            return Outcome::failed(phrase!("List the rules"), why);
        }
        let rules: Vec<&Rule> =
            self.rules_for(profile).into_iter().map(|(_, r)| r).filter(|r| only.is_none_or(|o| r.account.as_deref() == Some(o))).collect();
        let (mut out, mut data) = (Vec::new(), Vec::new());
        for r in rules.iter().take(LISTED_MOST) {
            let account = r.account.as_deref().unwrap_or_default();
            chat.holds(account);
            let (id, does) = (rule_name(r), rule_said(self, r));
            let on = if r.enabled { "on" } else { "off" };
            out.push(format!("[{id}] “{}” for account {account}, {on}: {}", r.name, cut(&does, DOES_CHARS)));
            data.push(json!({"id": id, "name": r.name, "account": account, "on": r.enabled, "does": does,
                "where": r.filter, "actions": r.actions, "stop": r.stop, "sent": r.sent}));
        }
        out.push(match rules.len() {
            0 => "No rules.".into(),
            n if n > LISTED_MOST => format!("{n} rules in all; these are the first {LISTED_MOST}."),
            n => format!("{n} rules, run in this order."),
        });
        let total = rules.len();
        Outcome::ran(phrase!("List the rules"), Vec::new(), out.join("\n"), json!({"rules": data, "total": total}))
    }

    /// The rule `input` names by its id, of those the chat's model may see: its place, and it.
    fn rule_named(&self, chat: &Chat, input: &Value) -> Result<(usize, Rule), String> {
        let id = input.get("id").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let id = id.ok_or("`id` is required: the rule's id, as list_rules gives it")?;
        let profile = self.assistant_profile(chat).map_err(|e| said(&e))?;
        let found = self.rules_for(&profile).into_iter().find(|(_, r)| rule_name(r) == id);
        found.map(|(at, r)| (at, r.clone())).ok_or_else(|| {
            format!("`{}` isn't the id of a rule list_rules gives (a rule changed since has another): list the rules again", short(id))
        })
    }

    /// The change `change_rule` asks for with `input`: the rule it names, with what's given in
    /// place of what it has, checked as `add_rule` checks a rule; why not, for the model.
    pub(super) fn rule_change_of(&mut self, chat: &Chat, input: &Value, checked: &Checked) -> Result<Change, String> {
        if chat.started_by_mail {
            return Err(BY_MAIL.into());
        }
        let (_, was) = self.rule_named(chat, input)?;
        let account = was.account.clone().unwrap_or_default();
        let mut given = serde_json::to_value(&was).map_err(|e| format!("the rule couldn't be read: {}", short(&e.to_string())))?;
        if let Some(o) = given.as_object_mut() {
            for k in KEPT {
                if let Some(v) = input.get(k) {
                    o.insert(k.into(), v.clone());
                }
            }
        }
        let rule: Rule = serde_json::from_value(given).map_err(|e| format!("the rule couldn't be read: {}", short(&e.to_string())))?;
        self.rule_refused(&account, &rule)?;
        let folder = |name: &str| self.folder_named(&account, name, checked)?.ok_or_else(|| no_folder(&account, name, checked, "changed"));
        let (mut now, _) = self.rule_written(rule, folder)?;
        now.enabled = input.get("on").and_then(Value::as_bool).unwrap_or(was.enabled);
        now.account = Some(account);
        if now == was {
            return Err("that's the rule as it is: give what changes".into());
        }
        Ok(Change::RuleChanged { was: Box::new(was), now: Box::new(now) })
    }

    /// The deletion `delete_rule` asks for with `input`: the rule it names; why not, for the
    /// model.
    pub(super) fn rule_deletion_of(&self, chat: &Chat, input: &Value) -> Result<Change, String> {
        if chat.started_by_mail {
            return Err(BY_MAIL.into());
        }
        let (_, rule) = self.rule_named(chat, input)?;
        Ok(Change::RuleDeleted(Box::new(rule)))
    }

    /// Change rule `was` to `now`, approved, with the categories it names that aren't there
    /// yet: what was done.
    pub(super) fn change_rule_made(&mut self, was: Rule, now: Rule) -> Result<String, String> {
        let at = self.rules.iter().position(|r| *r == was).ok_or(GONE)?;
        self.rule_categories_made(&now).map_err(|e| said(&e))?;
        let mut rules = self.rules.clone();
        if let Some(r) = rules.get_mut(at) {
            *r = now.clone();
        }
        self.set_rules(rules).map_err(|e| said(&e))?;
        let name = now.name.clone();
        self.remember(Undo::Rule { at, was: Box::new(was), now: Some(Box::new(now)) });
        Ok(format!("Done: rule “{name}” changed (Home › Rules). Undo puts it back as it was."))
    }

    /// Delete rule `rule`, approved: what was done.
    pub(super) fn delete_rule_made(&mut self, rule: Rule) -> Result<String, String> {
        let at = self.rules.iter().position(|r| *r == rule).ok_or(GONE)?;
        let rules: Vec<Rule> = self.rules.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, r)| r.clone()).collect();
        self.set_rules(rules).map_err(|e| said(&e))?;
        let name = rule.name.clone();
        self.remember(Undo::Rule { at, was: Box::new(rule), now: None });
        Ok(format!("Done: rule “{name}” deleted (Home › Rules). Undo puts it back."))
    }
}
