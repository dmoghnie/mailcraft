//! `add_rule`: a rule MailCraft's AI proposes in a chat, of the schema Home › Rules › Write a
//! rule from my words has the model fill in (`rule_words.rs`), read and checked as that one is,
//! and added only once the person approves it. It's for one account, whose mail the chat's model
//! may have; it moves mail to a folder of that account, or to one proposed beside it
//! (`new_folder.rs`), made first once approved: when that folder isn't there by then, the rule
//! is refused, never added. A rule that asks MailCraft's AI about each message as it arrives,
//! which would send the message to a model, is never added from a chat: the person writes it.

use mailcraft_model::organize::{Condition, Importance, Rule, RuleAction, TextOp, rule_schema};

use super::new_folder::{SHOWN, folder_path_shown, short};
use super::*;

/// The tool's name.
pub(in crate::session::ai::assistant) const ADD_RULE: &str = "add_rule";
/// Why a rule that asks MailCraft's AI isn't proposed.
const ASKS: &str = "a rule that asks MailCraft's AI about each message (`asks`) sends each arriving message to a model, so it's never added from a chat: the person can write it in Home › Rules › Write a rule from my words. Propose it without `asks`, or tell them that";
/// Why a chat begun by arriving mail proposes no rule.
const BY_MAIL: &str = "a chat begun by arriving mail doesn't propose rules: a rule stays, and acts on all the mail that comes after. Say what rule would help in the report instead";
/// Why a move to a role other than Archive or Junk isn't proposed: as the tool's schema says.
/// Any other role is a folder the card can't name (`other`: whichever folder of no role comes
/// first) or one arriving mail doesn't go to (Drafts, Sent Items), which Home › Rules can't show.
const ROLES: &str = "`moveToRole` moves mail to `archive` or `junk` only: `delete` moves it to Deleted Items, and `moveTo` to a folder by its path";

/// The most a rule proposed does (each of the actions at most once, and some categories).
const ACTIONS_MOST: usize = 10;

/// What the tool takes: the rule as "Write a rule from my words" has it written, a move to a
/// folder named as text, and the account it's for.
pub(in crate::session::ai::assistant) fn add_rule_schema() -> Value {
    let mut schema =
        rule_schema("The folder's path, as list_folders gives it, or its name; or a folder create_folder proposes beside the rule, by its name");
    schema["properties"]["account"] =
        json!({"type": "string", "description": "The account whose mail it files (its id); needed when there's more than one"});
    schema["required"] = json!(["name", "where", "actions"]);
    schema
}

impl Session {
    /// The rule `add_rule` asks for with `input`, checked for its account; why not, for the
    /// model.
    pub(super) fn new_rule_of(&mut self, chat: &Chat, input: &Value, checked: &Checked) -> Result<Change, String> {
        if chat.started_by_mail {
            return Err(BY_MAIL.into());
        }
        // Before anything of the account is looked at: whether it may be is the account's to say.
        if let Some(a) = input.get("account").and_then(Value::as_str).map(str::trim).filter(|a| !a.is_empty()) {
            self.readable_by(chat, a)?;
        }
        let account = self.account_said(input, "the rule is for")?;
        self.readable_by(chat, &account)?;
        let mut said = input.clone();
        if let Some(o) = said.as_object_mut() {
            o.remove("account");
        }
        let rule: Rule = serde_json::from_value(said).map_err(|e| format!("the rule couldn't be read: {}", short(&e.to_string())))?;
        self.rule_refused(&account, &rule)?;
        let folder = |name: &str| self.folder_named(&account, name, checked)?.ok_or_else(|| no_folder(&account, name, checked, "added"));
        let (mut rule, _) = self.rule_written(rule, folder)?;
        rule.account = Some(account);
        Ok(Change::Rule(Box::new(rule)))
    }

