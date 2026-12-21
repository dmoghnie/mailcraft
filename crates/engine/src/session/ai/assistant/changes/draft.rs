//! A message the assistant writes saved to Drafts rather than opened (`write_message` with
//! `save: "drafts"`): filed in its account's Drafts, never sent, and nothing opens in the window.
//! Undo deletes it again while it's there as it was saved ([`crate::session::Undo::DraftSaved`]),
//! so Always allow may cover it; opening one for the person stays a proposal.

use mailcraft_mime::ReplyMode;
use mailcraft_model::{MessageKey, addr};

use super::*;
use crate::session::{Compose, Undo};

/// What `write_message` says of a message to keep in Drafts.
pub(in crate::session::ai::assistant) const SAVE_DRAFTS: &str = "drafts";

/// A message the assistant writes, approved: who it's to and copied to, its subject and text,
/// the message it answers, the account it's from, and the files it carries.
pub(in crate::session::ai::assistant) struct Written {
    pub(super) to: String,
    pub(super) cc: String,
    pub(super) subject: String,
    pub(super) body: String,
    pub(super) reply_to: Option<MessageKey>,
    pub(super) account: Option<String>,
    pub(super) files: Vec<mailcraft_mime::OutAttachment>,
}

/// Whom an answer to `m` goes to when the model doesn't say: its sender, but for a document
/// MailCraft's AI filed (`filing.rs`), which nobody sent.
pub(super) fn answered_to(m: &mailcraft_model::Summary) -> String {
    if mailcraft_mime::is_filed_address(&m.from.email) { String::new() } else { m.from.to_string() }
}

/// What a card says of the files a message carries: ` with 2 files: budget.xlsx, plan.pdf`.
pub(super) fn with_files(files: &[mailcraft_mime::OutAttachment]) -> Part {
    match files {
        [] => Part::Text(String::new()),
        [one] => Part::Phrase(phrase!(" with {file}", file = one.name.as_str())),
        many => Part::Phrase(phrase!(
            " with {n} files: {files}",
            n = many.len(),
            files = many.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// A new message's line: whom it's to and what about, where it says, and the files it carries;
/// saved in Drafts (`draft`), or opened to send.
pub(super) fn write_line(to: &str, subject: &str, draft: bool, files: &[mailcraft_mime::OutAttachment]) -> Phrase {
    let to = to.trim().trim_end_matches(';').to_string();
    let subject = subject.trim().to_string();
    let with = with_files(files);
    match (draft, to.is_empty(), subject.is_empty()) {
        (false, true, true) => phrase!("Write a message{with}", with = with),
        (false, false, true) => phrase!("Write a message to {to}{with}", to = to, with = with),
        (false, true, false) => phrase!("Write a message{with}: {subject}", with = with, subject = subject),
        (false, false, false) => phrase!("Write a message to {to}{with}: {subject}", to = to, with = with, subject = subject),
        (true, true, true) => phrase!("Save a message{with} in Drafts", with = with),
        (true, false, true) => phrase!("Save a message to {to}{with} in Drafts", to = to, with = with),
        (true, true, false) => phrase!("Save a message{with} in Drafts: {subject}", with = with, subject = subject),
        (true, false, false) => phrase!("Save a message to {to}{with} in Drafts: {subject}", to = to, with = with, subject = subject),
    }
}

impl Session {
    /// The account a message written is saved in: the one it names, else the one that answers
    /// the message it answers, else the one shown.
    pub(in crate::session::ai::assistant) fn draft_account(&self, reply_to: Option<&MessageKey>, account: Option<&str>) -> Option<String> {
        account
            .map(str::to_string)
            .or_else(|| reply_to.map(|k| self.sending_account(k.account.clone())))
            .or_else(|| self.current_account().map(|a| self.sending_account(a.config.id.clone())))
    }

    /// The message written, filed in its account's Drafts, with Undo deleting it again.
    pub(super) fn draft_named(&mut self, Written { to, cc, subject, body, reply_to, account, files }: Written) -> Result<String, String> {
        let answered = match &reply_to {
            Some(k) => Some(self.shared_of(k).ok_or("the message it answers isn't there any more")?),
            None => None,
        };
        let account = self.draft_account(reply_to.as_ref(), account.as_deref()).ok_or("there's no account to save it in")?;
        let from = self.account(&account).map(|a| a.config.new_mail_from().to_string()).ok_or("there's no such account")?;
        let mut c = Compose {
            id: self.fresh_id(),
            account: account.clone(),
            from: from.clone(),
            html: self.prefs.compose_html,
            font: self.prefs.compose_font.clone(),
            size: self.prefs.compose_size,
            ..Default::default()
        };
        let to = match (&answered, to.is_empty()) {
            (Some(m), true) => answered_to(m),
            _ => to,
        };
        if let Ok(list) = addr::parse_list(&to) {
            c.to = addr::format_field(&list);
        }
        if let Ok(list) = addr::parse_list(&cc) {
            c.cc = addr::format_field(&list);
        }
        c.subject = match &answered {
            Some(m) if subject.is_empty() && m.subject.to_ascii_lowercase().starts_with("re:") => m.subject.clone(),
            Some(m) if subject.is_empty() => format!("Re: {}", m.subject),
            _ => subject,
        };
        if let Some(m) = &answered {
            c.in_reply_to.clone_from(&m.message_id);
            c.references = m.references.iter().cloned().chain(std::iter::once(m.message_id.clone()).filter(|id| !id.is_empty())).collect();
            c.source = Some(m.key.clone());
            c.mode = Some(ReplyMode::Reply);
        }
        let signature = self.signature_for(&account, &from, answered.is_some());
        self.style_signature_in(&mut c, signature.as_ref());
        let text = format!("{}\n", body.trim_end());
        let styles = mailcraft_mime::rich::Styles::plain(&text);
        mailcraft_mime::rich::splice(&mut c.body, &mut c.styles, 0..0, &text, &styles);
        c.attachments = files;
        let message_id = self.file_draft(&c).map_err(|e| said(&e))?;
        let at = self.clock.now;
        self.remember(Undo::DraftSaved { account, message_id, at });
        Ok("Saved in Drafts, not sent: the person opens it there to check and send it.".into())
    }
}
