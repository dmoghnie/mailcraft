//! The changes the assistant proposes: each checked as the model asks for it, said in a line
//! for the person's card, and made only once they approve it, checked again then (the messages
//! may have moved since). Each acts on the messages it names, never on the window's selection,
//! and is undone with Undo as the window's own changes are. A message written is opened for the
//! person to send. Those to the calendar, the contacts, the tasks and the notes are
//! `pim_changes.rs`'s; a new folder, and the moves into it proposed with it, `new_folder.rs`'s; a
//! new rule, `new_rule.rs`'s; a rule changed or deleted, `rule_changes.rs`'s; a document filed
//! as a message, `filing.rs`'s.

use mailcraft_mime::ReplyMode;
use mailcraft_model::{Flag, FolderRole, MessageKey, Op, addr};
use serde_json::{Value, json};

use super::looking::said;
use super::pim_changes::PimChange;
use super::*;
use crate::Session;
use crate::session::MoveTarget;

mod allowing;
mod changeset;
mod draft;
mod filing;
mod follow_up;
mod instructions;
mod loop_send;
mod loop_start;
mod new_agent;
mod new_folder;
mod new_rule;
mod rule_changes;

pub(super) use allowing::NEVER as NEVER_UNASKED;
pub(in crate::session::ai::assistant) use allowing::offer_of;
pub(super) use changeset::MADE_BY_ALWAYS;
pub use changeset::{Changeset, MadeBy, MadeUnder};
pub(super) use draft::SAVE_DRAFTS;
use draft::Written;
use filing::Filing;
pub(super) use filing::{FILE_AS_MESSAGE, FiledKept, tool as file_as_message_tool};
pub(super) use follow_up::{FOLLOW_UP, FollowUpHow};
pub(super) use instructions::{CHANGE_INSTRUCTIONS, tool as instructions_tool};
pub(super) use loop_send::card_line as loop_card_line;
pub use new_agent::AgentProposal;
pub(super) use new_agent::{PROPOSE_AGENT, ProposedAgent, tool as propose_agent_tool};
use new_folder::Checked;
pub(super) use new_folder::{CREATE_FOLDER, NewFolder, folders_first, made_order};
pub(super) use new_rule::{ADD_RULE, add_rule_schema};
pub(super) use rule_changes::{CHANGE_RULE, DELETE_RULE, LIST_RULES, change_rule_schema};

/// The most messages a change names.
pub(super) const IDS_MOST: usize = 200;
/// The longest message the assistant writes, in bytes.
const BODY_MOST: usize = 256 << 10;

/// A change, checked. One to the calendar, the contacts, the tasks or the notes is said in its
/// line as it's checked.
pub(super) enum Change {
    Move {
        keys: Vec<MessageKey>,
        to: MoveTarget,
    },
    Delete {
        keys: Vec<MessageKey>,
    },
    Mark {
        keys: Vec<MessageKey>,
        read: Option<bool>,
        flagged: Option<bool>,
    },
    Categorize {
        keys: Vec<MessageKey>,
        name: String,
        keyword: String,
        on: bool,
    },
    /// Follow-up flags and reminders given, or the follow-up marked complete.
    FollowUp {
        keys: Vec<MessageKey>,
        how: FollowUpHow,
    },
    Write {
        to: String,
        cc: String,
        subject: String,
        body: String,
        reply_to: Option<MessageKey>,
        account: Option<String>,
        /// Saved in Drafts, never opened, rather than opened for the person to send.
        draft: bool,
        /// The files it carries: the chat's own, and those of messages it forwards
        /// (`tools/made.rs`).
        files: Vec<mailcraft_mime::OutAttachment>,
    },
    Pim {
        what: Phrase,
        change: Box<PimChange>,
    },
    /// A mail folder made.
    Folder(NewFolder),
    /// Documents filed in a mail folder, each as a message (`filing.rs`).
    File(Box<Filing>),
    /// A rule added, for its account.
    Rule(Box<mailcraft_model::organize::Rule>),
    /// A rule changed: as it was, and as it will be.
    RuleChanged {
        was: Box<mailcraft_model::organize::Rule>,
        now: Box<mailcraft_model::organize::Rule>,
    },
    /// A rule deleted.
    RuleDeleted(Box<mailcraft_model::organize::Rule>),
    /// An agent made, with nothing granted (`new_agent.rs`).
    Agent(Box<ProposedAgent>),
    /// A script kept, to run again.
    Keep(Box<script::KeptScript>, bool),
    Retire {
        name: String,
        revision: String,
        parents: Vec<String>,
    },
    /// The standing instructions, for every account (none) or one, made `text`.
    Instructions {
        account: Option<String>,
        text: String,
    },
    /// An open loop's message, sent (held in the Outbox) once approved.
    LoopSend(Box<mailcraft_model::loops::LoopOutgoing>),
    /// An open loop started once approved, with what it may send after without asking (owner
    /// decision 1), and whom that's to, as its card says.
    StartLoop(Box<mailcraft_model::loops::LoopStart>, Vec<String>),
    /// A command of the registry run (`run_command`): its id and label, its params (messages
    /// given by their keys), the accounts it touches, the messages it names, and how many
    /// messages it may touch (a folder's or an Inbox's, all of them, though it names none).
    Command {
        id: String,
        label: &'static str,
        params: Value,
        accounts: std::collections::BTreeSet<String>,
        messages: Vec<String>,
        touches: usize,
    },
}

