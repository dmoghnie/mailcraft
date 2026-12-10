//! The session: a mailbox's rules on its server, which the server keeps and runs: an Exchange
//! mailbox's Inbox rules (issue #139, through EWS or Microsoft Graph, gap 26), with their
//! exceptions and forwarding, and an IMAP server's Sieve (issue #243), where MailCraft
//! keeps its rules in its own script. Asked for when the Rules dialog opens, changed by the
//! `rules.server…` commands, and shown as the server has them once it says.

use mailcraft_model::organize::{ADDRESS_MAX, FORWARD_MAX, NO_SERVER_RULES, Rule, ServerExtras, ServerRule, ServerRuleOp, ServerRules};

use super::*;

/// What is known of an account's rules on its server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ServerRulesState {
    /// Not asked for (or the account keeps none there).
    #[default]
    Unknown,
    /// Asked for, or a change on its way.
    Loading,
    /// As the server has them; `error`: why the last change wasn't made.
    Loaded { rules: ServerRules, error: Option<String> },
    /// The server gave none (reading them failed).
    Failed(String),
    /// The server keeps no rules MailCraft can change (an IMAP server without ManageSieve):
    /// nothing to show for it.
    NotOffered,
}

/// Why a change isn't made while Outlook's own copy of the rules is beside them, until it's
/// asked to remove it.
pub const OUTLOOK_LIST: &str =
    "Outlook keeps its own copy of these rules: changing them here removes it, with Outlook's rules that are turned off or run only on its computer";

/// Why an agent can't save a rule on the server that sends mail on to an address it didn't
/// before: a forward is the person's to type, in the Rules dialog.
pub const FORWARD_PERSON_ONLY: &str =
    "Only the person using MailCraft makes a rule on the server send mail on to an address (Home › Rules): mail would go to it without anyone seeing";

/// Whether an account keeps Exchange's rules on its server (through EWS or Microsoft Graph):
/// those that have exceptions and forward.
pub(crate) fn exchange_rules(config: &mailcraft_model::AccountConfig) -> bool {
    config.ews.is_some() || config.graph.is_some()
}

impl Session {
    /// The accounts whose rules can be on their server: Exchange's (EWS or Microsoft Graph), and
    /// IMAP accounts but those whose server said it keeps none.
    pub fn server_rule_accounts(&self) -> Vec<String> {
        self.accounts
            .iter()
            .filter(|a| exchange_rules(&a.config) || (a.config.is_imap() && a.server_rules != ServerRulesState::NotOffered))
            .map(|a| a.config.id.clone())
            .collect()
    }

    /// What is known of an account's rules on its server.
    pub fn server_rules(&self, account: &str) -> &ServerRulesState {
        static NONE: ServerRulesState = ServerRulesState::Unknown;
        self.account(account).map_or(&NONE, |a| &a.server_rules)
    }

    /// Ask an Exchange account's server for its rules.
    pub fn load_server_rules(&mut self, account: &str) -> CmdResult {
        let a = self.account_mut(account).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
        if !exchange_rules(&a.config) && !a.config.is_imap() {
            return Err(CmdError::Params("only an Exchange or IMAP account keeps rules on its server that MailCraft can show".into()));
        }
        a.server_rules = ServerRulesState::Loading;
        self.jobs.push(Job::GetServerRules { account: account.to_string() });
        Ok(serde_json::json!({"pending": true}))
    }

    /// The rules as last read from the server, for `rules.server` with `refresh` false.
    pub fn server_rules_json(&self, account: &str) -> serde_json::Value {
        match self.server_rules(account) {
            ServerRulesState::Loaded { rules, error } => serde_json::json!({"rules": rules, "error": error}),
            ServerRulesState::Loading => serde_json::json!({"pending": true}),
            ServerRulesState::Failed(e) => serde_json::json!({"error": e}),
            ServerRulesState::NotOffered => serde_json::json!({"offered": false}),
            ServerRulesState::Unknown => serde_json::json!({}),
        }
    }

    /// The rules as the server has them, or why there are none ([`Event::ServerRules`]).
    pub(crate) fn server_rules_read(&mut self, account: &str, rules: Option<ServerRules>, error: Option<String>) {
        let Some(a) = self.account_mut(account) else { return };
        a.server_rules = match (rules, error) {
            (Some(mut rules), error) => {
                for r in rules.rules.iter_mut().filter_map(|r| r.rule.as_mut()) {
                    // A rule on the server runs on this account's mail alone.
                    r.account = Some(account.to_string());
                }
                ServerRulesState::Loaded { rules, error }
            }
            (None, Some(e)) if e == NO_SERVER_RULES => ServerRulesState::NotOffered,
            (None, error) => ServerRulesState::Failed(error.unwrap_or_else(|| "the server gave no rules".into())),
        };
    }

