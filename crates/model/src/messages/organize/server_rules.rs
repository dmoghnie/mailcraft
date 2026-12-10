//! A mailbox's own rules, kept and run by its server, as MailCraft shows and changes them: an
//! Exchange mailbox's Inbox rules (issue #139), and on an IMAP server MailCraft's rules written as
//! Sieve through ManageSieve (issue #243). Each one as the server has it, and as MailCraft's own
//! [`Rule`] when what it does can be said as one, else shown as it is and only turned on or
//! off, renamed, moved or deleted. An Exchange rule's exceptions and forwarding are beside it
//! ([`ServerExtras`], gap 26), and what MailCraft doesn't show of it is kept as it is.

use serde::{Deserialize, Serialize};

use super::{Condition, Rule};

/// One of the mailbox's rules on the server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerRule {
    /// The server's id for it (changed when Outlook saves the rules again).
    pub id: String,
    pub name: String,
    /// Its place in the order the server runs them, from 1.
    pub priority: u32,
    pub enabled: bool,
    /// The server can't run it as it is (Outlook's "this rule is in error").
    #[serde(default)]
    pub in_error: bool,
    /// Made in a program that can do more than the server can say: it can't be changed here.
    #[serde(default)]
    pub not_supported: bool,
    /// What it does as MailCraft's own rule, when all of it can be said so; `None`: shown, run
    /// and kept as it is.
    #[serde(default)]
    pub rule: Option<Rule>,
    /// Its conditions, exceptions and actions as the server wrote them: sent back as they came
    /// whenever only its name, order or switch changes, and compared to see whether another
    /// program changed it meanwhile.
    #[serde(default)]
    pub raw: String,
    /// What it does beside what `rule` says: its exceptions, forwarding, and the parts MailCraft
    /// doesn't show, kept as they are (gap 26).
    #[serde(default, skip_serializing_if = "ServerExtras::is_empty")]
    pub extras: ServerExtras,
}

/// What an Exchange rule does beside what MailCraft's own rules say (gap 26): its exceptions,
/// where it sends mail on, and the names of its parts MailCraft doesn't show. Those parts go
/// back to the server as they came whenever the rule is changed here; a change that can't
/// leave them so is refused.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerExtras {
    /// Mail any of these tests match is left alone (Outlook's "except if"): tests alone, none
    /// combined.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<Condition>,
    /// Sent on, as a new message from the mailbox, to these addresses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forward_to: Vec<String>,
    /// Sent on, attached to a new message, to these addresses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forward_attached_to: Vec<String>,
    /// Sent on as it came (its sender kept) to these addresses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redirect_to: Vec<String>,
    /// Its parts MailCraft doesn't show or change, by what they are ([`KEPT_REPLY`] and the
    /// like, else the server's own name): kept as they are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<String>,
    /// Some of its conditions are among the parts kept: a rule whose `filter` holds no test
    /// looks at what MailCraft doesn't show. Without them, it has no conditions and runs on
    /// every message (Outlook's "apply to every message").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept_conditions: bool,
}

/// A kept part that replies with a message saved in the mailbox (a template, Outlook's "have
/// server reply using a specific message"): MailCraft shows it, and keeps it as it is.
pub const KEPT_REPLY: &str = "replyWithMessage";

/// The most addresses one of a rule's forwards holds, and the longest one: what's past them is
/// refused.
pub const FORWARD_MAX: usize = 100;
pub const ADDRESS_MAX: usize = 320;

impl ServerExtras {
    pub fn is_empty(&self) -> bool {
        *self == ServerExtras::default()
    }

    /// Every address it sends mail on to, each once, as written.
    pub fn sends_to(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for a in self.forward_to.iter().chain(&self.forward_attached_to).chain(&self.redirect_to) {
            if !out.iter().any(|o| o.trim().eq_ignore_ascii_case(a.trim())) {
                out.push(a.as_str());
            }
        }
        out
    }

