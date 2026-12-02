//! The spam check's commands: begun over folders and from a day, paused, gone on with and
//! stopped, shown; and what it found moved to Junk or said not to be spam, which is the person's
//! choice alone.

use serde_json::{Value, json};

use super::*;
use crate::session::{FolderRef, MoveTarget};
use crate::{CmdError, CmdResult, CommandSpec, p};

const WHERE: &str = "File › Options › AI";
/// The most folders a check looks through.
const FOLDERS_MOST: usize = 64;

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("ai.spamCheck", "Look for spam I missed", WHERE, |s, v| s.spam_check_begin(v)).params(
            r#"{"folders"?: [{"account": string, "folder": string}] (none: every Inbox whose mail may go to the decision model; never Junk, Trash, Sent or Drafts), "since"?: "YYYY-MM-DD" (none: all the mail on this computer), "again"?: bool (look again at messages checked before)} (the mail is looked through newest first, a few messages to a question to the decision model; what looks like spam waits for you, and nothing is moved)"#,
        ),
        CommandSpec::new("ai.spamCheckPause", "Pause or go on with the spam check", WHERE, |s, v| {
            let running = s.ai.spam.kept.state == SpamCheckState::Running;
            match (p::bool(v, "pause").unwrap_or(running), s.ai.spam.kept.state) {
                (true, SpamCheckState::Running) => s.spam_check_ends(SpamCheckState::Paused, None),
                (false, SpamCheckState::Paused) => {
                    s.spam_check_ends(SpamCheckState::Running, None);
                    s.spam_check_next();
                }
                (_, SpamCheckState::Off | SpamCheckState::Done | SpamCheckState::Stopped) => {
                    return Err(CmdError::Disabled("no spam check is going: begin one with ai.spamCheck".into()));
                }
                _ => {}
            }
            Ok(s.spam_check_said())
        })
        .params(r#"{"pause"?: bool (none: switch)}"#),
        CommandSpec::new("ai.spamCheckStop", "Stop the spam check", WHERE, |s, _| {
            if matches!(s.ai.spam.kept.state, SpamCheckState::Running | SpamCheckState::Paused) {
                s.spam_check_ends(SpamCheckState::Stopped, None);
                s.ai.spam.again.clear();
            }
            Ok(s.spam_check_said())
        }),
        CommandSpec::new("ai.spamCheckShow", "Show the spam check", WHERE, |s, _| Ok(s.spam_check_said())),
        CommandSpec::new("ai.spamFound", "Move what looks like spam to Junk, or say it isn't", "Inbox", |s, v| {
            let junk = p::bool(v, "junk").ok_or_else(|| CmdError::Params("`junk` is needed: true moves them to Junk, false says they aren't spam".into()))?;
            let ids = ids_of(v)?;
            s.spam_found_decide(ids.as_deref(), junk)
        })
        .params(r#"{"ids"?: [string] (the messages' keys; none: all that the check found), "junk": bool (true: moved to their account's Junk folder; false: not spam)}"#),
    ]
}

/// The messages' keys a command names (`ids`): none, all that the check found.
fn ids_of(v: &Value) -> Result<Option<Vec<String>>, CmdError> {
    let wrong = || CmdError::Params(format!("`ids`: up to {SPAM_FOUND_MOST} messages' keys"));
    match v.get("ids") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(all)) if all.len() <= SPAM_FOUND_MOST => {
            all.iter().map(|i| i.as_str().map(str::to_string).ok_or_else(wrong)).collect::<Result<Vec<_>, _>>().map(Some)
        }
        Some(_) => Err(wrong()),
    }
}

impl Session {
    /// A check begun as `v` says, in place of the last one: what that found and hasn't been
    /// decided waits on, and what it checked stays checked unless `again`.
    fn spam_check_begin(&mut self, v: &Value) -> CmdResult {
        let folders = match v.get("folders") {
            None | Some(Value::Null) => self.spam_inboxes(),
            Some(Value::Array(list)) if list.len() <= FOLDERS_MOST => list.iter().map(|f| self.spam_folder(f)).collect::<Result<Vec<_>, _>>()?,
            Some(_) => return Err(CmdError::Params(format!("`folders`: up to {FOLDERS_MOST} of {{\"account\": string, \"folder\": string}}"))),
        };
        let Some(first) = folders.first() else {
            return Err(CmdError::Disabled(
                "no folder to look through: let an account's mail go to the decision model first (File › Options › AI)".into(),
            ));
        };
        self.ai_route(AiTask::Decision, Some(&first.account)).map_err(CmdError::Disabled)?;
        let since = match p::str(v, "since") {
            None => None,
            Some(d) => Some(
                crate::parse_local(d, &mailcraft_model::dates::Clock::default())
                    .map(|(t, _)| t.div_euclid(86_400))
                    .ok_or_else(|| CmdError::Params(format!("`since`: `{}` is not a date (YYYY-MM-DD)", d.chars().take(40).collect::<String>())))?,
            ),
        };
        let s = &mut self.ai.spam;
        let mut checked = std::mem::take(&mut s.kept.checked);
        if p::bool(v, "again").unwrap_or(false) {
            checked.clear();
        }
        let found = std::mem::take(&mut s.kept.found);
        s.kept = SpamCheck { state: SpamCheckState::Running, folders, since, found, checked, ..SpamCheck::default() };
        s.asking.clear();
        s.again.clear();
        s.likeness = likeness::Likeness::default();
        s.todo = None;
        (s.changed, s.saved) = (true, None);
        self.spam_check_next();
        Ok(self.spam_check_said())
    }