impl Change {
    /// Whether it files another copy of a document filed before: the person's to decide each
    /// time, on its own card.
    pub(super) fn files_again(&self) -> bool {
        matches!(self, Change::File(f) if f.again())
    }

    /// How many messages it may change, for Always allow's cap on a run: those it names, or a
    /// command's, however many its folder holds.
    pub(super) fn touches(&self) -> usize {
        match self {
            Change::Command { touches, .. } => *touches,
            // The messages it makes.
            Change::File(f) => f.len(),
            c => c.ids().len(),
        }
    }

    /// The messages it changes, by id.
    pub(super) fn ids(&self) -> Vec<String> {
        match self {
            Change::Move { keys, .. }
            | Change::Delete { keys }
            | Change::Mark { keys, .. }
            | Change::Categorize { keys, .. }
            | Change::FollowUp { keys, .. } => keys.iter().map(MessageKey::to_id).collect(),
            Change::Write { reply_to, .. } => reply_to.iter().map(MessageKey::to_id).collect(),
            Change::LoopSend(out) => out.reply_to.iter().cloned().collect(),
            Change::StartLoop(start, _) => start.first.iter().filter_map(|f| f.reply_to.clone()).chain(start.follows.clone()).collect(),
            Change::Command { messages, .. } => messages.clone(),
            Change::Pim { .. }
            | Change::Keep(..)
            | Change::Retire { .. }
            | Change::Instructions { .. }
            | Change::Agent(_)
            | Change::Folder(_)
            | Change::File(_)
            | Change::Rule(_)
            | Change::RuleChanged { .. }
            | Change::RuleDeleted(_) => Vec::new(),
        }
    }

    /// What it does, in a line for its card.
    pub(super) fn what(&self, s: &mut Session) -> Phrase {
        let which = |s: &mut Session, keys: &[MessageKey]| messages_said(s, keys);
        match self {
            Change::Move { keys, to } => {
                let place = match to {
                    MoveTarget::Role(r) => r.label().map_or_else(|| Part::Phrase(phrase!("its folder")), |l| Part::Folder(l.to_string())),
                    MoveTarget::Folder(f) => keys.first().map_or_else(|| Part::Text(f.clone()), |k| new_folder::folder_part(s, &k.account, f)),
                };
                phrase!("Move {which} to {place}", which = which(s, keys), place = place)
            }
            Change::Delete { keys } => phrase!("Delete {which}", which = which(s, keys)),
            Change::Mark { keys, read, flagged } => mark_line(which(s, keys), *read, *flagged),
            Change::Categorize { keys, name, on: true, .. } => {
                phrase!("Put {which} in category {name}", which = which(s, keys), name = Part::Category(name.clone()))
            }
            Change::Categorize { keys, name, on: false, .. } => {
                phrase!("Take {which} out of category {name}", which = which(s, keys), name = Part::Category(name.clone()))
            }
            Change::FollowUp { keys, how } => {
                let which = which(s, keys);
                follow_up::follow_up_line(s, which, *how)
            }
            Change::Write { reply_to: Some(k), draft, files, .. } => {
                let which = which(s, std::slice::from_ref(k));
                let with = draft::with_files(files);
                if *draft {
                    phrase!("Save an answer to {which}{with} in Drafts", which = which, with = with)
                } else {
                    phrase!("Answer {which}{with}", which = which, with = with)
                }
            }
            Change::Write { to, subject, draft, files, .. } => draft::write_line(to, subject, *draft, files),
            Change::Retire { name, parents, .. } => {
                if parents.is_empty() {
                    phrase!("Retire the script {name} (no recorded callers)", name = name.as_str())
                } else {
                    phrase!("Retire the script {name} (called by {callers})", name = name.as_str(), callers = parents.join(", "))
                }
            }
            Change::Pim { what, .. } => what.clone(),
            Change::LoopSend(out) => loop_send::card_line(out),
            Change::StartLoop(start, recipients) => loop_start::card_line(start, recipients),
            Change::Command { label, params, .. } => super::commands::run_command::card_line(label, params),
            Change::Instructions { account, text } => s.instructions_line(account.as_deref(), text),
            Change::Agent(p) => s.agent_proposal_line(p),
            Change::Folder(f) => f.what(s),
            Change::File(f) => f.what(s),
            Change::Rule(r) => new_rule::card_line(s, r),
            Change::RuleChanged { was, now } => rule_changes::change_line(s, was, now),
            Change::RuleDeleted(r) => rule_changes::delete_line(s, r),
            Change::Keep(k, replace) => {
                let about = k.about.chars().take(80).collect::<String>();
                if *replace {
                    phrase!("Update the script {name}: {about}", name = k.name.as_str(), about = about)
                } else {
                    phrase!("Keep the script {name}: {about}", name = k.name.as_str(), about = about)
                }
            }
        }
    }
}