    /// The addresses it sends mail on to that `was` didn't: a forward added (none when it only
    /// keeps or drops those it had).
    pub fn added_sends(&self, was: &ServerExtras) -> Vec<String> {
        let had = was.sends_to();
        self.sends_to().into_iter().filter(|a| !had.iter().any(|h| h.trim().eq_ignore_ascii_case(a.trim()))).map(str::to_string).collect()
    }
}

/// Whether `address` is outside the organisation of `own` (the mailbox's address): its domain
/// isn't the mailbox's, nor one under it. One without a domain (a name from the directory, whose
/// address the server didn't give) can't be told: it isn't said to be, and [`unseen_address`]
/// says so.
pub fn outside(address: &str, own: &str) -> bool {
    let domain = |a: &str| a.trim().rsplit_once('@').map(|(_, d)| d.trim().trim_end_matches('>').to_lowercase());
    match (domain(address), domain(own)) {
        (Some(d), Some(mine)) => d != mine && !d.ends_with(&format!(".{mine}")),
        (Some(_), None) => true,
        (None, _) => false,
    }
}

/// Whether `address` is a name from the directory, without the address it stands for (the
/// server gave an Exchange directory path): where mail to it goes, inside the organisation or
/// out, can't be told.
pub fn unseen_address(address: &str) -> bool {
    !address.contains('@')
}

/// The mailbox's rules on the server, in the order it runs them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerRules {
    /// Outlook keeps its own copy of the rules beside the server's: changing them here removes
    /// it, and with it Outlook's rules that are turned off or run only on its computer.
    pub outlook_list: bool,
    pub rules: Vec<ServerRule>,
    /// Sieve: the user's other script, which MailCraft's runs first and leaves as it is (one
    /// another program keeps, such as a webmail's filters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_script: Option<String>,
    /// Sieve: MailCraft's rules are kept on the server but don't run: another program made its
    /// own script the one that runs. Saving a rule makes MailCraft's run again, with that one.
    #[serde(default)]
    pub not_running: bool,
}

/// What a server that keeps no rules MailCraft can change says (an IMAP server without
/// ManageSieve): its account has no rules on the server to show.
pub const NO_SERVER_RULES: &str = "this server keeps no rules MailCraft can change (no ManageSieve)";

/// A change to the mailbox's rules on the server. `Set` holds a rule twice (as read, and as it
/// becomes): left unboxed, as the ops are few and live for one save of the Rules dialog.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum ServerRuleOp {
    /// A new rule, made of MailCraft's own (`now.rule`).
    Create {
        now: ServerRule,
    },
    /// `was` (as it was read) becomes `now`: what MailCraft can say of it changed when `now.rule`
    /// differs from `was.rule`, else only its name, order or switch.
    Set {
        was: ServerRule,
        now: ServerRule,
    },
    Delete {
        was: ServerRule,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_outside_when_its_domain_is_another_organisations() {
        assert!(outside("me@phone.example", "zoe@contoso.example"));
        assert!(!outside("Ana@Contoso.example", "zoe@contoso.example"));
        assert!(!outside("ana@eu.contoso.example", "zoe@contoso.example"), "a domain under the mailbox's");
        assert!(outside("ana@notcontoso.example", "zoe@contoso.example"), "not merely ending alike");
        assert!(!outside("Ana Lopez", "zoe@contoso.example"), "a name from the directory");
        assert!(unseen_address("Ana Lopez") && !unseen_address("ana@contoso.example"), "can't be told");
    }

    #[test]
    fn a_forward_added_is_told_from_one_kept() {
        let was = ServerExtras { forward_to: vec!["a@x.example".into()], ..Default::default() };
        let kept = ServerExtras { redirect_to: vec!["A@x.example".into()], ..Default::default() };
        assert!(kept.added_sends(&was).is_empty(), "the same address, sent on another way");
        assert!(ServerExtras::default().added_sends(&was).is_empty(), "one dropped");
        let added = ServerExtras { forward_to: vec!["a@x.example".into(), "b@y.example".into()], ..Default::default() };
        assert_eq!(added.added_sends(&was), ["b@y.example"]);
    }
}
