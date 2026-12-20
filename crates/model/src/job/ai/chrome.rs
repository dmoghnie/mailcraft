//! What MailCraft asks of the person's Chrome through its extension (`packaging/chrome-tab/`):
//! list the HTTPS tabs, open one, and in one tab read, click or go to a page. A tab's operation
//! names the site (`host`) MailCraft approved for it, and the extension acts only while that tab
//! is still on it, so a page that changed meanwhile is never read or clicked. Debug says only an
//! operation's name: its selector and address stay out of logs.
use std::fmt;

use serde::{Deserialize, Serialize};

use super::ScriptHttp;

/// The longest CSS selector, and the longest address, in bytes.
pub const CHROME_SELECTOR_MOST: usize = 4096;
const URL_MOST: usize = 8192;

/// One operation on the connected Chrome profile.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChromeOp {
    /// The HTTPS tabs: each one's id, site, title and whether it's the one in front.
    ListTabs {},
    /// A new tab in the background at `url`.
    OpenTab {
        url: String,
    },
    ReadTitle {
        tab: u32,
        host: String,
    },
    ReadUrl {
        tab: u32,
        host: String,
    },
    ReadText {
        tab: u32,
        host: String,
        selector: String,
    },
    Click {
        tab: u32,
        host: String,
        selector: String,
    },
    /// Tab `tab`, on `host`, goes to `url`.
    Navigate {
        tab: u32,
        host: String,
        url: String,
    },
}

/// `host` as a site an operation may name: a lowercase hostname, as Chrome writes one.
fn site_ok(host: &str) -> bool {
    !host.is_empty() && host.len() <= 253 && host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
}

/// The site of `url`, an HTTPS address with no name or password in it; none for another.
pub fn chrome_site(url: &str) -> Option<String> {
    if url.len() > URL_MOST || url.bytes().any(|b| b.is_ascii_control() || b == b'\\' || b == b' ') {
        return None;
    }
    ScriptHttp::https_host(url).map(|h| h.trim_end_matches('.').to_ascii_lowercase()).filter(|h| site_ok(h))
}

impl ChromeOp {
    /// The operation, when everything in it is in bounds: a tab id Chrome could give, a site,
    /// an HTTPS address, a selector.
    pub fn checked(self) -> Result<Self, &'static str> {
        let tab_ok = |tab: &u32| (1..=i32::MAX as u32).contains(tab);
        let selector_ok = |s: &str| !s.trim().is_empty() && s.len() <= CHROME_SELECTOR_MOST;
        match &self {
            Self::ListTabs {} => Ok(()),
            Self::OpenTab { url } => chrome_site(url).map(|_| ()).ok_or("give an HTTPS address"),
            Self::ReadTitle { tab, host } | Self::ReadUrl { tab, host } => {
                (tab_ok(tab) && site_ok(host)).then_some(()).ok_or("give a tab and its site")
            }
            Self::ReadText { tab, host, selector } | Self::Click { tab, host, selector } => {
                (tab_ok(tab) && site_ok(host) && selector_ok(selector)).then_some(()).ok_or("give a tab, its site and a selector")
            }
            Self::Navigate { tab, host, url } => {
                (tab_ok(tab) && site_ok(host) && chrome_site(url).is_some()).then_some(()).ok_or("give a tab, its site and an HTTPS address")
            }
        }
        .map(|()| self)
    }

    /// The tab it acts in; none for the list, or a new tab.
    pub fn tab(&self) -> Option<u32> {
        match self {
            Self::ListTabs {} | Self::OpenTab { .. } => None,
            Self::ReadTitle { tab, .. }
            | Self::ReadUrl { tab, .. }
            | Self::ReadText { tab, .. }
            | Self::Click { tab, .. }
            | Self::Navigate { tab, .. } => Some(*tab),
        }
    }

    /// The sites it reaches, each once: the tab's, and where it goes. None for the list.
    pub fn sites(&self) -> Vec<String> {
        let mut sites = Vec::new();
        match self {
            Self::ListTabs {} => {}
            Self::OpenTab { url } => sites.extend(chrome_site(url)),
            Self::ReadTitle { host, .. } | Self::ReadUrl { host, .. } | Self::ReadText { host, .. } | Self::Click { host, .. } => {
                sites.push(host.clone());
            }
            Self::Navigate { host, url, .. } => {
                sites.push(host.clone());
                sites.extend(chrome_site(url).filter(|to| to != host));
            }
        }
        sites
    }

    /// Whether it gives what a page holds (its title, address or text), not only what was done.
    pub fn reads_page(&self) -> bool {
        matches!(self, Self::ListTabs {} | Self::ReadTitle { .. } | Self::ReadUrl { .. } | Self::ReadText { .. })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::ListTabs {} => "list_tabs",
            Self::OpenTab { .. } => "open_tab",
            Self::ReadTitle { .. } => "read_title",
            Self::ReadUrl { .. } => "read_url",
            Self::ReadText { .. } => "read_text",
            Self::Click { .. } => "click",
            Self::Navigate { .. } => "navigate",
        }
    }
}

impl fmt::Debug for ChromeOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_operation_is_checked_and_names_the_sites_it_reaches_without_disclosing_them() {
        let go = ChromeOp::Navigate { tab: 4, host: "a.example".into(), url: "https://b.example/private-value?q=1".into() };
        assert_eq!(go.clone().checked().unwrap().sites(), ["a.example", "b.example"]);
        assert_eq!(format!("{go:?}"), "navigate");
        let open = ChromeOp::OpenTab { url: "https://Shop.Example./cart".into() };
        assert_eq!(open.sites(), ["shop.example"]);
        assert_eq!(ChromeOp::ListTabs {}.sites(), Vec::<String>::new());
        let parsed: ChromeOp = serde_json::from_value(json!({"op":"read_text","tab":3,"host":"a.example","selector":"main"})).unwrap();
        assert_eq!(parsed.tab(), Some(3));
        for bad in [
            ChromeOp::OpenTab { url: "http://a.example/".into() },
            ChromeOp::OpenTab { url: "https://someone@a.example/".into() },
            ChromeOp::OpenTab { url: "https://a.example/\nprivate-value".into() },
            ChromeOp::ReadTitle { tab: 0, host: "a.example".into() },
            ChromeOp::ReadTitle { tab: 1, host: "A.example".into() },
            ChromeOp::Click { tab: 1, host: "a.example".into(), selector: " ".into() },
            ChromeOp::Navigate { tab: 1, host: "a.example".into(), url: "javascript:private-value".into() },
        ] {
            assert!(!bad.checked().unwrap_err().contains("private-value"));
        }
        assert!(serde_json::from_value::<ChromeOp>(json!({"op":"evaluate","tab":1,"host":"a.example"})).is_err());
        assert!(serde_json::from_value::<ChromeOp>(json!({"op":"read_title","tab":1,"host":"a.example","extra":1})).is_err());
    }
}
