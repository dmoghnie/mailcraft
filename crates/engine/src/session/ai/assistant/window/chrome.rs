//! A Chrome connection (one Chrome profile, through MailCraft's extension) belongs to one chat
//! at a time and disappears when the app exits. It carries the sites the person approved in that
//! chat: moving it to another chat, or ending it, forgets them.
use std::collections::BTreeMap;

use super::*;
use mailcraft_model::{
    AiWork, Job,
    job::{BrowserTarget, Secret},
};

/// The most Chrome connections at once (one per chat, each another Chrome profile).
const LINKS_MOST: usize = 8;
/// The most tabs whose site is remembered for a connection.
const TABS_KEPT: usize = 200;
/// The longest chat name Chrome's extension shows, in bytes.
const LABEL_MOST: usize = 120;

pub(in crate::session::ai::assistant) struct ChromeLink {
    pub(in crate::session::ai::assistant) binding: u64,
    connected: bool,
    /// The sites (hosts) the person approved in this chat, in the order they did.
    pub(in crate::session::ai::assistant) sites: Vec<String>,
    /// Each tab's site as last seen (listed, opened, gone to), and the tab used last.
    pub(in crate::session::ai::assistant) tabs: BTreeMap<u32, String>,
    pub(in crate::session::ai::assistant) last_tab: Option<u32>,
}

impl ChromeLink {
    /// Tab `tab` is on `site` (none: a page MailCraft can't use), and is the one used last.
    pub(in crate::session::ai::assistant) fn seen(&mut self, tab: u32, site: Option<String>) {
        match site {
            Some(site) if self.tabs.len() < TABS_KEPT || self.tabs.contains_key(&tab) => {
                self.tabs.insert(tab, site);
            }
            _ => {
                self.tabs.remove(&tab);
            }
        }
        self.last_tab = Some(tab);
    }

    pub(in crate::session::ai::assistant) fn approved(&self, site: &str) -> bool {
        self.sites.iter().any(|s| s == site)
    }
}

/// What the window shows of a chat's Chrome connection: whether Chrome took the pairing yet,
/// and the sites the person approved in the chat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChromeShare {
    pub connected: bool,
    pub sites: Vec<String>,
}

/// A chat's name as Chrome's extension shows it: its title on one line, else its id.
fn label_of(chat: &Chat) -> String {
    let title: String = chat.title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let title = title.trim();
    let named = if title.is_empty() { chat.id.as_str() } else { title };
    let mut label = String::new();
    for c in named.chars() {
        if label.len() + c.len_utf8() > LABEL_MOST {
            break;
        }
        label.push(c);
    }
    label
}

impl Session {
    /// Why chat `chat` can't hold a Chrome connection: one arriving mail started, a helper, or
    /// one whose browser isn't Chrome.
    fn chrome_holder_refused(&self, chat: &Chat) -> Option<CmdError> {
        let ai = &self.prefs.ai;
        if !cfg!(target_os = "macos") || !ai.script_browser_on || !ai.script_web_enabled {
            return Some(CmdError::Disabled("Enable browser and internet access in AI settings.".into()));
        }
        if chat.started_by_mail || chat.helper.is_some() {
            return Some(CmdError::Disabled("Chrome isn't used in a run arriving mail started, or by a helper.".into()));
        }
        (ai.browser_for_chat(chat) != Some(BrowserTarget::ChromeTab)).then(|| CmdError::Disabled("Select Chrome as this chat's browser.".into()))
    }

    /// The code is entered by the person into this chat's desktop controls.
    pub fn connect_chrome(&mut self, chat: &str, code: Secret) -> Result<(), CmdError> {
        let owner = self.assistant_chat(chat)?.clone();
        if let Some(why) = self.chrome_holder_refused(&owner) {
            return Err(why);
        }
        let hex = |s: &str| s.len() == 32 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !code.0.split_once('.').is_some_and(|(id, secret)| hex(id) && hex(secret)) {
            return Err(CmdError::Params("Enter the code shown by the MailCraft extension.".into()));
        }
        if self.ai.assistant.chrome_tabs.len() >= LINKS_MOST || self.ai.assistant.chrome_tabs.contains_key(chat) {
            return Err(CmdError::Disabled("Disconnect Chrome from this chat first.".into()));
        }
        let binding = self.ai.next_id();
        let link = ChromeLink { binding, connected: false, sites: Vec::new(), tabs: BTreeMap::new(), last_tab: None };
        self.ai.assistant.chrome_tabs.insert(chat.into(), link);
        self.jobs.push(Job::Ai { work: AiWork::ChromeConnect { binding, chat: label_of(&owner), code } });
        Ok(())
    }

