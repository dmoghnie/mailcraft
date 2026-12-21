//! Whether an action in a Chrome page may submit a form (owner decision, 2026-12-21): the policy
//! MailCraft sends with each operation, as AI settings and the chat's approvals stand, which the
//! extension's page code decides by. A form's submit button clicked, Enter pressed in a form, or
//! a download started by a submit button: allowed on sites the chat approved, asked each time
//! (the page names the button and where the form sends, and MailCraft asks the person), or off.
//! A form that sends to a site the chat hasn't approved is asked about first, whatever the
//! setting. Passwords and file fields stay the person's: no policy reaches them.

use serde::{Deserialize, Serialize};

use super::site_ok;

/// The most sites a policy names: those approved in a chat.
pub const CHROME_FORM_SITES_MOST: usize = 256;

/// What a form's submission may do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChromeSubmit {
    /// Submitted, when the form sends to the page's site or to one of the policy's sites.
    Allow,
    /// Not submitted: the page says which button and where it sends, for MailCraft to ask.
    Ask,
    /// Refused: never submitted. What an operation sent without a policy gets.
    #[default]
    Off,
}

/// The policy sent with an operation: what a submission may do, and the sites approved in the
/// chat, which a form may send to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChromeFormPolicy {
    pub submit: ChromeSubmit,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<String>,
}

impl ChromeFormPolicy {
    /// The policy, when its sites are sites and not too many of them.
    pub fn checked(self) -> Result<Self, &'static str> {
        (self.sites.len() <= CHROME_FORM_SITES_MOST && self.sites.iter().all(|s| site_ok(s))).then_some(self).ok_or("give at most 256 sites")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_form_policy_goes_as_the_extension_reads_it_and_is_off_unless_said() {
        let policy = ChromeFormPolicy { submit: ChromeSubmit::Ask, sites: vec!["shop.example".into()] };
        assert_eq!(serde_json::to_value(&policy).unwrap(), json!({"submit": "ask", "sites": ["shop.example"]}));
        assert_eq!(ChromeFormPolicy::default().submit, ChromeSubmit::Off, "nothing said is nothing submitted");
        let read: ChromeFormPolicy = serde_json::from_value(json!({"submit": "allow"})).unwrap();
        assert_eq!(read, ChromeFormPolicy { submit: ChromeSubmit::Allow, sites: Vec::new() });
        assert!(serde_json::from_value::<ChromeFormPolicy>(json!({"submit": "always"})).is_err());
        assert!(serde_json::from_value::<ChromeFormPolicy>(json!({"submit": "allow", "passwords": true})).is_err(), "nothing else");
        assert!(read.checked().is_ok());
        for bad in [vec!["Shop.example".to_string()], vec!["a b".into()], vec!["a.example".into(); CHROME_FORM_SITES_MOST + 1]] {
            assert!(ChromeFormPolicy { submit: ChromeSubmit::Allow, sites: bad }.checked().is_err());
        }
    }
}
