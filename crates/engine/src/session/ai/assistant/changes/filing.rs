//! `file_as_message` (fork issue 228): files the chat holds (those `make_file` made,
//! `chrome_download` brought or a kept script fetched, `tools/made.rs`) put into a mail folder,
//! each as a message that carries it: from its source (`mailcraft_mime::filed_message`, which
//! says why its address is one no mail goes to), dated the item's own day, with a short text.
//! Up to [`MADE_MAIL_MAX`] in one call, into one folder, on one card.
//!
//! A change to the mailbox as the others are: proposed, made once approved, put back by Undo
//! (the messages deleted again, [`Undo::Filed`]), and so one Always allow may cover
//! (`allowing.rs`), but never into Deleted Items or Junk Email, nor for an item filed before.
//! Never in a run arriving mail started, by a helper, or under a skill that only reads; a kept
//! script's call is the model's own, with the same refusals.
//!
//! The same item isn't filed twice in an account (`ledger.rs`): refused, said when and where it
//! was filed, unless the call says `again`, which its card says and the person always decides.
//!
//! Into an account on this computer the message is filed at once; on a server the network layer
//! puts it there ([`Job::FileMade`]: IMAP `APPEND`, and what JMAP, Exchange and Graph have for
//! it), and says which went ([`mailcraft_model::Event::MadeFiled`]). The record keeps the
//! folder's name, the size and how it went: never the file's name, its subject nor its text.

use mailcraft_mime::{Filed, OutAttachment};
use mailcraft_model::job::{MADE_MAIL_MAX, MadeMail};
use mailcraft_model::{AiTool, EmailAddress, FolderRole, Job};
use sha2::{Digest, Sha256};

use super::new_folder::{folder_part, folder_shown, short};
use super::*;
use crate::session::Undo;
use crate::{AiLogEntry, SkillTools};

mod ledger;
#[cfg(test)]
mod tests;

use ledger::FiledEntry;
pub(in crate::session::ai::assistant) use ledger::FiledKept;

/// The tool's name.
pub(in crate::session::ai::assistant) const FILE_AS_MESSAGE: &str = "file_as_message";
/// What the record says a filing was for.
const FILE_PURPOSE: &str = "file as message";
/// The longest source name, subject, item id and text, in characters.
const SOURCE_MOST: usize = 80;
const SUBJECT_MOST: usize = 200;
const ID_MOST: usize = 120;
const TEXT_MOST: usize = 4_000;

/// `file_as_message`, as the model is told it.
pub(in crate::session::ai::assistant) fn tool() -> AiTool {
    AiTool {
        name: FILE_AS_MESSAGE.into(),
        description: "Propose filing this chat's files into a mail folder as messages. Each carries its file, from its source, dated the item's day, read. The person approves it; Undo deletes them. An item filed before is refused. Example: {\"folder\": \"Letters\", \"source\": \"PostScan Mail\", \"items\": [{\"file\": \"f1\", \"subject\": \"American Express statement\", \"date\": \"2026-12-17\", \"id\": \"197299\"}]}.".into(),
        schema: json!({"type": "object", "properties": {
            "folder": {"type": "string", "description": "Its path or name, or inbox or archive; one create_folder proposes beside this, by name"},
            "account": {"type": "string", "description": "Its account's id, when there's more than one"},
            "source": {"type": "string", "description": "Where they're from: shown as the sender"},
            "again": {"type": "boolean", "description": "true: another copy of items filed before, when the person asks"},
            "items": {"type": "array", "minItems": 1, "maxItems": MADE_MAIL_MAX, "items": {"type": "object", "properties": {
                "file": {"type": "string", "description": "The file's id (f1)"},
                "subject": {"type": "string"},
                "date": {"type": "string", "description": "The item's day: YYYY-MM-DD or YYYY-MM-DDTHH:MM"},
                "id": {"type": "string", "description": "The item's id at the source"},
                "text": {"type": "string", "description": "A line or two on it"}},
                "required": ["file", "subject"], "additionalProperties": false}}},
            "required": ["folder", "source", "items"], "additionalProperties": false}),
    }
}

/// One document to file: the chat's file (its id there, its name, type and bytes), the message's
/// subject and text, the item's day, its id at the source (empty: none), the file's hash, and
/// when the same item was filed before, if it was.
pub(in crate::session::ai::assistant) struct FiledItem {
    file: String,
    name: String,
    mime: String,
    data: Vec<u8>,
    subject: String,
    text: String,
    date: i64,
    id: String,
    hash: String,
    before: Option<i64>,
}