    /// Chat `chat`'s Chrome connection ended, its approved sites forgotten.
    pub fn disconnect_chrome(&mut self, chat: &str) {
        if let Some(link) = self.ai.assistant.chrome_tabs.remove(chat) {
            self.jobs.push(Job::Ai { work: AiWork::ChromeDisconnect { binding: link.binding } });
        }
        self.chrome_let_go(chat, "Chrome disconnected from this chat.");
    }

    /// Chat `chat`'s Chrome connection, as the window shows it; none when it holds none.
    pub fn chrome_share(&self, chat: &str) -> Option<ChromeShare> {
        self.ai.assistant.chrome_tabs.get(chat).map(|link| ChromeShare { connected: link.connected, sites: link.sites.clone() })
    }

    /// The chats holding a Chrome connection.
    pub fn chrome_holders(&self) -> Vec<String> {
        let mut holders: Vec<String> = self.ai.assistant.chrome_tabs.keys().cloned().collect();
        holders.sort();
        holders
    }

    /// Another chat than `chat` holding a Chrome connection, for the window to offer to move
    /// it here: its id, and its title.
    pub fn chrome_elsewhere(&self, chat: &str) -> Option<(String, String)> {
        let holder = self.chrome_holders().into_iter().find(|h| h != chat)?;
        let a = &self.ai.assistant;
        let title = a.chats.get(&holder).map(|c| c.title.clone()).or_else(|| a.heads.iter().find(|h| h.id == holder).map(|h| h.title.clone()));
        Some((holder, title.unwrap_or_default()))
    }

    /// Chat `from`'s Chrome connection moved to chat `to`, which uses it from now on with no site
    /// approved: refused into a chat arriving mail started, a helper, one whose browser isn't
    /// Chrome, or one holding a connection already.
    pub fn move_chrome(&mut self, from: &str, to: &str) -> Result<(), CmdError> {
        if from == to {
            return Err(CmdError::Params("Chrome is in this chat already.".into()));
        }
        let target = self.assistant_chat(to)?.clone();
        if let Some(why) = self.chrome_holder_refused(&target) {
            return Err(why);
        }
        if self.ai.assistant.chrome_tabs.contains_key(to) {
            return Err(CmdError::Disabled("Disconnect Chrome from this chat first.".into()));
        }
        let Some(link) = self.ai.assistant.chrome_tabs.remove(from) else {
            return Err(CmdError::Disabled("That chat isn't connected to Chrome.".into()));
        };
        self.chrome_let_go(from, "Chrome moved to another chat.");
        let binding = link.binding;
        let moved = ChromeLink { binding, connected: link.connected, sites: Vec::new(), tabs: BTreeMap::new(), last_tab: None };
        self.ai.assistant.chrome_tabs.insert(to.into(), moved);
        self.jobs.push(Job::Ai { work: AiWork::ChromeLabel { binding, chat: label_of(&target) } });
        self.assistant_changed(from);
        self.assistant_changed(to);
        Ok(())
    }

    /// Chat `chat`'s connection, once Chrome took the pairing.
    pub(in crate::session::ai::assistant) fn chrome_link(&self, chat: &str) -> Option<&ChromeLink> {
        self.ai.assistant.chrome_tabs.get(chat).filter(|link| link.connected)
    }

    pub(in crate::session::ai::assistant) fn chrome_link_mut(&mut self, chat: &str) -> Option<&mut ChromeLink> {
        self.ai.assistant.chrome_tabs.get_mut(chat).filter(|link| link.connected)
    }

    pub(in crate::session::ai::assistant) fn chrome_binding(&self, chat: &str) -> Option<u64> {
        self.chrome_link(chat).map(|link| link.binding)
    }

    pub(in crate::session::ai) fn chrome_connection(&mut self, binding: u64, connected: bool) {
        let entry = self.ai.assistant.chrome_tabs.iter_mut().find(|(_, link)| link.binding == binding);
        let Some((chat, link)) = entry else { return };
        if connected {
            link.connected = true;
            return;
        }
        let failed = !link.connected;
        let chat = chat.clone();
        self.ai.assistant.chrome_tabs.remove(&chat);
        self.chrome_let_go(&chat, "Chrome disconnected from this chat.");
        if failed {
            self.notice("Could not connect to Chrome. Choose Connect in the MailCraft extension again and enter the new code in this chat.", true);
        }
    }
}
