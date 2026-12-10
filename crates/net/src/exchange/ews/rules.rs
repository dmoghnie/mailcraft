//! EWS: the mailbox's Inbox rules, kept and run by the server (issue #139; `GetInboxRules` and
//! `UpdateInboxRules`, MS-OXWSRULES): read as MailCraft's own rules, with their exceptions and
//! forwarding beside (gap 26), and changed without losing what MailCraft doesn't show of them:
//! those parts go back as the server wrote them.

use mailcraft_model::organize::{Rule, ServerExtras, ServerRule, ServerRuleOp, ServerRules};

use super::*;

mod reading;
mod writing;
use reading::read_rule;
use writing::rule_xml;

/// Rules read at most.
const MAX_RULES: usize = 1000;

/// How a rule's folder is told: by its id on the server, or by the name of a special folder.
pub enum RuleFolder<'a> {
    Id(&'a str),
    Distinguished(&'a str),
}

/// Why a rule set or deleted here isn't: another program changed the rules since they were read.
pub const CHANGED_ELSEWHERE: &str = "the rules were changed in another program meanwhile: they're read again";

impl Client {
    /// The mailbox's rules on the server; `folder_path` says the path here of a folder a rule
    /// names (`None`: one MailCraft doesn't list, and the rule is kept as it is).
    pub fn inbox_rules(&self, folder_path: &dyn Fn(RuleFolder<'_>) -> Option<String>) -> Result<ServerRules> {
        rules_in(&self.call("<m:GetInboxRules/>")?, folder_path)
    }

    /// Change the mailbox's rules on the server. A rule set or deleted is first checked against
    /// what the server has now: another program (Outlook saving its rules gives each a new id)
    /// may have changed it since it was read, and it's then left alone ([`CHANGED_ELSEWHERE`]).
    /// `folder_id` gives the server's id of a folder here (its path); `drop_outlook_list`
    /// removes Outlook's own copy of the rules, which the server won't change them beside.
    pub fn update_inbox_rules(
        &self,
        ops: &[ServerRuleOp],
        drop_outlook_list: bool,
        folder_path: &dyn Fn(RuleFolder<'_>) -> Option<String>,
        folder_id: &dyn Fn(&str) -> Option<String>,
    ) -> Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        let now = self.inbox_rules(folder_path)?;
        let mut xml = String::new();
        for op in ops {
            if let ServerRuleOp::Set { was, .. } | ServerRuleOp::Delete { was } = op
                && !now.rules.iter().any(|r| r.id == was.id && r.raw == was.raw)
            {
                return Err(NetError::No(CHANGED_ELSEWHERE.into()));
            }
            xml.push_str(&match op {
                ServerRuleOp::Create { now } => format!("<t:CreateRuleOperation>{}</t:CreateRuleOperation>", rule_xml(None, now, None, folder_id)?),
                ServerRuleOp::Set { was, now } => {
                    format!("<t:SetRuleOperation>{}</t:SetRuleOperation>", rule_xml(Some(&was.id), now, Some(was), folder_id)?)
                }
                ServerRuleOp::Delete { was } => format!("<t:DeleteRuleOperation><t:RuleId>{}</t:RuleId></t:DeleteRuleOperation>", esc(&was.id)),
            });
        }
        let doc = self.call(&format!(
            "<m:UpdateInboxRules><m:RemoveOutlookRuleBlob>{drop_outlook_list}</m:RemoveOutlookRuleBlob><m:Operations>{xml}</m:Operations></m:UpdateInboxRules>"
        ))?;
        let answer = doc.find("UpdateInboxRulesResponse").ok_or_else(|| NetError::Protocol("no UpdateInboxRulesResponse".into()))?;
        if answer.attr("ResponseClass") == Some("Error") {
            let code = answer.text_of("ResponseCode").unwrap_or("");
            // What was wrong with the rule, as the server says it.
            let why = answer.find("RuleValidationError").and_then(|e| e.text_of("ErrorMessage")).or(answer.text_of("MessageText")).unwrap_or(code);
            return Err(NetError::No(match code {
                "ErrorOutlookRuleBlobExists" => "Outlook keeps its own copy of these rules: it has to be removed to change them here".into(),
                _ => why.to_string(),
            }));
        }
        Ok(())
    }
}

/// The rules in an answer to `GetInboxRules`.
fn rules_in(doc: &El, folder_path: &dyn Fn(RuleFolder<'_>) -> Option<String>) -> Result<ServerRules> {
    let answer = doc.find("GetInboxRulesResponse").ok_or_else(|| NetError::Protocol("no GetInboxRulesResponse".into()))?;
    check_message(answer)?;
    let outlook_list = answer.text_of("OutlookRuleBlobExists") == Some("true");
    let mut rules: Vec<ServerRule> = answer
        .child("InboxRules")
        .map(|l| l.children("Rule").take(MAX_RULES).filter_map(|r| read_rule(r, folder_path)).collect())
        .unwrap_or_default();
    rules.sort_by_key(|r| r.priority);
    Ok(ServerRules { outlook_list, rules, ..Default::default() })
}

/// The rules in an answer to `GetInboxRules` (its XML) as MailCraft reads them, each folder
/// named by its id (a special one by `@` and its name): what the fuzz target reads.
pub fn read_rules_answer(xml: &str) -> Result<ServerRules> {
    rules_in(&parse(xml), &|f| {
        Some(match f {
            RuleFolder::Id(id) => id.to_string(),
            RuleFolder::Distinguished(name) => format!("@{name}"),
        })
    })
}

/// A rule's conditions, exceptions and actions as they're written to the server, each folder
/// named by its path: the fuzz target's round trip.
pub fn rule_written(rule: &Rule, extras: &ServerExtras) -> Result<String> {
    writing::written_over(rule, extras, None, &|p| Some(p.to_string()))
}

/// A rule read from the server (`was`), changed here to `rule` and `extras`, as its conditions,
/// exceptions and actions are written back, each folder named by its path: the fuzz target's
/// round trip of an edit.
pub fn rule_written_over(was: &ServerRule, rule: &Rule, extras: &ServerExtras) -> Result<String> {
    writing::written_over(rule, extras, Some(was), &|p| Some(p.to_string()))
}