/// Documents to file, checked: the account and its folder, the source's name, and each one.
pub(in crate::session::ai::assistant) struct Filing {
    pub(super) account: String,
    pub(super) folder: String,
    source: String,
    items: Vec<FiledItem>,
}

impl Filing {
    /// How many messages it makes.
    pub(super) fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether any of it was filed before: a second copy is the person's to decide each time.
    pub(super) fn again(&self) -> bool {
        self.items.iter().any(|i| i.before.is_some())
    }

    /// What it does, in a line for its card: each file by its name and size with its subject,
    /// the folder and the source; and what of it was filed before.
    pub(super) fn what(&self, s: &Session) -> Phrase {
        let folder = folder_part(s, &self.account, &self.folder);
        let before = match (self.items.as_slice(), self.items.iter().filter(|i| i.before.is_some()).count()) {
            (_, 0) => Part::Text(String::new()),
            ([one], _) => {
                let day = s.clock.local_day(one.before.unwrap_or_default());
                Part::Phrase(phrase!(" (filed before, on {date})", date = Part::Date(mailcraft_model::dates::day_short(day, &s.clock))))
            }
            (_, n) => Part::Phrase(phrase!(" ({n} of them filed before)", n = n)),
        };
        match self.items.as_slice() {
            [one] => phrase!(
                "File {file} ({size}) in {folder} as a message from {source}: {subject}{before}",
                file = one.name.as_str(),
                size = tools::size_text(one.data.len()),
                folder = folder,
                source = self.source.as_str(),
                subject = one.subject.as_str(),
                before = before
            ),
            many => {
                let files: Vec<String> = many.iter().map(|i| format!("{} ({}): {}", i.name, tools::size_text(i.data.len()), i.subject)).collect();
                phrase!(
                    "File {count} documents in {folder} as messages from {source}: {files}{before}",
                    count = many.len(),
                    folder = folder,
                    source = self.source.as_str(),
                    files = files.join("; "),
                    before = before
                )
            }
        }
    }
}

