//! What MailCraft asks of the person's Chrome through its extension (`packaging/chrome-tab/`):
//! list the HTTPS tabs, open one, and in one tab read, click or go to a page, download a file
//! into the chat or upload one of the chat's files (owner decision, 2026-12-20); take its page
//! map, act by its refs (click, type, choose an option, press a key) and wait for the page
//! (owner decision, 2026-12-21: `page.rs`). A tab's operation
//! names the site (`host`) MailCraft approved for it, and the extension acts only while that tab
//! is still on it, so a page that changed meanwhile is never read or clicked. Debug says only an
//! operation's name: its selector and address stay out of logs.
use std::fmt;

use serde::{Deserialize, Serialize};

use super::ScriptHttp;

mod forms;
mod page;

pub use forms::{CHROME_FORM_SITES_MOST, ChromeFormPolicy, ChromeSubmit};
pub use page::{
    CHROME_FIND_TEXT_MOST, CHROME_KEYS, CHROME_MAP_ITEMS_MOST, CHROME_TYPE_MOST, CHROME_WAIT_MOST_MS, ChromeMapMode, ChromeTarget, ChromeWait,
    chrome_ref_ok,
};

/// The longest CSS selector, and the longest address, in bytes.
pub const CHROME_SELECTOR_MOST: usize = 4096;
const URL_MOST: usize = 8192;
/// The largest file downloaded into a chat, and uploaded from one, in bytes.
pub const CHROME_DOWNLOAD_MOST: usize = 25 << 20;
pub const CHROME_UPLOAD_MOST: usize = 20 << 20;
/// The longest file name and type an upload gives, in bytes.
const FILE_NAME_MOST: usize = 255;
const MIME_MOST: usize = 127;
/// What's said of an operation Chrome didn't answer within its time
/// ([`ChromeOp::answer_within_ms`]), by MailCraft's worker for its own wait and by the Chrome
/// host for its own and the extension's. The chat asks once more by it, where the operation is
/// safe to repeat ([`ChromeOp::repeats_safely`]).
pub const CHROME_NO_ANSWER: &str = "Chrome didn't answer in time.";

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
    /// The tab's page map: what a person can act on (and its text, `mode` text), each with a
    /// ref, within the element `within` names when said, at most `most` items.
    Snapshot {
        tab: u32,
        host: String,
        #[serde(default, skip_serializing_if = "ChromeMapMode::is_default")]
        mode: ChromeMapMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within: Option<ChromeTarget>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        most: Option<u16>,
    },
    Click {
        tab: u32,
        host: String,
        target: ChromeTarget,
    },
    /// `text` typed into the field or editable element `target` names, in place of what it held.
    Type {
        tab: u32,
        host: String,
        target: ChromeTarget,
        text: String,
    },
    /// The option of the select `target` names whose value or text is `option`.
    Select {
        tab: u32,
        host: String,
        target: ChromeTarget,
        option: String,
    },
    /// One of [`CHROME_KEYS`] pressed on the focused element, or on `target`, focused first.
    Key {
        tab: u32,
        host: String,
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<ChromeTarget>,
    },
    /// Wait until `until`, at most `timeout_ms`.
    Wait {
        tab: u32,
        host: String,
        until: ChromeWait,
        timeout_ms: u32,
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
            Self::ReadText { tab, host, selector } => {
                (tab_ok(tab) && site_ok(host) && selector_ok(selector)).then_some(()).ok_or("give a tab, its site and a selector")
            }
            Self::Snapshot { tab, host, within, most, .. } => (tab_ok(tab)
                && site_ok(host)
                && within.as_ref().is_none_or(ChromeTarget::placed)
                && most.is_none_or(|m| (1..=CHROME_MAP_ITEMS_MOST).contains(&m)))
            .then_some(())
            .ok_or("give a tab, its site, and for `within` a ref or a selector"),
            Self::Click { tab, host, target } => {
                (tab_ok(tab) && site_ok(host) && target.ok()).then_some(()).ok_or("give a tab, its site, and a ref, a text or a selector")
            }
            Self::Type { tab, host, target, text } => (tab_ok(tab) && site_ok(host) && target.ok() && text.len() <= CHROME_TYPE_MOST)
                .then_some(())
                .ok_or("give a tab, its site, the field, and at most 16 KB of text"),
            Self::Select { tab, host, target, option } => {
                (tab_ok(tab) && site_ok(host) && target.ok() && !option.trim().is_empty() && option.len() <= CHROME_FIND_TEXT_MOST)
                    .then_some(())
                    .ok_or("give a tab, its site, the select and its option")
            }
            Self::Key { tab, host, key, target } => {
                (tab_ok(tab) && site_ok(host) && CHROME_KEYS.contains(&key.as_str()) && target.as_ref().is_none_or(ChromeTarget::ok))
                    .then_some(())
                    .ok_or("give a tab, its site, and Enter, Escape, Tab or an arrow key")
            }
            Self::Wait { tab, host, until, timeout_ms } => {
                (tab_ok(tab) && site_ok(host) && until.ok() && (100..=CHROME_WAIT_MOST_MS).contains(timeout_ms))
                    .then_some(())
                    .ok_or("give a tab, its site, what to wait for, and at most 30 seconds")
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
            | Self::Snapshot { tab, .. }
            | Self::Click { tab, .. }
            | Self::Type { tab, .. }
            | Self::Select { tab, .. }
            | Self::Key { tab, .. }
            | Self::Wait { tab, .. }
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
            | Self::Snapshot { host, .. }
            | Self::Click { host, .. }
            | Self::Type { host, .. }
            | Self::Select { host, .. }
            | Self::Key { host, .. }
            | Self::Wait { host, .. }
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

    /// Whether it gives what a page holds (its title, address, text or map), not only what was
    /// done.
    pub fn reads_page(&self) -> bool {
        matches!(self, Self::ListTabs {} | Self::ReadTitle { .. } | Self::ReadUrl { .. } | Self::ReadText { .. } | Self::Snapshot { .. })
    }

    /// Whether it acts on a page, so the extension reports what changed after it settles: the
    /// address, the title, new tabs, a download started, the page map's changes.
    pub fn acts(&self) -> bool {
        matches!(self, Self::OpenTab { .. } | Self::Click { .. } | Self::Type { .. } | Self::Select { .. } | Self::Key { .. } | Self::Navigate { .. })
    }

    /// Whether doing it again changes nothing: it only lists, reads or waits. What acts on a
    /// page, goes to one or moves a file is never done twice by itself: the first may have been
    /// done though its answer didn't come. Each operation is named, so a new one is decided.
    pub fn repeats_safely(&self) -> bool {
        match self {
            Self::ListTabs {} | Self::ReadTitle { .. } | Self::ReadUrl { .. } | Self::ReadText { .. } | Self::Snapshot { .. } | Self::Wait { .. } => {
                true
            }
            Self::OpenTab { .. }
            | Self::Click { .. }
            | Self::Type { .. }
            | Self::Select { .. }
            | Self::Key { .. }
            | Self::Navigate { .. }
            | Self::Download { .. }
            | Self::Upload { .. } => false,
        }
    }

    /// How long MailCraft waits for Chrome's answer, in milliseconds: a file moved takes a while,
    /// a wait its own time and the page's settling after.
    pub fn answer_within_ms(&self) -> u64 {
        match self {
            Self::Download { .. } | Self::Upload { .. } => 120_000,
            Self::Wait { timeout_ms, .. } => u64::from(*timeout_ms) + 8_000,
            _ => 20_000,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::ListTabs {} => "list_tabs",
            Self::OpenTab { .. } => "open_tab",
            Self::ReadTitle { .. } => "read_title",
            Self::ReadUrl { .. } => "read_url",
            Self::ReadText { .. } => "read_text",
            Self::Snapshot { .. } => "snapshot",
            Self::Click { .. } => "click",
            Self::Type { .. } => "type",
            Self::Select { .. } => "select",
            Self::Key { .. } => "key",
            Self::Wait { .. } => "wait",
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
            ChromeOp::Click { tab: 1, host: "a.example".into(), target: ChromeTarget::selector(" ") },
            ChromeOp::Click { tab: 1, host: "a.example".into(), target: ChromeTarget::reference("private-value") },
            ChromeOp::Key { tab: 1, host: "a.example".into(), key: "private-value".into(), target: None },
            ChromeOp::Type { tab: 1, host: "a.example".into(), target: ChromeTarget::reference("e1"), text: "x".repeat(CHROME_TYPE_MOST + 1) },
            ChromeOp::Wait { tab: 1, host: "a.example".into(), until: ChromeWait::Load {}, timeout_ms: CHROME_WAIT_MOST_MS + 1 },
            ChromeOp::Snapshot {
                tab: 1,
                host: "a.example".into(),
                mode: ChromeMapMode::Text,
                within: Some(ChromeTarget::text("x", None)),
                most: None,
            },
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

    #[test]
    fn the_page_maps_operations_go_as_the_extension_reads_them_and_are_held_to_their_bounds() {
        let click = ChromeOp::Click { tab: 2, host: "a.example".into(), target: ChromeTarget::reference("e7") };
        assert_eq!(serde_json::to_value(&click).unwrap(), json!({"op":"click","tab":2,"host":"a.example","target":{"ref":"e7"}}));
        let snap: ChromeOp =
            serde_json::from_value(json!({"op":"snapshot","tab":2,"host":"a.example","mode":"text","within":{"selector":"main"}})).unwrap();
        assert!(snap.clone().checked().is_ok() && snap.reads_page() && !snap.acts());
        assert_eq!(snap.sites(), ["a.example"]);
        let wait: ChromeOp =
            serde_json::from_value(json!({"op":"wait","tab":2,"host":"a.example","until":{"for":"gone","text":"PLEASE WAIT"},"timeout_ms":30000}))
                .unwrap();
        assert_eq!(wait.answer_within_ms(), 38_000, "its own time, and the page's settling after");
        assert!(wait.checked().is_ok());
        let key = ChromeOp::Key { tab: 2, host: "a.example".into(), key: "Enter".into(), target: Some(ChromeTarget::reference("e3")) };
        assert!(key.clone().checked().unwrap().acts() && format!("{key:?}") == "key");
        let typed =
            ChromeOp::Type { tab: 2, host: "a.example".into(), target: ChromeTarget::text("Search", Some("textbox")), text: "private-value".into() };
        assert_eq!(format!("{typed:?}"), "type", "what's typed stays out of logs");
        assert!(typed.checked().is_ok());
        let select = ChromeOp::Select { tab: 2, host: "a.example".into(), target: ChromeTarget::selector("select"), option: " ".into() };
        // Only what reads or waits is asked again by itself.
        let read = ChromeOp::ReadTitle { tab: 2, host: "a.example".into() };
        assert!(snap.repeats_safely() && read.repeats_safely() && ChromeOp::ListTabs {}.repeats_safely());
        assert!(!click.repeats_safely() && !key.repeats_safely() && !select.repeats_safely());
        assert!(select.checked().is_err());
        assert!(!ChromeOp::Navigate { tab: 2, host: "a.example".into(), url: "https://a.example/x".into() }.repeats_safely());
        assert!(!ChromeOp::OpenTab { url: "https://a.example/x".into() }.repeats_safely());
        assert!(serde_json::from_value::<ChromeOp>(json!({"op":"click","tab":2,"host":"a.example","selector":"a"})).is_err(), "a target, now");
    }
}
