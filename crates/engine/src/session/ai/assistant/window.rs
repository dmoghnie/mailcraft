//! What the window needs of the assistant: its pane (shown or not, and how wide), the chats to
//! pick from, a chat as it stands, and the model a chat asks. Nothing here changes a chat.

mod browser;
mod chrome;
pub use browser::BrowserPane;
pub(super) use browser::continuity::BrowserScope;
pub use browser::internals as browser_internals;
pub(super) use browser::{BrowserChecks, BrowserPages};
pub(super) use chrome::{ChromeAsk, ChromeLink};

use std::ops::RangeInclusive;

use super::*;
use crate::{CmdError, Session};

/// How wide the assistant's pane may be dragged.
pub const ASSISTANT_WIDTH: RangeInclusive<u16> = 300..=720;

/// The assistant's pane beside the mail: shown or not, and its width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AssistantPane {
    pub shown: bool,
    pub width: u16,
}

impl Default for AssistantPane {
    fn default() -> Self {
        AssistantPane { shown: false, width: 380 }
    }
}

impl Session {
    /// Read the saved headers once before the window filters or pages through them.
    pub fn assistant_history(&mut self) -> &Assistant {
        self.assistant_load();
        &self.ai.assistant
    }

    /// The chats kept, newest first (their list read from this computer the first time).
    pub fn assistant_heads(&mut self) -> Vec<ChatHead> {
        self.assistant_history().heads().cloned().collect()
    }

    /// The scripts MailCraft's AI keeps, read from this computer the first time (MailCraft's
    /// own when none were kept).
    pub fn assistant_scripts(&mut self) -> &[KeptScript] {
        self.kept_load();
        self.ai.assistant.kept_scripts()
    }

    /// The skills MailCraft's AI keeps, read from this computer the first time (MailCraft's own
    /// when none were kept).
    pub fn assistant_skills(&mut self) -> &[Skill] {
        self.skills_load();
        self.skills()
    }

    /// Chat `id` as it stands, read from this computer if it isn't yet: none when there's no
    /// such chat or its file couldn't be read.
    pub fn assistant_shown(&mut self, id: &str) -> Option<&Chat> {
        self.assistant_chat(id).ok()?;
        let assistant = &mut self.ai.assistant;
        if let Some(head) = assistant.heads.iter_mut().find(|head| head.id == id)
            && head.unread
        {
            head.unread = false;
            assistant.heads_changed = true;
        }
        assistant.chat(id)
    }

    /// Chat `id` as it stands, read from this computer if it isn't yet, and left unread: the
    /// assistant's Agents view (fork issue 143) shows what it's doing without the person reading
    /// it.
    pub fn assistant_peek(&mut self, id: &str) -> Option<&Chat> {
        self.assistant_chat(id).ok()?;
        self.ai.assistant.chat(id)
    }

    /// The model `chat` asks now (a new chat: one with no turns yet), or why there's none it may
    /// ask.
    pub fn assistant_model(&self, chat: &Chat) -> Result<AiProfile, CmdError> {
        self.assistant_profile(chat)
    }

    /// What `item` is called in the window: a message's subject (a quote's, its message's), a
    /// folder's name; none for a message no longer here.
    pub fn assistant_item_name(&mut self, item: &ContextItem) -> Option<String> {
        match item {
            ContextItem::Message { id } | ContextItem::Quote { id, .. } => {
                let key = mailcraft_model::MessageKey::from_id(id)?;
                self.shared_of(&key).map(|m| m.subject.clone())
            }
            ContextItem::Folder { account, folder } => Some(self.folder_name(account, folder)),
        }
    }
}