/// The messages a change names, as its line says them: one by its subject, more by how many.
/// Inside a line ("which"): a catalog says "3 messages" there otherwise than on its own.
fn messages_said(s: &mut Session, keys: &[MessageKey]) -> Phrase {
    match keys {
        [one] => s
            .shared_of(one)
            .map_or_else(|| phrase!(in "which", "1 message"), |m| phrase!("“{subject}”", subject = m.subject.chars().take(80).collect::<String>())),
        many => phrase!(in "which", "{n} messages", n = many.len()),
    }
}

/// A mark's line: what it marks `which`, read or unread, flagged or not, or both.
fn mark_line(which: Phrase, read: Option<bool>, flagged: Option<bool>) -> Phrase {
    match (read, flagged) {
        (Some(true), None) => phrase!("Mark {which} read", which = which),
        (Some(false), None) => phrase!("Mark {which} unread", which = which),
        (None, Some(true)) => phrase!("Mark {which} flagged", which = which),
        (None, Some(false)) => phrase!("Mark {which} not flagged", which = which),
        (Some(true), Some(true)) => phrase!("Mark {which} read and flagged", which = which),
        (Some(true), Some(false)) => phrase!("Mark {which} read and not flagged", which = which),
        (Some(false), Some(true)) => phrase!("Mark {which} unread and flagged", which = which),
        (Some(false), Some(false)) => phrase!("Mark {which} unread and not flagged", which = which),
        // Never proposed: a mark says one or the other.
        (None, None) => phrase!("Mark {which}", which = which),
    }
}

impl Session {
    /// The change tool `name` asks for with `input`, checked as it's proposed (beside the
    /// folders proposed with it, which a move may go to); why not, for the model.
    pub(super) fn change_of(&mut self, chat: &Chat, name: &str, input: &Value) -> Result<Change, String> {
        let checked = Checked::proposing(self.folders_proposed(chat));
        self.change_checked(chat, name, input, &checked)
    }

    /// The change tool `name` asked for with `input`, approved, checked again to be made: only
    /// what's there counts (a move into a folder proposed beside it, not made, is refused).
    /// `planned`: the folders proposed in the chat as the person decided, which say what folder
    /// a move names by its name.
    pub(super) fn change_to_make(&mut self, chat: &Chat, name: &str, input: &Value, planned: &[NewFolder]) -> Result<Change, String> {
        self.change_checked(chat, name, input, &Checked::making(planned.to_vec()))
    }