    /// The rules as last read, ready to be changed: not while a change is on its way, nor
    /// beside Outlook's own copy of them unless `drop_outlook_list` says it goes.
    fn rules_to_change(&self, account: &str, drop_outlook_list: bool) -> std::result::Result<&ServerRules, CmdError> {
        match self.server_rules(account) {
            ServerRulesState::Loaded { rules, .. } if rules.outlook_list && !drop_outlook_list => Err(CmdError::Failed(OUTLOOK_LIST.into())),
            ServerRulesState::Loaded { rules, .. } => Ok(rules),
            ServerRulesState::Loading => Err(CmdError::Failed("the rules are being read from the server".into())),
            _ => Err(CmdError::Params("read the rules from the server first (rules.server)".into())),
        }
    }

    fn server_rule(rules: &ServerRules, id: &str) -> std::result::Result<ServerRule, CmdError> {
        rules.rules.iter().find(|r| r.id == id).cloned().ok_or_else(|| CmdError::Params(format!("no rule `{id}` on the server")))
    }

    /// Send changes to the server; the rules are shown as it has them once it says.
    fn change_server_rules(&mut self, account: &str, ops: Vec<ServerRuleOp>, drop_outlook_list: bool) -> CmdResult {
        if let Some(a) = self.account_mut(account) {
            a.server_rules = ServerRulesState::Loading;
        }
        let n = ops.len();
        // A rule written as Sieve sets a category as its keyword (issue #243).
        let keywords = self.prefs.categories.iter().map(|c| (c.name.clone(), c.keyword.clone())).collect();
        self.jobs.push(Job::SetServerRules { account: account.to_string(), ops, drop_outlook_list, keywords });
        Ok(serde_json::json!({"changes": n, "pending": true}))
    }

    /// A new rule on the server, last in the order, or the rule `id` made to do what `rule`
    /// says (its name and switch too), with `extras` beside it: its exceptions and where it
    /// sends mail on (an Exchange account's alone; `None`: as the rule has them, none for a new
    /// one). What MailCraft doesn't show of it stays as the server has it.
    pub fn save_server_rule(
        &mut self,
        account: &str,
        id: Option<&str>,
        rule: Rule,
        extras: Option<ServerExtras>,
        drop_outlook_list: bool,
    ) -> CmdResult {
        if rule.name.trim().is_empty() {
            return Err(CmdError::Params("a rule needs a name".into()));
        }
        let exchange = self.account(account).is_some_and(|a| exchange_rules(&a.config));
        if let Some(x) = &extras {
            if !exchange && !x.is_empty() {
                return Err(CmdError::Params("only an Exchange account's rules on the server have exceptions or send mail on".into()));
            }
            let sends = [&x.forward_to, &x.forward_attached_to, &x.redirect_to];
            if sends.iter().any(|l| l.len() > FORWARD_MAX || l.iter().any(|a| a.trim().is_empty() || a.chars().count() > ADDRESS_MAX)) {
                return Err(CmdError::Params(format!("a rule sends mail on to {FORWARD_MAX} addresses at most, none empty")));
            }
        }
        let rules = self.rules_to_change(account, drop_outlook_list)?;
        let op = match id {
            Some(id) => {
                let was = Self::server_rule(rules, id)?;
                if was.not_supported || was.rule.is_none() {
                    return Err(CmdError::Params("this rule was made in another program: it can be turned on or off, moved or deleted here".into()));
                }
                // What MailCraft doesn't show is the server's: never what the params say.
                let extras = extras.map_or_else(
                    || was.extras.clone(),
                    |x| ServerExtras { kept: was.extras.kept.clone(), kept_conditions: was.extras.kept_conditions, ..x },
                );
                let now = ServerRule { name: rule.name.trim().to_string(), enabled: rule.enabled, rule: Some(rule), extras, ..was.clone() };
                ServerRuleOp::Set { was, now }
            }
            None => {
                let extras = ServerExtras { kept: Vec::new(), kept_conditions: false, ..extras.unwrap_or_default() };
                if rule.filter.tests().is_empty() || (rule.actions.is_empty() && extras.sends_to().is_empty()) {
                    return Err(CmdError::Params("a rule needs a name, a condition and an action".into()));
                }
                let priority = rules.rules.iter().map(|r| r.priority).filter(|p| *p < u32::MAX).max().unwrap_or(0).saturating_add(1);
                let now = ServerRule {
                    name: rule.name.trim().to_string(),
                    priority,
                    enabled: rule.enabled,
                    rule: Some(rule),
                    extras,
                    ..Default::default()
                };
                ServerRuleOp::Create { now }
            }
        };
        self.change_server_rules(account, vec![op], drop_outlook_list)
    }

