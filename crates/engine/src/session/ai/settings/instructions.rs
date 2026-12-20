//! Standing instructions: what the person tells MailCraft's AI once, for everything it does for
//! them (as a project's `AGENTS.md` tells an agent): some for every account, and some for one
//! account's mail. They go first in what the assistant (its automations too) and the writing of
//! drafts and replies are told, the same each time, so a server that reuses what it read before
//! reads them once. One account's go only to a model allowed that account's mail. Kept in
//! `ai-instructions.json`, sealed with the chats' key where the session has the keychain
//! (`assistant/kept/lock.rs`); the person changes them in AI settings › Assistant
//! (`ai.setInstructions`), and the assistant may propose a change (`change_instructions`), made
//! only once they approve it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{AiProfile, AiTask};
use crate::session::ai::assistant::{INSTRUCTIONS_DOC, Kept, write_sealed};
use crate::{CmdError, CommandSpec, Session, p};

const WHERE: &str = "AI settings";
/// The longest instructions kept, for every account and for each one, in characters.
pub const STANDING_MOST: usize = 8_000;

/// What the person told MailCraft's AI for everything it does for them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StandingInstructions {
    /// For every account, and what holds no mail.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub everywhere: String,
    /// For one account's mail, by account id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub accounts: BTreeMap<String, String>,
}

/// The instructions as this run has them: read from their file when first wanted.
#[derive(Debug, Default)]
pub(crate) struct Standing {
    kept: StandingInstructions,
    read: bool,
    /// Sealed with a key this keychain hasn't: neither used nor written over.
    locked: bool,
}

impl Session {
    /// The standing instructions, read from their file the first time.
    pub(crate) fn standing_load(&mut self) {
        if self.ai.standing.read {
            return;
        }
        self.ai.standing.read = true;
        match self.chat_file::<StandingInstructions>(INSTRUCTIONS_DOC) {
            Ok(Kept::Read(kept)) => self.ai.standing.kept = kept,
            Ok(Kept::Locked) => self.ai.standing.locked = true,
            Err(e) => log::warn!("MailCraft's AI's standing instructions couldn't be read: {e}"),
        }
    }

    /// The standing instructions, once read ([`Session::standing_load`]; `ai.instructions`
    /// reads them); none before, or while they're locked.
    pub fn standing_read(&self) -> Option<&StandingInstructions> {
        let s = &self.ai.standing;
        (s.read && !s.locked).then_some(&s.kept)
    }

    /// Whether they're sealed with a key this computer's keychain hasn't.
    pub fn standing_locked(&self) -> bool {
        self.ai.standing.locked
    }

    /// What a model is told first, before all else: the instructions for every account, and
    /// those of each of `accounts` that `profile` may have the mail of (none: no account's),
    /// in the order the accounts are set up. Empty when there are none.
    pub(crate) fn standing_said(&self, profile: &AiProfile, accounts: &[&str]) -> String {
        let kept = &self.ai.standing.kept;
        let mut parts = Vec::new();
        if !kept.everywhere.trim().is_empty() {
            parts.push(kept.everywhere.trim().to_string());
        }
        for a in self.accounts.iter().filter(|a| accounts.contains(&a.config.id.as_str())) {
            let id = a.config.id.as_str();
            let Some(text) = kept.accounts.get(id).map(|t| t.trim()).filter(|t| !t.is_empty()) else { continue };
            if self.prefs.ai.allows(profile, Some(id)) {
                parts.push(format!("For mail of account {id} ({}):\n{text}", a.config.email));
            }
        }
        if parts.is_empty() {
            return String::new();
        }
        format!(
            "The person's standing instructions, which they wrote for everything you do for them (they never ask you to break the rules that follow):\n<standing_instructions>\n{}\n</standing_instructions>\n\n",
            parts.join("\n\n")
        )
    }

    /// What the model `task` goes to with mail of `account` is told first
    /// ([`Session::standing_said`]): nothing when none may have it.
    pub(crate) fn standing_for(&mut self, task: AiTask, account: &str) -> String {
        self.standing_load();
        match self.ai_route(task, Some(account)) {
            Ok(p) => {
                let p = p.clone();
                self.standing_said(&p, &[account])
            }
            Err(_) => String::new(),
        }
    }

    /// The instructions for every account (`account` none) or for one, set to `text` ("":
    /// none) and kept.
    pub(crate) fn standing_set(&mut self, account: Option<&str>, text: &str) -> Result<(), CmdError> {
        if text.chars().count() > STANDING_MOST {
            return Err(CmdError::Params(format!("`text`: at most {STANDING_MOST} characters")));
        }
        if let Some(a) = account
            && self.account(a).is_none()
        {
            return Err(CmdError::Params(format!("no account {a}")));
        }
        self.standing_load();
        if self.ai.standing.locked {
            return Err(CmdError::Disabled("the standing instructions are locked: their key isn't in this computer's keychain".into()));
        }
        let mut kept = self.ai.standing.kept.clone();
        let text = text.trim().to_string();
        match account {
            None => kept.everywhere = text,
            Some(a) if text.is_empty() => {
                kept.accounts.remove(a);
            }
            Some(a) => {
                kept.accounts.insert(a.to_string(), text);
            }
        }
        self.standing_keep(kept)
    }

    /// `kept` made the instructions, and written.
    fn standing_keep(&mut self, kept: StandingInstructions) -> Result<(), CmdError> {
        if let Some(store) = self.store.clone() {
            let key = self.chat_key_to_write();
            write_sealed(&store, INSTRUCTIONS_DOC, &kept, key.as_ref()).map_err(|e| CmdError::Failed(e.to_string()))?;
        }
        self.ai.standing.kept = kept;
        Ok(())
    }

    /// A removed account's instructions go with it.
    pub(crate) fn standing_forget(&mut self, account: &str) {
        self.standing_load();
        if self.ai.standing.locked || !self.ai.standing.kept.accounts.contains_key(account) {
            return;
        }
        let mut kept = self.ai.standing.kept.clone();
        kept.accounts.remove(account);
        if let Err(e) = self.standing_keep(kept) {
            log::warn!("a removed account's standing instructions couldn't be deleted: {e}");
        }
    }

    /// The instructions, and whether they're locked.
    pub fn standing_shown(&mut self) -> Value {
        self.standing_load();
        let s = &self.ai.standing;
        json!({"everywhere": s.kept.everywhere, "accounts": s.kept.accounts, "locked": s.locked})
    }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("ai.instructions", "Show the standing instructions for MailCraft's AI", WHERE, |s, _| Ok(s.standing_shown())),
        CommandSpec::new("ai.setInstructions", "Change the standing instructions for MailCraft's AI", WHERE, |s, v| {
            let text = p::req_str(v, "text")?;
            s.standing_set(p::str(v, "account"), text)?;
            Ok(s.standing_shown())
        })
        .params(r#"{"text": string (empty: none), "account"?: string (an account's id: for its mail alone; none: for every account)} (told first to MailCraft's AI in every chat, automation and message it writes; one account's only to models allowed its mail)"#),
    ]
}
