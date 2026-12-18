//! The web for MailCraft's AI (owner decision 11): a search through the provider the person
//! picked, its key in the keychain under a name of the provider's own, and a page fetched by its
//! link from the public internet. The engine decides whether a chat may; `net` sends it and reads
//! what comes back as hostile. A query or a link can carry mail, so neither is shown by `Debug`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The most results a search gives back, and the most characters kept of each one's title,
/// link and text.
pub const WEB_HITS_MOST: usize = 20;
pub const WEB_HIT_CHARS: usize = 1000;
/// The longest query sent, in characters.
pub const WEB_QUERY_CHARS: usize = 400;
/// The largest page read, in bytes, and the most characters kept of its text.
pub const WEB_PAGE_BYTES: usize = 5 << 20;
pub const WEB_PAGE_CHARS: usize = 400_000;
/// The most links kept of a page, and the longest one.
pub const WEB_LINKS_MOST: usize = 100;
pub const WEB_LINK_CHARS: usize = 2000;

/// The search provider the person picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebProvider {
    Brave,
    Tavily,
}

impl WebProvider {
    pub const ALL: [WebProvider; 2] = [WebProvider::Brave, WebProvider::Tavily];

    pub fn code(self) -> &'static str {
        match self {
            WebProvider::Brave => "brave",
            WebProvider::Tavily => "tavily",
        }
    }

    pub fn from_code(code: &str) -> Option<WebProvider> {
        WebProvider::ALL.into_iter().find(|p| p.code() == code)
    }

    /// Its name, as the provider writes it.
    pub fn label(self) -> &'static str {
        match self {
            WebProvider::Brave => "Brave Search",
            WebProvider::Tavily => "Tavily",
        }
    }

    /// The name its key is kept under in the keychain: fixed by the provider, so a search can
    /// never send a model's key, or another provider's, to it.
    pub fn key_name(self) -> &'static str {
        match self {
            WebProvider::Brave => "web-brave",
            WebProvider::Tavily => "web-tavily",
        }
    }

    /// The server its searches go to (for the AI record).
    pub fn host(self) -> &'static str {
        match self {
            WebProvider::Brave => "api.search.brave.com",
            WebProvider::Tavily => "api.tavily.com",
        }
    }
}

/// A search: what is looked for, and how many results are wanted (1 to [`WEB_HITS_MOST`]).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSearch {
    pub provider: WebProvider,
    pub query: String,
    pub count: u8,
}

impl fmt::Debug for WebSearch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSearch")
            .field("provider", &self.provider)
            .field("count", &self.count)
            .field("query_chars", &self.query.chars().count())
            .finish()
    }
}

/// A page to fetch by its link, and the domains the person blocked (each with its subdomains).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebFetch {
    pub url: String,
    pub blocked: Vec<String>,
}

impl fmt::Debug for WebFetch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebFetch").field("url_chars", &self.url.chars().count()).field("blocked", &self.blocked.len()).finish()
    }
}

/// One result of a search.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

/// What a page was read as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebPageKind {
    #[default]
    Html,
    Text,
    Pdf,
}

/// A page fetched: the link it was read from in the end (after its redirects), its text, the
/// links in it, how many bytes came, and whether its text was cut at [`WEB_PAGE_CHARS`].
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPage {
    pub url: String,
    pub kind: WebPageKind,
    pub text: String,
    pub links: Vec<String>,
    pub bytes: u64,
    pub cut: bool,
}

impl fmt::Debug for WebPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebPage")
            .field("kind", &self.kind)
            .field("bytes", &self.bytes)
            .field("chars", &self.text.chars().count())
            .field("links", &self.links.len())
            .field("cut", &self.cut)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_and_a_link_never_show_in_debug() {
        let search = WebSearch { provider: WebProvider::Brave, query: "invoice 4471 for anna".into(), count: 5 };
        let fetch = WebFetch { url: "https://example.org/?q=invoice+4471".into(), blocked: Vec::new() };
        let page = WebPage { url: "https://example.org/".into(), text: "invoice 4471".into(), ..WebPage::default() };
        for shown in [format!("{search:?}"), format!("{fetch:?}"), format!("{page:?}")] {
            assert!(!shown.contains("4471") && !shown.contains("example.org"), "{shown}");
        }
    }

    #[test]
    fn each_provider_has_its_own_key_name_and_code() {
        for p in WebProvider::ALL {
            assert_eq!(WebProvider::from_code(p.code()), Some(p));
            assert!(p.key_name().starts_with("web-"));
        }
        assert_ne!(WebProvider::Brave.key_name(), WebProvider::Tavily.key_name());
        assert_eq!(WebProvider::from_code("bing"), None);
    }
}