    fn change_checked(&mut self, chat: &Chat, name: &str, input: &Value, checked: &Checked) -> Result<Change, String> {
        let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let b = |k: &str| input.get(k).and_then(Value::as_bool);
        match name {
            "move_messages" => {
                let keys = self.keys_of(chat, input)?;
                let folder = s("folder").ok_or("`folder` is required")?;
                let role = FolderRole::from_code(folder)
                    .filter(|r| matches!(r, FolderRole::Inbox | FolderRole::Archive | FolderRole::Junk | FolderRole::Trash));
                let Some(r) = role else {
                    let to = MoveTarget::Folder(self.move_folder_of(&keys, folder, checked)?);
                    return Ok(Change::Move { keys, to });
                };
                if let Some(k) = keys.iter().find(|k| self.account(&k.account).and_then(|a| a.folder(r)).is_none()) {
                    return Err(format!("account {} has no folder `{folder}`: list_folders names them", k.account));
                }
                Ok(Change::Move { keys, to: MoveTarget::Role(r) })
            }
            CREATE_FOLDER => self.new_folder_of(chat, input, checked),
            FILE_AS_MESSAGE => self.filing_of(chat, input, checked),
            ADD_RULE => self.new_rule_of(chat, input, checked),
            CHANGE_RULE => self.rule_change_of(chat, input, checked),
            DELETE_RULE => self.rule_deletion_of(chat, input),
            CHANGE_INSTRUCTIONS => self.instructions_change_of(chat, input),
            PROPOSE_AGENT => self.agent_proposal_of(chat, input),
            "delete_messages" => {
                let keys = self.keys_of(chat, input)?;
                if let Some(k) = keys.iter().find(|k| self.in_role(k, FolderRole::Trash)) {
                    return Err(format!("{} is in Deleted Items already: MailCraft's AI doesn't delete mail for good", k.to_id()));
                }
                Ok(Change::Delete { keys })
            }
            "mark_messages" => {
                let keys = self.keys_of(chat, input)?;
                let (read, flagged) = (b("read"), b("flagged"));
                if read.is_none() && flagged.is_none() {
                    return Err("say `read` or `flagged`".into());
                }
                Ok(Change::Mark { keys, read, flagged })
            }
            "categorize_messages" => {
                let keys = self.keys_of(chat, input)?;
                let name = s("category").ok_or("`category` is required")?;
                let c = self.category(name).ok_or_else(|| format!("there's no category {name}: the person has {}", self.category_names()))?;
                Ok(Change::Categorize { keys, name: c.name.clone(), keyword: c.keyword.clone(), on: b("on").unwrap_or(true) })
            }
            "write_message" => self.write_of(chat, input),
            mailcraft_model::loops::SEND_IN_LOOP => self.loop_send_of(chat, input),
            mailcraft_model::loops::START_LOOP => self.loop_start_of(chat, input),
            super::commands::run_command::RUN_COMMAND => self.command_change_of(chat, input),
            FOLLOW_UP => self.follow_up_of(chat, input),
            "retire-script" => {
                if !self.assistant_profile(chat).map_err(|e| said(&e))?.scripts {
                    return Err("scripts are turned off for this model".into());
                }
                let name = s("name").ok_or("a saved script name is required")?;
                let facts = self.review_facts(name)?;
                if facts["pinned"] == true || facts["retired"] == true {
                    return Err("the script is pinned or already retired".into());
                }
                if input["revision"] != facts["revision"] || input["observedParents"] != facts["observedParents"] {
                    return Err("the definition or its recorded callers changed; inspect the script again".into());
                }
                let parents = serde_json::from_value(facts["observedParents"].clone()).map_err(|_| "unknown script callers")?;
                Ok(Change::Retire { name: name.to_owned(), revision: s("revision").ok_or("missing revision")?.to_owned(), parents })
            }
            script::KEEP_SCRIPT => self.keep_of(chat, input).map(|k| Change::Keep(Box::new(k), input["replace"].as_bool() == Some(true))),
            other => self
                .pim_change_of(chat, other, input)
                .unwrap_or_else(|| Err(format!("there's no tool `{}`", other.chars().take(64).collect::<String>()))),
        }
    }