    /// Why `rule`, proposed for `account`, isn't added (as it's read, before its folders are
    /// looked for): it asks MailCraft's AI, moves mail elsewhere than the account's folders or
    /// to one it hasn't, gives an empty category, or is larger than its card can show.
    pub(super) fn rule_refused(&self, account: &str, rule: &Rule) -> Result<(), String> {
        if rule.filter.question().is_some() {
            return Err(ASKS.into());
        }
        if rule.actions.iter().any(|a| matches!(a, RuleAction::MoveToAccount { .. })) {
            return Err("a rule proposed here moves mail only to a folder of its own account (`moveTo`)".into());
        }
        if rule.actions.iter().any(|a| matches!(a, RuleAction::MoveToRole(r) if !matches!(r, FolderRole::Archive | FolderRole::Junk))) {
            return Err(ROLES.into());
        }
        // A rule moving mail to a folder the account hasn't would leave it where it is, saying
        // nothing, as a move by role to it is refused (`move_messages`).
        let role = |a: &RuleAction| match a {
            RuleAction::MoveToRole(r) => Some(*r),
            RuleAction::Delete => Some(FolderRole::Trash),
            _ => None,
        };
        if let Some(r) = rule.actions.iter().filter_map(role).find(|r| self.account(account).and_then(|x| x.folder(*r)).is_none()) {
            return Err(format!(
                "account {account} has no folder `{}`, so the rule would leave the mail where it is: list_folders names them",
                r.code()
            ));
        }
        if rule.actions.iter().any(|a| matches!(a, RuleAction::Categorize(c) if c.trim().is_empty())) {
            return Err("a category it gives is empty: name one".into());
        }
        // Hostile input (a script's strings run to a MiB, its arrays to 10,000 items): a rule
        // the card says all of, as the person approves it, no larger than it shows.
        if rule.actions.len() > ACTIONS_MOST {
            return Err(format!("a rule does at most {ACTIONS_MOST} things"));
        }
        if rule.filter.tests().into_iter().filter_map(text_of).any(|v| v.chars().count() > SHOWN) {
            return Err(format!("a text it looks for is longer than {SHOWN} characters: give a shorter part of it"));
        }
        Ok(())
    }

    /// Add `rule`, approved, with the categories it names that aren't there yet: what was done.
    pub(super) fn add_rule_made(&mut self, rule: Rule) -> Result<String, String> {
        let name = rule.name.clone();
        self.rule_added(rule).map_err(|e| said(&e))?;
        Ok(format!("Done: rule “{name}” added (Home › Rules). It acts on mail as it arrives."))
    }
}

/// Why a rule finds no folder `folder` in `account`: as it's proposed, or approved, to be made
/// (the folder proposed beside it declined, or not made), when it isn't `done` (added, changed).
pub(super) fn no_folder(account: &str, folder: &str, checked: &Checked, done: &str) -> String {
    let folder = short(folder);
    if checked.to_make() {
        return format!(
            "not {done}: the rule moves mail to `{folder}`, and account {account} has no such folder (one proposed with create_folder is made only once the person approves it)"
        );
    }
    format!("account {account} has no folder `{folder}`: list_folders names them, and create_folder proposes a new one (propose the rule beside it)")
}

/// What rule `r` does, in a line for its card, as Home › Rules says it: "New rule “Receipts”
/// for account work: if it is from “shop.example”: move to Receipts".
pub(super) fn card_line(s: &Session, r: &Rule) -> Phrase {
    phrase!(
        "New rule “{name}” for account {account}: {rule}",
        name = r.name.as_str(),
        account = r.account.as_deref().unwrap_or_default(),
        rule = rule_said(s, r)
    )
}

