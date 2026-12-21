//! What MailCraft's AI may do with files in the person's Chrome (owner decision, 2026-12-20):
//! downloads into a chat, and uploads of a chat's files; and whether it submits forms there
//! (owner decision, 2026-12-21). Each is allowed on the sites the chat already approved (as the
//! owner chose), asked each time, or off. Sites themselves are approved
//! one by one in the chat, and an approval lasts until the connection ends or moves; the person
//! can forget one here. Changing these is the person's alone (`agents::PERSON_ONLY`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CmdError, CommandSpec, Session, p};

const WHERE: &str = "AI settings";

/// How one of these may be done in Chrome: a file moved between a chat and a site, or a form
/// submitted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChromeFiles {
    /// On a site the chat approved, unasked; elsewhere the site's card comes first.
    #[default]
    Approved,
    /// A card for each one, naming the file and the site.
    Ask,
    Off,
}

impl ChromeFiles {
    pub const ALL: [ChromeFiles; 3] = [ChromeFiles::Approved, ChromeFiles::Ask, ChromeFiles::Off];

    pub fn code(self) -> &'static str {
        match self {
            ChromeFiles::Approved => "approved",
            ChromeFiles::Ask => "ask",
            ChromeFiles::Off => "off",
        }
    }

    fn from_code(code: &str) -> Option<ChromeFiles> {
        ChromeFiles::ALL.into_iter().find(|m| m.code() == code)
    }

    pub fn is_default(&self) -> bool {
        *self == ChromeFiles::Approved
    }
}

/// The settings as the commands answer them.
pub(crate) fn chrome_shown(s: &Session) -> Value {
    let ai = &s.prefs.ai;
    json!({"downloads": ai.chrome_downloads.code(), "uploads": ai.chrome_uploads.code(), "forms": ai.chrome_forms.code()})
}

fn mode(v: &Value) -> Result<ChromeFiles, CmdError> {
    p::req_str(v, "mode").ok().and_then(ChromeFiles::from_code).ok_or_else(|| CmdError::Params("`mode`: approved, ask or off".into()))
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("ai.chromeDownloads", "Choose whether MailCraft's AI downloads files in Chrome", WHERE, |s, v| {
            s.prefs.ai.chrome_downloads = mode(v)?;
            Ok(chrome_shown(s))
        })
        .params(r#"{"mode": "approved"|"ask"|"off"} (approved: on sites the chat approved, unasked; ask: a card for each; off: never)"#),
        CommandSpec::new("ai.chromeUploads", "Choose whether MailCraft's AI uploads the chat's files in Chrome", WHERE, |s, v| {
            s.prefs.ai.chrome_uploads = mode(v)?;
            Ok(chrome_shown(s))
        })
        .params(r#"{"mode": "approved"|"ask"|"off"} (approved: on sites the chat approved, unasked; ask: a card for each; off: never)"#),
        CommandSpec::new("ai.chromeForms", "Choose whether MailCraft's AI submits forms in Chrome", WHERE, |s, v| {
            s.prefs.ai.chrome_forms = mode(v)?;
            Ok(chrome_shown(s))
        })
        .params(r#"{"mode": "approved"|"ask"|"off"} (approved: on sites the chat approved, unasked; ask: a card naming the button and the site; off: never. Passwords stay the person's whatever it says)"#),
        CommandSpec::new("ai.chromeForgetSite", "Forget a site approved for Chrome in a chat", WHERE, |s, v| {
            let chat = p::req_str(v, "chat")?;
            let site = p::req_str(v, "site")?;
            if !s.chrome_forget_site(chat, site) {
                return Err(CmdError::Params("that chat's Chrome connection hasn't that site approved".into()));
            }
            Ok(chrome_shown(s))
        })
        .params(r#"{"chat": string, "site": string} (the chat holding Chrome, and a site approved in it: asked again next time)"#),
    ]
}