    fn write_of(&mut self, chat: &Chat, input: &Value) -> Result<Change, String> {
        let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
        let body = input.get("body").and_then(Value::as_str).unwrap_or_default().to_string();
        if body.trim().is_empty() {
            return Err("`body` is required".into());
        }
        if body.len() > BODY_MOST {
            return Err("that's too long for a message".into());
        }
        for field in ["to", "cc"] {
            let v = s(field);
            if !v.is_empty() {
                addr::parse_list(&v).map_err(|bad| format!("`{field}`: not an email address: {bad}"))?;
            }
        }
        let reply_to = match input.get("reply_to").and_then(Value::as_str).filter(|v| !v.is_empty()) {
            Some(id) => {
                let k = chat.message_named(id).ok_or("`reply_to` must be a message's id, as the tools give it")?;
                self.readable_by(chat, &k.account)?;
                self.shared_of(&k).ok_or_else(|| format!("there's no message {id} (any more)"))?;
                Some(k)
            }
            None => None,
        };
        let account = Some(s("account")).filter(|a| !a.is_empty());
        if let Some(a) = &account {
            self.readable_by(chat, a)?;
        }
        let draft = match input.get("save").and_then(Value::as_str).map(str::trim) {
            None | Some("" | "open") => false,
            Some(SAVE_DRAFTS) => true,
            Some(_) => return Err("`save` is \"open\" or \"drafts\"".into()),
        };
        let files = self.files_given(chat, input)?;
        Ok(Change::Write { to: s("to"), cc: s("cc"), subject: s("subject"), body, reply_to, account, draft, files })
    }

