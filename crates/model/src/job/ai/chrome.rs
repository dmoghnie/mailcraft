//! What MailCraft asks of the person's Chrome through its extension (`packaging/chrome-tab/`):
//! list the HTTPS tabs, open one, and in one tab read, click or go to a page, download a file
//! into the chat or upload one of the chat's files (owner decision, 2026-12-20). A tab's operation
//! names the site (`host`) MailCraft approved for it, and the extension acts only while that tab
//! is still on it, so a page that changed meanwhile is never read or clicked. Debug says only an
//! operation's name: its selector and address stay out of logs.
use std::fmt;

use serde::{Deserialize, Serialize};

use super::ScriptHttp;

/// The longest CSS selector, and the longest address, in bytes.
pub const CHROME_SELECTOR_MOST: usize = 4096;
const URL_MOST: usize = 8192;
/// The largest file downloaded into a chat, and uploaded from one, in bytes.
pub const CHROME_DOWNLOAD_MOST: usize = 25 << 20;
pub const CHROME_UPLOAD_MOST: usize = 20 << 20;
/// The longest file name and type an upload gives, in bytes.
const FILE_NAME_MOST: usize = 255;
const MIME_MOST: usize = 127;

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
    /// The file a click on the one element `selector` matches downloads, or the one at `url`
    /// (on the tab's own site): its name, type and bytes come back, and Chrome forgets it.
    Download {
        tab: u32,
        host: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selector: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
    /// The file `name` (type `mime`, bytes `data` in base64) put into the file field `selector`
    /// matches, or dropped on the element (`drop`). Nothing is submitted.
    Upload {
        tab: u32,
        host: String,
        selector: String,
        name: String,
        mime: String,
        data: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        drop: bool,
    },
}

/// `name` as a file's name: one line, no folder in it, not too long.
pub fn chrome_file_name_ok(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= FILE_NAME_MOST
        && !name.chars().any(|c| c.is_control() || c == '/' || c == '\\')
        && name != "."
        && name != ".."
}

/// `mime` as a file's type: `type/subtype`, plain ASCII.
pub fn chrome_mime_ok(mime: &str) -> bool {
    mime.len() <= MIME_MOST
        && mime.split_once('/').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
        && mime.bytes().all(|b| b.is_ascii_alphanumeric() || b"/+-.;=_ ".contains(&b))
}

/// Whether `data` is base64 of at most `most` bytes.
fn base64_ok(data: &str, most: usize) -> bool {
    !data.is_empty()
        && data.len().is_multiple_of(4)
        && data.len() / 4 * 3 <= most.saturating_add(2)
        && data.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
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
            Self::Download { tab, host, selector, url } => {
                let what = match (selector, url) {
                    (Some(s), None) => selector_ok(s),
                    (None, Some(u)) => chrome_site(u).as_ref() == Some(host),
                    _ => false,
                };
                (tab_ok(tab) && site_ok(host) && what).then_some(()).ok_or("give a tab, its site, and a selector or an address on that site")
            }
            Self::Upload { tab, host, selector, name, mime, data, .. } => (tab_ok(tab)
                && site_ok(host)
                && selector_ok(selector)
                && chrome_file_name_ok(name)
                && chrome_mime_ok(mime)
                && base64_ok(data, CHROME_UPLOAD_MOST))
            .then_some(())
            .ok_or("give a tab, its site, a selector and a file of at most 20 MB"),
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
            | Self::Navigate { tab, .. }
            | Self::Download { tab, .. }
            | Self::Upload { tab, .. } => Some(*tab),
        }
    }

    /// The sites it reaches, each once: the tab's, and where it goes. None for the list.
    pub fn sites(&self) -> Vec<String> {
        let mut sites = Vec::new();
        match self {
            Self::ListTabs {} => {}
            Self::OpenTab { url } => sites.extend(chrome_site(url)),
            Self::ReadTitle { host, .. }
            | Self::ReadUrl { host, .. }
            | Self::ReadText { host, .. }
            | Self::Click { host, .. }
            | Self::Download { host, .. }
            | Self::Upload { host, .. } => {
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
            Self::Download { .. } => "download",
            Self::Upload { .. } => "upload",
        }
    }

    /// Whether it moves a file between the chat and a site.
    pub fn moves_a_file(&self) -> bool {
        matches!(self, Self::Download { .. } | Self::Upload { .. })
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
        let named = |name: &str, mime: &str, data: &str| ChromeOp::Upload {
            tab: 1,
            host: "a.example".into(),
            selector: "input[type=file]".into(),
            name: name.into(),
            mime: mime.into(),
            data: data.into(),
            drop: false,
        };
        let file = |data: &str| named("private-value.pdf", "application/pdf", data);
        let upload = file("JVBERg==").checked().unwrap();
        assert_eq!(
            (upload.sites(), format!("{upload:?}")),
            (vec!["a.example".to_string()], "upload".to_string()),
            "its name and bytes stay out of logs"
        );
        let down = |selector: Option<&str>, url: Option<&str>| ChromeOp::Download {
            tab: 1,
            host: "a.example".into(),
            selector: selector.map(Into::into),
            url: url.map(Into::into),
        };
        assert!(down(Some("a.invoice"), None).checked().is_ok());
        assert!(down(None, Some("https://a.example/invoice.pdf")).checked().is_ok());
        for bad in [
            down(None, None),
            down(Some("a"), Some("https://a.example/x")),
            down(None, Some("https://b.example/private-value")),
            file("not base64!"),
            file(&"A".repeat((CHROME_UPLOAD_MOST + 3) / 3 * 4 + 8)),
            named("../private-value", "application/pdf", "JVBERg=="),
            named("private-value.pdf", "text", "JVBERg=="),
        ] {
            assert!(!bad.checked().unwrap_err().contains("private-value"));
        }
        assert!(serde_json::from_value::<ChromeOp>(json!({"op":"read_title","tab":1,"host":"a.example","extra":1})).is_err());
    }
}