/// What rule `r` does, in words, as Home › Rules says it: "if it is from “shop.example”: move
/// to Clients › Receipts"; and, when it keeps later rules from running, that too (Home › Rules shows it
/// as a box ticked, which a card hasn't: a change to it alone would read the same before and
/// after).
pub(super) fn rule_said(s: &Session, r: &Rule) -> String {
    let account = r.account.as_deref().unwrap_or_default();
    let actions: Vec<String> = r
        .actions
        .iter()
        .map(|a| match a {
            RuleAction::MoveTo(f) => format!("move to {}", folder_path_shown(s, account, f)),
            RuleAction::MoveToAccount { account, folder } => format!("move to {} ({account})", folder_path_shown(s, account, folder)),
            RuleAction::MoveToRole(role) => format!("move to {}", role.label().unwrap_or("its folder")),
            RuleAction::MarkRead => "mark read".into(),
            RuleAction::Flag => "flag".into(),
            RuleAction::Pin => "pin".into(),
            RuleAction::Categorize(c) => format!("categorize {}", short(c)),
            RuleAction::Delete => "delete".into(),
            RuleAction::CopyTo { account: to, folder } => {
                format!("copy to {}", folder_path_shown(s, to.as_deref().unwrap_or(account), folder))
            }
        })
        .collect();
    let mail = if r.sent { "mail you send" } else { "it" };
    let stop = if r.stop { "; later rules don't run on mail it matches" } else { "" };
    format!("if {mail} {}: {}{stop}", condition_said(&r.filter), actions.join(", "))
}

/// The text test `c` looks for, if it's one.
fn text_of(c: &Condition) -> Option<&str> {
    match c {
        Condition::From { value, .. } | Condition::To { value, .. } | Condition::Subject { value, .. } => Some(value),
        Condition::AnyText { value, .. } | Condition::Preview { value, .. } | Condition::ListId { value, .. } => Some(value),
        Condition::Header { value, .. } => Some(value),
        _ => None,
    }
}

/// Condition `c` in words, as Home › Rules says it; a combination inside another in brackets.
/// As deep as a rule may nest, which a rule proposed was checked for.
fn condition_said(c: &Condition) -> String {
    let part = |c: &Condition| match c {
        Condition::All { of } | Condition::Any { of } if of.len() > 1 => format!("({})", condition_said(c)),
        _ => condition_said(c),
    };
    let text = |field: &str, op: &TextOp, value: &str| {
        let value = short(value);
        let op = match op {
            TextOp::Contains => format!("contains “{value}”"),
            TextOp::Is => format!("is “{value}”"),
            TextOp::StartsWith => format!("starts with “{value}”"),
            TextOp::EndsWith => format!("ends with “{value}”"),
        };
        format!("has {field} that {op}")
    };
    match c {
        Condition::All { of } => of.iter().map(part).collect::<Vec<_>>().join(" and "),
        Condition::Any { of } => of.iter().map(part).collect::<Vec<_>>().join(" or "),
        Condition::Not { of } => format!("not ({})", condition_said(of)),
        Condition::From { value, op: TextOp::Contains } => format!("is from “{}”", short(value)),
        Condition::To { value, op: TextOp::Contains } => format!("is sent to “{}”", short(value)),
        Condition::Subject { value, op: TextOp::Contains } => format!("has “{}” in its subject", short(value)),
        Condition::AnyText { value, op: TextOp::Contains } => format!("mentions “{}”", short(value)),
        Condition::ListId { value, op: TextOp::Contains } => format!("is from the list “{}”", short(value)),
        Condition::From { value, op } => text("a sender", op, value),
        Condition::To { value, op } => text("a recipient", op, value),
        Condition::Subject { value, op } => text("a subject", op, value),
        Condition::AnyText { value, op } => text("a sender, recipient or subject", op, value),
        Condition::ListId { value, op } => text("a mailing list", op, value),
        // Its feed's id is MailCraft's own, never a name to say: a rule made from a feed, which
        // a model can't write (it's left out of the schema it fills).
        Condition::Feed { .. } => "is an item of a news feed".into(),
        Condition::Preview { value, op } => text("text", op, value),
        Condition::Header { name, value, op } => text(&format!("a header {}", short(name)), op, value),
        Condition::HeaderExists { name } => format!("has a header {}", short(name)),
        Condition::HasAttachment => "has attachments".into(),
        Condition::Bulk => "is list mail".into(),
        Condition::Importance { value: Importance::High } => "is of high importance".into(),
        Condition::Importance { value: Importance::Low } => "is of low importance".into(),
        Condition::Larger { kb } => format!("is larger than {kb} KB"),
        Condition::Smaller { kb } => format!("is smaller than {kb} KB"),
        Condition::Asks { question } => format!("gets a yes from MailCraft's AI to “{}”", short(question)),
        Condition::Every => "is any message".into(),
    }
}