    /// The messages a change names (`ids`), each there.
    fn keys_of(&mut self, chat: &Chat, input: &Value) -> Result<Vec<MessageKey>, String> {
        let ids = input.get("ids").and_then(Value::as_array).ok_or("`ids` (the messages' ids) is required")?;
        if ids.is_empty() || ids.len() > IDS_MOST {
            return Err(format!("name between 1 and {IDS_MOST} messages"));
        }
        let mut keys: Vec<MessageKey> = Vec::new();
        for id in ids {
            let id = id.as_str().ok_or("each id is a string")?;
            let k =
                chat.message_named(id).ok_or_else(|| format!("`{}` isn't a message's id the tools gave", id.chars().take(80).collect::<String>()))?;
            // Before looking for it: whether it's there is the account's to say, too.
            self.readable_by(chat, &k.account)?;
            if self.shared_of(&k).is_none() {
                return Err(format!("there's no message {id} (any more)"));
            }
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        Ok(keys)
    }

    /// Mail of `account` may go to the chat's model: a change to it is the model's to propose.
    pub(super) fn readable_by(&self, chat: &Chat, account: &str) -> Result<(), String> {
        let profile = self.assistant_profile(chat).map_err(|e| said(&e))?;
        self.unreadable(account, &profile).map_or(Ok(()), Err)
    }

    fn in_role(&self, k: &MessageKey, role: FolderRole) -> bool {
        self.account(&k.account).and_then(|a| a.folder(role)).is_some_and(|f| f.path == k.folder)
    }

    fn category_names(&self) -> String {
        let names: Vec<&str> = self.prefs.categories.iter().map(|c| c.name.as_str()).collect();
        if names.is_empty() { "none".into() } else { names.join(", ") }
    }

    /// Make `change`, approved: what was done (and what it made, for the answer to link), or
    /// why it couldn't be.
    pub(super) fn apply_change(&mut self, change: Change) -> Result<(String, Vec<Found>), String> {
        let done = match change {
            Change::Move { keys, to } => self.move_named(&keys, &to),
            Change::Delete { keys } => self.move_named(&keys, &MoveTarget::Role(FolderRole::Trash)),
            Change::Mark { keys, read, flagged } => {
                let sel = self.shared_all(&keys)?;
                if let Some(on) = read {
                    self.mark_selection(&sel, on, |m| Flag::Seen.get(&m.flags), |keys, on| Op::SetFlag { keys, flag: Flag::Seen, on });
                }
                if let Some(on) = flagged {
                    self.flag_messages(&sel, on).map_err(|e| said(&e))?;
                }
                Ok(format!("Done: {} marked.", sel.len()))
            }
            Change::Categorize { keys, name, keyword, on } => {
                let sel = self.shared_all(&keys)?;
                let kw = keyword.clone();
                self.mark_selection(&sel, on, move |m| m.flags.has(&kw), move |keys, on| Op::SetKeyword { keys, keyword: keyword.clone(), on });
                Ok(format!("Done: {} {} category {name}.", sel.len(), if on { "put in" } else { "taken out of" }))
            }
            Change::FollowUp { keys, how } => self.follow_up_made(&keys, how),
            Change::Write { to, cc, subject, body, reply_to, account, draft, files } => {
                let w = Written { to, cc, subject, body, reply_to, account, files };
                if draft { self.draft_named(w) } else { self.write_named(w) }
            }
            Change::Retire { name, revision, .. } => {
                self.run("script.retire", &json!({"name":name,"revision":revision})).map_err(|e| said(&e))?;
                Ok(format!("Retired {name}. Its code and history are saved."))
            }
            Change::Pim { change, .. } => return self.apply_pim(*change),
            Change::Instructions { account, text } => self.instructions_changed(account.as_deref(), &text),
            Change::Agent(p) => self.agent_proposal_made(*p),
            Change::LoopSend(out) => self.loop_send_approved(&out).map_err(|e| said(&e)),
            Change::StartLoop(start, _) => self.loop_start_approved(&start).map_err(|e| said(&e)),
            Change::Command { id, label, params, .. } => self.command_made(&id, label, &params),
            Change::Folder(f) => self.make_folder(f),
            Change::File(f) => self.filing_made(*f),
            Change::Rule(r) => self.add_rule_made(*r),
            Change::RuleChanged { was, now } => self.change_rule_made(*was, *now),
            Change::RuleDeleted(r) => self.delete_rule_made(*r),
            Change::Keep(k, replace) => {
                self.kept_save(*k, None).map(|k| format!("{}: {}.", if replace { "Updated" } else { "Kept" }, k.name)).map_err(|e| said(&e))
            }
        };
        done.map(|done| (done, Vec::new()))
    }

    /// The messages `keys`, those still there; none: an error.
    fn shared_all(&mut self, keys: &[MessageKey]) -> Result<Vec<SharedSummary>, String> {
        let sel: Vec<SharedSummary> = keys.iter().filter_map(|k| self.shared_of(k)).collect();
        if sel.is_empty() { Err("those messages aren't there any more".into()) } else { Ok(sel) }
    }

    /// Move `keys` (one open or selected in the window gives way to the next, as when the
    /// window moves it).
    fn move_named(&mut self, keys: &[MessageKey], to: &MoveTarget) -> Result<String, String> {
        let sel = self.shared_all(keys)?;
        let in_window: Vec<MessageKey> =
            keys.iter().filter(|k| self.selection.contains(k) || self.reading.as_ref().is_some_and(|r| &r.key == *k)).cloned().collect();
        let next = if in_window.is_empty() { None } else { self.successor(&in_window) };
        let moved = self.move_messages(&sel, to).map_err(|e| said(&e))?;
        if !in_window.is_empty() && moved > 0 {
            self.after_removal(next);
        }
        Ok(match moved {
            0 => "Nothing moved: they were there already.".into(),
            n => format!("Done: {n} moved."),
        })
    }

    /// A message written, opened for the person to check and send: an answer to `reply_to`
    /// when it's given.
    fn write_named(&mut self, Written { to, cc, subject, body, reply_to, account, files }: Written) -> Result<String, String> {
        let answered = match &reply_to {
            Some(k) => Some(self.shared_of(k).ok_or("the message it answers isn't there any more")?),
            None => None,
        };
        let account = account.or_else(|| reply_to.as_ref().map(|k| self.sending_account(k.account.clone())));
        let c = self.new_compose(account.as_deref()).map_err(|e| said(&e))?;
        let to = match (&answered, to.is_empty()) {
            (Some(m), true) => draft::answered_to(m),
            _ => to,
        };
        if let Ok(list) = addr::parse_list(&to) {
            c.to = addr::format_field(&list);
        }
        if let Ok(list) = addr::parse_list(&cc) {
            c.cc = addr::format_field(&list);
        }
        c.subject = match &answered {
            Some(m) if subject.is_empty() => {
                if m.subject.to_ascii_lowercase().starts_with("re:") {
                    m.subject.clone()
                } else {
                    format!("Re: {}", m.subject)
                }
            }
            _ => subject,
        };
        if let Some(m) = &answered {
            c.in_reply_to.clone_from(&m.message_id);
            c.references = m.references.iter().cloned().chain(std::iter::once(m.message_id.clone()).filter(|id| !id.is_empty())).collect();
            c.source = Some(m.key.clone());
            c.mode = Some(ReplyMode::Reply);
        }
        let text = format!("{}\n", body.trim_end());
        let styles = mailcraft_mime::rich::Styles::plain(&text);
        mailcraft_mime::rich::splice(&mut c.body, &mut c.styles, 0..0, &text, &styles);
        c.attachments.extend(files);
        Ok("Opened for the person to check and send.".into())
    }
}
