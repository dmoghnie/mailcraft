//! What an action in a page acts on, and what a wait waits for (owner decision, 2026-12-21: the
//! page map, acting by its refs, by an element's text and role or by a CSS selector, and
//! waiting, all through the extension's `scripting` access, never Chrome's debugger).

use std::fmt;

use serde::{Deserialize, Serialize};

use super::CHROME_SELECTOR_MOST;

/// The longest text an element is found by, waited for, or a select's option named by, in bytes.
pub const CHROME_FIND_TEXT_MOST: usize = 512;
/// The longest text typed at once, in bytes.
pub const CHROME_TYPE_MOST: usize = 16 * 1024;
/// The longest a wait may last, in milliseconds.
pub const CHROME_WAIT_MOST_MS: u32 = 30_000;
/// The most items a page map may list.
pub const CHROME_MAP_ITEMS_MOST: u16 = 500;
/// The keys a page is sent.
pub const CHROME_KEYS: [&str; 7] = ["Enter", "Escape", "Tab", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"];

/// An element of the page: a ref from its map (`e12`), the one whose name is `text` (of role
/// `role`, when said), or the one a CSS selector matches. Exactly one of them.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChromeTarget {
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
}

/// Whether `r` is a ref a page map gives: `e` and a number.
pub fn chrome_ref_ok(r: &str) -> bool {
    r.len() <= 8 && r.strip_prefix('e').is_some_and(|n| !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `text` is text to find an element by: one line, not blank, not too long.
fn find_text_ok(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= CHROME_FIND_TEXT_MOST && !text.chars().any(char::is_control)
}

fn selector_ok(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= CHROME_SELECTOR_MOST
}

impl ChromeTarget {
    pub fn reference(r: &str) -> Self {
        ChromeTarget { reference: Some(r.into()), ..Self::default() }
    }

    pub fn selector(s: &str) -> Self {
        ChromeTarget { selector: Some(s.into()), ..Self::default() }
    }

    pub fn text(text: &str, role: Option<&str>) -> Self {
        ChromeTarget { text: Some(text.into()), role: role.map(Into::into), ..Self::default() }
    }

    /// Whether it names one way to find an element, each in bounds: a role only with text.
    pub fn ok(&self) -> bool {
        let role_ok = |r: &str| !r.is_empty() && r.len() <= 32 && r.bytes().all(|b| b.is_ascii_lowercase());
        match (&self.reference, &self.text, &self.selector) {
            (Some(r), None, None) => chrome_ref_ok(r) && self.role.is_none(),
            (None, Some(t), None) => find_text_ok(t) && self.role.as_deref().is_none_or(role_ok),
            (None, None, Some(s)) => selector_ok(s) && self.role.is_none(),
            _ => false,
        }
    }

    /// Whether it's a ref or a selector, as a wait or a map's part takes.
    pub fn placed(&self) -> bool {
        self.ok() && self.text.is_none()
    }
}

/// Debug says only how the element is found: its text or selector may quote the page.
impl fmt::Debug for ChromeTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let by = if self.reference.is_some() {
            "ref"
        } else if self.text.is_some() {
            "text"
        } else {
            "selector"
        };
        write!(f, "ChromeTarget({by})")
    }
}

/// Which items a page map lists: what a person can act on, or that and the page's headings and
/// text, for reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChromeMapMode {
    #[default]
    Interactive,
    Text,
}

impl ChromeMapMode {
    pub fn is_default(&self) -> bool {
        *self == Self::Interactive
    }
}

/// What a wait waits for.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "for", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChromeWait {
    /// Visible text containing `text`.
    Text { text: String },
    /// No visible text containing `text` any more ("PLEASE WAIT…" gone).
    Gone { text: String },
    /// A visible element at a ref or matching a selector.
    Element { target: ChromeTarget },
    /// The tab's address other than it was after the last action.
    UrlChanges {},
    /// The tab's address containing `text`.
    UrlContains { text: String },
    /// The page finished loading.
    Load {},
}

impl fmt::Debug for ChromeWait {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self {
            Self::Text { .. } => "text",
            Self::Gone { .. } => "gone",
            Self::Element { .. } => "element",
            Self::UrlChanges {} => "url_changes",
            Self::UrlContains { .. } => "url_contains",
            Self::Load {} => "load",
        };
        write!(f, "ChromeWait({what})")
    }
}

impl ChromeWait {
    pub fn ok(&self) -> bool {
        match self {
            Self::Text { text } | Self::Gone { text } | Self::UrlContains { text } => find_text_ok(text),
            Self::Element { target } => target.placed(),
            Self::UrlChanges {} | Self::Load {} => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_target_names_one_way_to_find_an_element() {
        assert!(ChromeTarget::reference("e12").ok());
        assert!(ChromeTarget::text("Archive", Some("button")).ok());
        assert!(ChromeTarget::text("Archive", None).ok());
        assert!(ChromeTarget::selector("div.row").ok());
        for bad in [
            ChromeTarget::default(),
            ChromeTarget::reference("e0"),
            ChromeTarget::reference("e012"),
            ChromeTarget::reference("12"),
            ChromeTarget::reference("e123456789"),
            ChromeTarget::text(" ", None),
            ChromeTarget::text("a\nb", None),
            ChromeTarget::text(&"a".repeat(CHROME_FIND_TEXT_MOST + 1), None),
            ChromeTarget::text("Archive", Some("Button")),
            ChromeTarget { role: Some("button".into()), ..ChromeTarget::selector("a") },
            ChromeTarget { selector: Some("a".into()), ..ChromeTarget::reference("e1") },
        ] {
            assert!(!bad.ok());
        }
        assert!(!ChromeTarget::text("Archive", None).placed() && ChromeTarget::reference("e1").placed());
        let parsed: ChromeTarget = serde_json::from_value(json!({"ref": "e3"})).unwrap();
        assert_eq!(parsed, ChromeTarget::reference("e3"));
        assert_eq!(serde_json::to_value(ChromeTarget::text("Go", Some("link"))).unwrap(), json!({"text": "Go", "role": "link"}));
        assert!(serde_json::from_value::<ChromeTarget>(json!({"ref": "e3", "xpath": "//a"})).is_err());
    }

    #[test]
    fn a_wait_is_for_one_thing_in_bounds() {
        let gone: ChromeWait = serde_json::from_value(json!({"for": "gone", "text": "PLEASE WAIT"})).unwrap();
        assert!(gone.ok());
        assert!(ChromeWait::UrlChanges {}.ok() && ChromeWait::Load {}.ok());
        assert!(!ChromeWait::Element { target: ChromeTarget::text("Next", None) }.ok(), "an element by ref or selector");
        assert!(!ChromeWait::Text { text: String::new() }.ok());
        assert!(serde_json::from_value::<ChromeWait>(json!({"for": "script", "text": "x"})).is_err());
    }
}