    /// Whether `rules.serverSave` with `params` would have a rule send mail on to an address it
    /// doesn't now (a new one's, any): what an agent never asks for ([`FORWARD_PERSON_ONLY`]).
    pub fn server_save_adds_forward(&self, params: &serde_json::Value) -> bool {
        let Some(x) = params.get("extras").filter(|x| !x.is_null()) else { return false };
        let Ok(x) = serde_json::from_value::<ServerExtras>(x.clone()) else { return true };
        let account = params.get("account").and_then(serde_json::Value::as_str).unwrap_or_default();
        let id = params.get("id").and_then(serde_json::Value::as_str);
        let was = match (self.server_rules(account), id) {
            (ServerRulesState::Loaded { rules, .. }, Some(id)) => rules.rules.iter().find(|r| r.id == id).map(|r| r.extras.clone()),
            (_, None) => Some(ServerExtras::default()),
            _ => None,
        };
        // A rule not read here: anything it sends on to is taken as added.
        was.is_none_or(|was| !x.added_sends(&was).is_empty())
    }

    /// Make MailCraft's rules on an IMAP server run again (issue #243): another program (SOGo's
    /// "Manage everything in SOGo") made its own filters the ones that run. Theirs still run,
    /// first, included by MailCraft's.
    pub fn resume_server_rules(&mut self, account: &str) -> CmdResult {
        if !self.rules_to_change(account, false)?.not_running {
            return Err(CmdError::Params("MailCraft's rules on this server are running already".into()));
        }
        self.change_server_rules(account, Vec::new(), false)
    }

    /// Turn the rule `id` on or off.
    pub fn switch_server_rule(&mut self, account: &str, id: &str, on: bool, drop_outlook_list: bool) -> CmdResult {
        let was = Self::server_rule(self.rules_to_change(account, drop_outlook_list)?, id)?;
        let now = ServerRule { enabled: on, rule: was.rule.clone().map(|r| Rule { enabled: on, ..r }), ..was.clone() };
        self.change_server_rules(account, vec![ServerRuleOp::Set { was, now }], drop_outlook_list)
    }

    /// Move the rule `id` one up (or down) the order: it and its neighbour change places.
    pub fn move_server_rule(&mut self, account: &str, id: &str, up: bool, drop_outlook_list: bool) -> CmdResult {
        let rules = self.rules_to_change(account, drop_outlook_list)?;
        let at = rules.rules.iter().position(|r| r.id == id).ok_or_else(|| CmdError::Params(format!("no rule `{id}` on the server")))?;
        let other = if up { at.checked_sub(1) } else { Some(at + 1).filter(|o| *o < rules.rules.len()) };
        let Some(other) = other else { return Ok(serde_json::json!({"changes": 0})) };
        let (Some(a), Some(b)) = (rules.rules.get(at).cloned(), rules.rules.get(other).cloned()) else {
            return Ok(serde_json::json!({"changes": 0}));
        };
        // Each takes the other's place (their numbers apart when the server gave them alike).
        let (pa, pb) = if a.priority == b.priority {
            let low = (at.min(other) + 1) as u32;
            if at < other { (low + 1, low) } else { (low, low + 1) }
        } else {
            (b.priority, a.priority)
        };
        let ops = vec![
            ServerRuleOp::Set { now: ServerRule { priority: pa, ..a.clone() }, was: a },
            ServerRuleOp::Set { now: ServerRule { priority: pb, ..b.clone() }, was: b },
        ];
        self.change_server_rules(account, ops, drop_outlook_list)
    }

    /// Delete the rule `id` from the server.
    pub fn delete_server_rule(&mut self, account: &str, id: &str, drop_outlook_list: bool) -> CmdResult {
        let was = Self::server_rule(self.rules_to_change(account, drop_outlook_list)?, id)?;
        if was.not_supported {
            return Err(CmdError::Params("this rule was made in a program that can do more than the server says: delete it there".into()));
        }
        self.change_server_rules(account, vec![ServerRuleOp::Delete { was }], drop_outlook_list)
    }
}