/// The first 16 bytes of `data`'s SHA-256, in hex: what tells the same file again.
fn hash_of(data: &[u8]) -> String {
    Sha256::digest(data).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// Text the model gave, on one line, at most `most` characters.
fn one_line(text: &str, most: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

impl Session {
    /// Why `chat` may not file documents as messages; none when it may.
    fn filing_refused(&self, chat: &Chat) -> Option<String> {
        let reads_only = chat.skill.as_deref().and_then(|s| self.skill_on(s)).is_some_and(|s| s.tools == SkillTools::Reads);
        if chat.started_by_mail {
            return Some("a run arriving mail started files nothing into the mailbox".into());
        }
        if chat.helper.is_some() {
            return Some("a helper files nothing: its chat holds no files".into());
        }
        if reads_only {
            return Some("this chat's skill only reads: nothing is filed under it".into());
        }
        None
    }

    /// The folder of `account` that `input.folder` names: by its path or name, a role (inbox,
    /// archive), or one proposed beside the call. Never Drafts, Deleted Items or Junk Email.
    fn filing_folder(&self, account: &str, input: &Value, checked: &Checked) -> Result<String, String> {
        let given = input.get("folder").and_then(Value::as_str).map(str::trim).filter(|f| !f.is_empty());
        let given = given.ok_or("`folder` is required: the folder's path or name, or inbox or archive")?;
        let role = FolderRole::from_code(given).filter(|r| matches!(r, FolderRole::Inbox | FolderRole::Archive));
        let path = match role {
            Some(r) => {
                let folder = self.account(account).and_then(|a| a.folder(r));
                folder.map(|f| f.path.clone()).ok_or_else(|| format!("account {account} has no folder `{given}`: list_folders names them"))?
            }
            None => self.folder_named(account, given, checked)?.ok_or_else(|| {
                format!(
                    "account {account} has no folder `{}`: list_folders names them, and create_folder proposes a new one (propose this beside it)",
                    short(given)
                )
            })?,
        };
        if self.in_bin(account, &path) {
            return Err("MailCraft's AI files nothing into Deleted Items or Junk Email: what's there can be emptied for good".into());
        }
        if self.folder(account, &path).is_some_and(|f| f.role == FolderRole::Drafts) {
            return Err("not into Drafts: what's there is taken for a message being written".into());
        }
        Ok(path)
    }

    /// One item of `input.items`, checked: a file of `chat`'s the chat's model may be given,
    /// with a subject, and its day. `again`: one filed before in `account` is taken, said so.
    fn filed_item(&self, chat: &Chat, account: &str, slug: &str, item: &Value, again: bool) -> Result<FiledItem, String> {
        let s = |k: &str| item.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let id = s("file").ok_or("`items`: each has `file`, the file's id in this chat")?;
        let shown = short(id);
        let file = chat.files.iter().find(|f| f.id == id).ok_or_else(|| format!("there's no file {shown} in this chat"))?;
        for a in &file.accounts {
            self.readable_by(chat, a).map_err(|why| format!("{shown}: {why}"))?;
        }
        if file.data.len() > crate::cmd::ATTACH_MAX {
            return Err(format!("{shown} is over {} MB: too big for a message", crate::cmd::ATTACH_MAX >> 20));
        }
        let subject = one_line(s("subject").ok_or_else(|| format!("{shown}: give `subject`, what the message is called"))?, SUBJECT_MOST);
        let date = match s("date") {
            None => self.clock.now,
            Some(d) => match crate::session::pim::parse_local(d, &self.clock) {
                // A day alone: its noon, so it's that day wherever it's read.
                Some((day, true)) => self.clock.utc(day.saturating_add(12 * 3600)),
                Some((t, false)) => t,
                None => return Err(format!("{shown}: `date` is YYYY-MM-DD or YYYY-MM-DDTHH:MM")),
            },
        };
        let item_id = one_line(s("id").unwrap_or_default(), ID_MOST);
        let hash = hash_of(&file.data);
        let before = self.ai.assistant.filed.before(account, slug, &item_id, &hash);
        if let Some(b) = before.filter(|_| !again) {
            let day = mailcraft_model::dates::day_short(self.clock.local_day(b.at), &self.clock);
            let place = folder_shown(self, account, &b.folder);
            let state = if b.done { "was filed already" } else { "is being filed already" };
            return Err(format!(
                "{shown} {state}, on {day} in {place}: the same item isn't filed twice. Only if the person asks for another copy, say `again`: true"
            ));
        }
        let text: String = s("text").unwrap_or_default().chars().take(TEXT_MOST).collect();
        Ok(FiledItem {
            file: file.id.clone(),
            name: file.name.clone(),
            mime: file.mime.clone(),
            data: file.data.clone(),
            subject,
            text,
            date: date.clamp(0, self.clock.now),
            id: item_id,
            hash,
            before: before.map(|b| b.at),
        })
    }

    /// The filing `file_as_message` asks for with `input`, checked; why not, for the model.
    pub(super) fn filing_of(&mut self, chat: &Chat, input: &Value, checked: &Checked) -> Result<Change, String> {
        if let Some(why) = self.filing_refused(chat) {
            return Err(why);
        }
        // Before anything of the account is looked at: whether it may be is the account's to say.
        let account = self.account_said(input, "the folder is in")?;
        self.readable_by(chat, &account)?;
        self.import_holds(&account).map_err(|e| said(&e))?;
        let folder = self.filing_folder(&account, input, checked)?;
        let source = input.get("source").and_then(Value::as_str).map(|s| one_line(s, SOURCE_MOST)).filter(|s| !s.is_empty());
        let source = source.ok_or("`source` is required: where the documents are from, as the person knows it (PostScan Mail)")?;
        if source.contains(['@', '<', '>', '"']) {
            return Err("`source` is a name, not an address: these messages are from no mailbox".into());
        }
        let slug = mailcraft_mime::filed_slug(&source);
        let given = input.get("items").and_then(Value::as_array).filter(|l| !l.is_empty());
        let given = given.ok_or("give `items`: a list of {file, subject, date, id}, the file's id in this chat and what its message says")?;
        if given.len() > MADE_MAIL_MAX {
            return Err(format!("`items`: at most {MADE_MAIL_MAX} in one call"));
        }
        let again = input.get("again").and_then(Value::as_bool) == Some(true);
        let mut items: Vec<FiledItem> = Vec::new();
        for item in given {
            let item = self.filed_item(chat, &account, &slug, item, again)?;
            if items.iter().any(|i| i.hash == item.hash || (!item.id.is_empty() && i.id == item.id)) {
                return Err(format!("{} is in `items` twice: each item once", short(&item.file)));
            }
            items.push(item);
        }
        Ok(Change::File(Box::new(Filing { account, folder, source, items })))
    }

    /// What a filed document's message says: the model's line or two, then, in the person's
    /// language, that MailCraft's AI filed it and nobody sent it.
    fn filed_text(&self, source: &str, text: &str) -> String {
        let filed = crate::MailWords::fill(&self.mail_words.filed_body, &[("source", source)]);
        match text.trim() {
            "" => format!("{filed}\n"),
            said => format!("{said}\n\n{filed}\n"),
        }
    }

    /// The filing made, approved: every message built first, then filed (at once on this
    /// computer; on a server by the network layer), remembered so the same item isn't filed
    /// again, each in the record, with Undo deleting them again.
    pub(super) fn filing_made(&mut self, f: Filing) -> Result<String, String> {
        let a = self.account(&f.account).ok_or("there's no such account any more")?;
        let local = a.is_local();
        let to = Some(a.config.email.trim().to_string()).filter(|e| mailcraft_model::addr::is_valid_email(e));
        let to = to.map(|email| EmailAddress { name: String::new(), email });
        if !self.folder(&f.account, &f.folder).is_some_and(|folder| folder.selectable) {
            return Err(format!("account {} has no folder `{}` (any more): nothing filed", f.account, short(&f.folder)));
        }
        let now = self.clock.now;
        let slug = mailcraft_mime::filed_slug(&f.source);
        let place = folder_shown(self, &f.account, &f.folder);
        let mut built: Vec<(MadeMail, FiledEntry)> = Vec::new();
        for item in f.items {
            let seed = self.random();
            let message_id = mailcraft_mime::new_message_id(&format!("filed@{}", mailcraft_mime::FILED_DOMAIN), now, seed);
            let filed = Filed {
                source: f.source.clone(),
                id: item.id.clone(),
                subject: item.subject,
                body: self.filed_text(&f.source, &item.text),
                date: item.date,
                to: to.clone(),
                file: OutAttachment { name: item.name, mime: item.mime, data: item.data, content_id: String::new() },
            };
            let raw = mailcraft_mime::filed_message(&filed, &message_id).map_err(|e| format!("{}: its message couldn't be made: {e}", item.file))?;
            let entry = FiledEntry {
                account: f.account.clone(),
                source: slug.clone(),
                name: f.source.clone(),
                id: item.id,
                hash: item.hash,
                folder: f.folder.clone(),
                message_id: message_id.clone(),
                at: now,
                done: local,
                line: None,
            };
            built.push((MadeMail { id: message_id, raw, date: item.date }, entry));
        }
        let asked = built.len();
        let mut message_ids = Vec::new();
        let mut mail = Vec::new();
        let mut stopped = None;
        for (m, mut entry) in built {
            if local && let Err(e) = self.file_locally(&f.account, &f.folder, &m.raw, true) {
                stopped = Some(said(&e));
                break;
            }
            let line = self.ai_record(AiLogEntry {
                at: now,
                purpose: FILE_PURPOSE.into(),
                server: place.clone(),
                account: Some(f.account.clone()),
                sent: u64::try_from(m.raw.len()).unwrap_or(u64::MAX),
                outcome: if local { "filed" } else { "waiting" }.into(),
                ..AiLogEntry::default()
            });
            entry.line = (!local).then_some(line);
            self.ai.assistant.filed.add(entry);
            message_ids.push(m.id.clone());
            mail.push(m);
        }
        let n = mail.len();
        if !local {
            self.jobs.push(Job::FileMade { account: f.account.clone(), folder: f.folder.clone(), mail });
        }
        // Those filed before one couldn't be are there: Undo takes them away again.
        if !message_ids.is_empty() {
            self.remember(Undo::Filed { account: f.account.clone(), folder: f.folder, message_ids, at: now });
        }
        if let Some(why) = stopped {
            return Err(format!("{n} of {asked} filed in {place}, then: {why}"));
        }
        let how = if local { "" } else { " Its server is taking them now: they show there once it has." };
        Ok(format!("Done: {n} filed in {place} of account {}, as read mail from {}.{how}", f.account, f.source))
    }
}
