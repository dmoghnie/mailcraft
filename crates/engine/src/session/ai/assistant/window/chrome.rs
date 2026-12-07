//! A Chrome extension grant belongs to one chat and disappears when the app exits.
use super::*;
use mailcraft_model::{
    AiWork, Job,
    job::{BrowserTarget, Secret},
};

pub(in crate::session::ai::assistant) struct ChromeTab {
    binding: u64,
    origin: Option<String>,
}

impl Session {
    /// The code is entered by the person into this chat's desktop controls.
    pub fn connect_chrome_tab(&mut self, chat: &str, code: Secret) -> Result<(), CmdError> {
        let ai = &self.prefs.ai;
        if !cfg!(target_os = "macos") || !ai.script_browser_on || !ai.script_web_enabled {
            return Err(CmdError::Disabled("Enable browser and internet access in AI settings.".into()));
        }
        let owner = self.assistant_chat(chat)?;
        let mail = owner.started_by_mail;
        let pinned = owner.browser_override.clone();
        let alternate = owner.alternate_browser;
        if mail || self.prefs.ai.browser_for_selection(alternate, pinned) != Some(BrowserTarget::ChromeTab) {
            return Err(CmdError::Disabled("Select the Chrome tab provider for this chat.".into()));
        }
        let hex = |s: &str| s.len() == 32 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !code.0.split_once('.').is_some_and(|(id, secret)| hex(id) && hex(secret)) {
            return Err(CmdError::Params("Enter the code shown by the MailCraft extension.".into()));
        }
        if self.ai.assistant.chrome_tabs.len() >= 8 || self.ai.assistant.chrome_tabs.contains_key(chat) {
            return Err(CmdError::Disabled("Disconnect the existing Chrome tab first.".into()));
        }
        let binding = self.ai.next_id();
        self.ai.assistant.chrome_tabs.insert(chat.into(), ChromeTab { binding, origin: None });
        self.jobs.push(Job::Ai { work: AiWork::ChromeConnect { binding, chat: chat.into(), code } });
        Ok(())
    }

    pub fn disconnect_chrome_tab(&mut self, chat: &str) {
        if let Some(tab) = self.ai.assistant.chrome_tabs.remove(chat) {
            self.jobs.push(Job::Ai { work: AiWork::ChromeDisconnect { binding: tab.binding } });
        }
    }

    /// None when disconnected; the origin arrives when the extension confirms the grant.
    pub fn chrome_tab(&self, chat: &str) -> Option<Option<&str>> {
        self.ai.assistant.chrome_tabs.get(chat).map(|tab| tab.origin.as_deref())
    }

    pub(in crate::session::ai::assistant) fn chrome_binding(&self, chat: &str) -> Option<u64> {
        self.ai.assistant.chrome_tabs.get(chat).filter(|tab| tab.origin.is_some()).map(|tab| tab.binding)
    }

    pub(in crate::session::ai) fn chrome_connection(&mut self, binding: u64, origin: Option<String>) {
        let entry = self.ai.assistant.chrome_tabs.iter_mut().find(|(_, tab)| tab.binding == binding);
        if let Some((chat, tab)) = entry {
            if let Some(origin) = origin {
                tab.origin = Some(origin);
            } else {
                let failed = tab.origin.is_none();
                let chat = chat.clone();
                self.ai.assistant.chrome_tabs.remove(&chat);
                if failed {
                    self.notice("Could not connect to Chrome. Share the tab again and enter the new code in this chat.", true);
                }
            }
        }
    }
}
