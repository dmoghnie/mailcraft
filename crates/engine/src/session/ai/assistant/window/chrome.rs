//! A Chrome connection (one Chrome profile, through MailCraft's extension) asks to connect when
//! the person chooses Connect in Chrome, and is the chat's they allow it in: one chat at a time,
//! never one arriving mail started or a helper. It disappears when the app exits. It carries the sites the person approved in that
//! chat: moving it to another chat, or ending it, forgets them.
use std::collections::BTreeMap;

use super::*;
use mailcraft_model::{AiWork, Job, job::BrowserTarget};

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

    /// Tab `tab`, opened by an action, is on `site` (none: not one MailCraft can use); the tab
    /// used last stays the one acted in.
    pub(in crate::session::ai::assistant) fn noted(&mut self, tab: u32, site: Option<String>) {
        let last = self.last_tab;
        self.seen(tab, site);
        self.last_tab = last;
    }

    pub(in crate::session::ai::assistant) fn approved(&self, site: &str) -> bool {
        self.sites.iter().any(|s| s == site)
    }
}

/// Chrome's request to connect, waiting for the person's Allow or Deny.
pub(in crate::session::ai::assistant) struct ChromeAsk {
    request: u64,
    profile: String,
}

/// What the window shows of a chat's Chrome connection: whether Chrome heard it was allowed
/// yet, and the sites the person approved in the chat.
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

    /// The Chrome profile asking to connect (its extension's Connect chosen), as it's named;
    /// none when none asks.
    pub fn chrome_asking(&self) -> Option<&str> {
        self.ai.assistant.chrome_ask.as_ref().map(|ask| ask.profile.as_str())
    }

    /// Whether chat `chat` may take Chrome's request: its browser is Chrome, it holds no
    /// connection, arriving mail didn't start it and it isn't a helper.
    pub fn chrome_may_allow(&self, chat: &str) -> bool {
        let a = &self.ai.assistant;
        a.chats.get(chat).is_some_and(|c| self.chrome_holder_refused(c).is_none()) && !a.chrome_tabs.contains_key(chat)
    }

    /// The person allowed Chrome's request in chat `chat`: the connection is the chat's once
    /// Chrome hears so, as one moved here would be.
    pub fn allow_chrome(&mut self, chat: &str) -> Result<(), CmdError> {
        let owner = self.assistant_chat(chat)?.clone();
        if let Some(why) = self.chrome_holder_refused(&owner) {
            return Err(why);
        }
        if self.ai.assistant.chrome_tabs.len() >= LINKS_MOST || self.ai.assistant.chrome_tabs.contains_key(chat) {
            return Err(CmdError::Disabled("Disconnect Chrome from this chat first.".into()));
        }
        let Some(ask) = self.ai.assistant.chrome_ask.take() else {
            return Err(CmdError::Disabled("Chrome isn't asking to connect now. Choose Connect in the MailCraft extension.".into()));
        };
        let binding = self.ai.next_id();
        let link = ChromeLink { binding, connected: false, sites: Vec::new(), tabs: BTreeMap::new(), last_tab: None };
        self.ai.assistant.chrome_tabs.insert(chat.into(), link);
        self.jobs.push(Job::Ai { work: AiWork::ChromeAccept { request: ask.request, binding, chat: label_of(&owner) } });
        Ok(())
    }

    /// The person denied Chrome's request: the extension says so.
    pub fn deny_chrome(&mut self) {
        if let Some(ask) = self.ai.assistant.chrome_ask.take() {
            self.jobs.push(Job::Ai { work: AiWork::ChromeRefuse { request: ask.request } });
        }
    }

    /// Chrome asks to connect (`request`, from the profile named `profile`), in place of any
    /// request before it: said in Activity too, for the person to allow in a chat on Chrome.
    pub(in crate::session::ai) fn chrome_asked(&mut self, request: u64, profile: String) {
        self.ai.assistant.chrome_ask = Some(ChromeAsk { request, profile });
        self.notice("Chrome wants to connect to MailCraft's AI. Allow it in a chat that uses Chrome as its browser.", false);
    }

    /// Chrome's request `request` ended unanswered.
    pub(in crate::session::ai) fn chrome_ask_ended(&mut self, request: u64) {
        if self.ai.assistant.chrome_ask.as_ref().is_some_and(|ask| ask.request == request) {
            self.ai.assistant.chrome_ask = None;
        }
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

    /// Site `site` approved in chat `chat`'s connection forgotten: asked again the next time.
    /// Whether it was approved there.
    pub fn chrome_forget_site(&mut self, chat: &str, site: &str) -> bool {
        let Some(link) = self.ai.assistant.chrome_tabs.get_mut(chat) else { return false };
        let before = link.sites.len();
        link.sites.retain(|s| s != site);
        let forgot = link.sites.len() != before;
        if forgot {
            self.assistant_changed(chat);
        }
        forgot
    }

    /// The chats holding a Chrome connection, for AI settings: each one's id, title, and the
    /// sites approved in it.
    pub fn chrome_connections(&self) -> Vec<(String, String, Vec<String>)> {
        let a = &self.ai.assistant;
        self.chrome_holders()
            .into_iter()
            .map(|id| {
                let title = a.chats.get(&id).map(|c| c.title.clone()).or_else(|| a.heads.iter().find(|h| h.id == id).map(|h| h.title.clone()));
                let sites = a.chrome_tabs.get(&id).map(|l| l.sites.clone()).unwrap_or_default();
                (id, title.unwrap_or_default(), sites)
            })
            .collect()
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

    /// Chat `chat`'s connection, once Chrome heard it was allowed.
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
            self.notice("Could not connect to Chrome. Choose Connect in the MailCraft extension again, then allow it in this chat.", true);
        }
    }
}