    /// The folders a check may look through, account by account, each one's Inbox first: those
    /// of the accounts whose mail may go to the decision model, never Junk, Trash, Sent or
    /// Drafts. What the window offers to choose from.
    pub fn spam_check_folders(&self) -> Vec<(FolderRef, FolderRole)> {
        let mut out = Vec::new();
        for a in self.accounts.iter().filter(|a| self.ai_route(AiTask::Decision, Some(&a.config.id)).is_ok()) {
            let mut folders: Vec<_> = a.folders.iter().filter(|f| f.selectable && checkable(f.role)).collect();
            folders.sort_by_key(|f| (f.role != FolderRole::Inbox, f.path.to_lowercase()));
            out.extend(folders.into_iter().map(|f| (FolderRef { account: a.config.id.clone(), folder: f.path.clone() }, f.role)));
        }
        out
    }

    /// Every Inbox whose account's mail may go to the decision model.
    fn spam_inboxes(&self) -> Vec<FolderRef> {
        self.accounts
            .iter()
            .filter(|a| self.ai_route(AiTask::Decision, Some(&a.config.id)).is_ok())
            .filter_map(|a| a.folder(FolderRole::Inbox).map(|f| FolderRef { account: a.config.id.clone(), folder: f.path.clone() }))
            .collect()
    }

    /// A folder a command names, when a check may look through it: its account's mail may go to
    /// the decision model, and it isn't Junk, Trash, Sent or Drafts.
    fn spam_folder(&self, v: &Value) -> Result<FolderRef, CmdError> {
        let (Some(account), Some(folder)) = (p::str(v, "account"), p::str(v, "folder")) else {
            return Err(CmdError::Params("each of `folders` is {\"account\": string, \"folder\": string}".into()));
        };
        let short = |t: &str| t.chars().take(80).collect::<String>();
        let role = self.account(account).and_then(|a| a.folders.iter().find(|f| f.path == folder)).map(|f| f.role);
        match role {
            None => Err(CmdError::Params(format!("no folder {} in account {}", short(folder), short(account)))),
            Some(r) if !checkable(r) => Err(CmdError::Params(format!("{} isn't looked through: never Junk, Trash, Sent or Drafts", short(folder)))),
            Some(_) => {
                self.ai_route(AiTask::Decision, Some(account)).map_err(CmdError::Disabled)?;
                Ok(FolderRef { account: account.to_string(), folder: folder.to_string() })
            }
        }
    }

    /// The check as commands and the window show it: where it is, what it looks through, how
    /// far it got, and what it found.
    pub(crate) fn spam_check_said(&mut self) -> Value {
        let scope = self.spam_scope();
        let c = &self.ai.spam.kept;
        let checked = scope.iter().filter(|m| c.checked.contains(&who(m))).count();
        json!({
            "state": c.state,
            "why": c.why,
            "folders": c.folders,
            "since": c.since.map(mailcraft_model::dates::day_string),
            "messages": scope.len(),
            "checked": checked,
            "passed": c.passed,
            "asked": c.asked,
            "found": c.found,
        })
    }

    /// The messages found that `ids` names (none: all), decided: moved to their account's Junk
    /// folder when `junk`, else taken for not spam. No longer waiting either way. How many were
    /// moved, and how many were gone.
    fn spam_found_decide(&mut self, ids: Option<&[String]>, junk: bool) -> CmdResult {
        let chosen: Vec<String> =
            self.ai.spam.kept.found.iter().filter(|f| ids.is_none_or(|ids| ids.contains(&f.id))).map(|f| f.id.clone()).collect();
        let (mut moved, mut gone) = (0, 0);
        if junk {
            let mut here = Vec::new();
            for id in &chosen {
                match MessageKey::from_id(id).and_then(|k| self.shared_of(&k)) {
                    Some(m) => here.push(m),
                    None => gone += 1,
                }
            }
            // Still waiting when they couldn't be moved: nothing is lost.
            if !here.is_empty() {
                moved = self.move_messages(&here, &MoveTarget::Role(FolderRole::Junk))?;
            }
        }
        let s = &mut self.ai.spam;
        s.kept.found.retain(|f| !chosen.contains(&f.id));
        s.changed |= !chosen.is_empty();
        Ok(if junk { json!({"moved": moved, "gone": gone}) } else { json!({"notSpam": chosen.len()}) })
    }
}
