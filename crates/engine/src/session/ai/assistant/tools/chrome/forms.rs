//! Forms submitted in the person's Chrome (owner decision, 2026-12-21): a form's submit button
//! clicked (`chrome_click`, `chrome_download`) or Enter pressed in a form (`chrome_key`). The
//! page decides by the policy sent with each operation ([`ChromeFormPolicy`]): AI settings'
//! Submitting forms (allowed on approved sites, the default; ask each time; off) and the sites
//! the chat approved. Asked each time, or when the form sends to a site the chat hasn't approved,
//! the page submits nothing and names the button and the site it sends to; MailCraft asks the
//! person on a card (the site's approval first, on the same card), and approved, the action goes
//! again with that one submission allowed. A blocked domain is refused. Passwords and file fields
//! no policy reaches: the page keeps them the person's. A kept script's `browser()` sends the
//! policy that's off, so it never submits one.

use mailcraft_model::job::{CHROME_FORM_SITES_MOST, ChromeFormPolicy, ChromeSubmit};

use super::*;
use crate::ChromeFiles;

/// The longest button text a card names, in characters.
const BUTTON_SHOWN: usize = 80;
/// Why a form's submission is refused while the setting is off.
pub(super) const FORMS_OFF: &str = "submitting forms in Chrome is off in AI settings: nothing was submitted. The person submits it";

/// A form's submission the page didn't make, to ask about: the site it sends to, and its
/// button's text (empty when it has none, or for Enter in a form without one).
pub(super) struct FormAsked {
    pub(super) site: String,
    pub(super) button: String,
}

/// What the page said of a form it didn't submit for `op`: none for any other answer, else the
/// form, or why what it said can't be used.
pub(super) fn form_asked(op: &ChromeOp, value: &Value) -> Option<Result<FormAsked, String>> {
    if value["refused"] != "form" || !matches!(op, ChromeOp::Click { .. } | ChromeOp::Key { .. } | ChromeOp::Download { .. }) {
        return None;
    }
    let named = value["site"].as_str().unwrap_or_default();
    // Only a plain hostname, as the page writes one: nothing that reads as another address.
    let Some(site) = chrome_site(&format!("https://{named}/")).filter(|s| s == named) else {
        return Some(Err("Chrome didn't say where the form sends: nothing was submitted".into()));
    };
    let button: String = value["button"].as_str().unwrap_or_default().chars().filter(|c| !c.is_control()).take(BUTTON_SHOWN).collect();
    Some(Ok(FormAsked { site, button: button.trim().to_string() }))
}

impl Session {
    /// The form policy an operation of chat `chat` goes with: as AI settings say, or allowed for
    /// the one submission the person approved on a card (`approved`), never while the setting is
    /// off; a form may send to the page's site or one approved in the chat.
    pub(super) fn chrome_form_policy(&self, chat: &str, approved: bool) -> ChromeFormPolicy {
        let submit = match self.prefs.ai.chrome_forms {
            ChromeFiles::Off => ChromeSubmit::Off,
            _ if approved => ChromeSubmit::Allow,
            ChromeFiles::Approved => ChromeSubmit::Allow,
            ChromeFiles::Ask => ChromeSubmit::Ask,
        };
        // The latest approved, should a chat have approved more than a policy names.
        let sites = self
            .chrome_link(chat)
            .map(|l| l.sites.iter().skip(l.sites.len().saturating_sub(CHROME_FORM_SITES_MOST)).cloned().collect())
            .unwrap_or_default();
        ChromeFormPolicy { submit, sites }
    }

    /// Chrome didn't submit the form call `call` of chat `chat` would have (`asked`), on
    /// connection `binding`: `op` proposed again, on a card naming the button and the site (and
    /// asking for the site the form sends to first, when the chat hasn't approved it). What the
    /// card says, or why it can't be asked: a blocked site, the setting off, Chrome gone.
    pub(super) fn chrome_form_card(&mut self, chat: &Chat, call: &str, binding: u64, op: ChromeOp, asked: FormAsked) -> Result<Phrase, String> {
        if self.prefs.ai.chrome_forms == ChromeFiles::Off {
            return Err(FORMS_OFF.into());
        }
        if ScriptHttp::host_blocked(&asked.site, &self.prefs.ai.script_blocked_hosts) {
            return Err(format!("the form sends to {}, which is blocked in AI settings: nothing was submitted", asked.site));
        }
        let link = self.chrome_link(&chat.id).filter(|l| l.binding == binding).ok_or("Chrome disconnected from this chat or moved to another")?;
        let unapproved = !link.approved(&asked.site);
        let host = op.sites().first().cloned().unwrap_or_default();
        let what = if asked.button.is_empty() {
            phrase!("Submit a form on {site} in Chrome", site = host.as_str())
        } else {
            phrase!("Submit “{button}” on {site} in Chrome", button = asked.button.as_str(), site = host.as_str())
        };
        self.chrome_propose(&chat.id, call, Proposal { binding, op, form: Some(asked.site.clone()) });
        if !unapproved {
            return Ok(what);
        }
        let allow = phrase!("Let MailCraft's AI use {sites} in Chrome", sites = asked.site.as_str());
        Ok(phrase!("{call}: {args}", call = allow, args = what))
    }
}
