//! A kept script's HTTPS exchange: what it asks and what comes back. URLs, headers and bodies
//! can hold credentials, so neither type's `Debug` shows them.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The most a script's response kept as a file may be, in bytes (`file: true`); a text one is
/// at most the network layer's own bound for script responses.
pub const SCRIPT_FILE_MOST: usize = 10 << 20;

/// A script's HTTP exchange. URLs, headers and bodies can hold credentials.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptHttp {
    pub url: String,
    pub method: String,
    pub headers: std::collections::BTreeMap<String, String>,
    pub body: String,
    pub timeout_ms: u64,
    /// The body comes back as a file the chat holds, whatever it is (up to [`SCRIPT_FILE_MOST`]
    /// bytes). One that isn't UTF-8 text always does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub file: bool,
    /// The secrets whose placeholders ([`ScriptSecret::placeholder`]) its headers and body hold:
    /// the network layer puts each one's value in its place, read from the keychain, and only
    /// for a request to one of its hosts. The engine never holds a value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<ScriptSecret>,
}

/// A secret the person kept for scripts (AI settings): its name, the keychain entry its value
/// is kept under, and the HTTPS hosts it may be sent to. Never its value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptSecret {
    pub name: String,
    pub key: String,
    pub hosts: Vec<String>,
}

/// What opens and closes a secret's placeholder: characters a header or a body rarely holds.
const SECRET_OPEN: &str = "\u{27e6}secret:";
const SECRET_CLOSE: char = '\u{27e7}';
/// The longest name a placeholder's read with.
const SECRET_NAME_MOST: usize = 40;

impl ScriptSecret {
    /// What a script holds in place of the secret named `name` (`secret("name")` gives it):
    /// never its value.
    pub fn placeholder(name: &str) -> String {
        format!("{SECRET_OPEN}{name}{SECRET_CLOSE}")
    }

    /// Whether `text` holds a placeholder's opening, well formed or not.
    pub fn held_in(text: &str) -> bool {
        text.contains(SECRET_OPEN)
    }

    /// The names of the placeholders `text` holds, in order, each with where its placeholder is.
    pub fn names_in(text: &str) -> Vec<(std::ops::Range<usize>, &str)> {
        let mut found = Vec::new();
        let mut from = 0;
        while let Some(at) = text.get(from..).and_then(|rest| rest.find(SECRET_OPEN)) {
            let start = from.saturating_add(at);
            let name_at = start.saturating_add(SECRET_OPEN.len());
            let Some(rest) = text.get(name_at..) else { break };
            let name: &str = rest.split(SECRET_CLOSE).next().unwrap_or_default();
            let ok = !name.is_empty()
                && name.len() <= SECRET_NAME_MOST
                && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                && rest.get(name.len()..).is_some_and(|r| r.starts_with(SECRET_CLOSE));
            if ok {
                let end = name_at.saturating_add(name.len()).saturating_add(SECRET_CLOSE.len_utf8());
                found.push((start..end, name));
                from = end;
            } else {
                from = name_at;
            }
        }
        found
    }
}

impl ScriptHttp {
    /// Extract only the host for destination checks and metadata-only audit records.
    pub fn https_host(url: &str) -> Option<&str> {
        let (scheme, rest) = url.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        let authority = rest.split(['/', '?', '#']).next()?;
        let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
            let (host, port) = v6.split_once(']')?;
            host.parse::<std::net::Ipv6Addr>().ok()?;
            (host, port)
        } else {
            let end = authority.find(':').unwrap_or(authority.len());
            let (host, port) = authority.split_at(end);
            if host.is_empty() || host.len() > 253 || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) {
                return None;
            }
            (host, port)
        };
        if !port.is_empty() && port.strip_prefix(':')?.parse::<u16>().ok()? == 0 {
            return None;
        }
        Some(host)
    }

    /// A domain entry covers the domain and every subdomain.
    pub fn host_blocked(host: &str, blocked: &[String]) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        if let Ok(ip) = host.parse::<std::net::IpAddr>() {
            return blocked.iter().any(|entry| entry.parse::<std::net::IpAddr>().is_ok_and(|other| other.to_canonical() == ip.to_canonical()));
        }
        blocked.iter().any(|entry| host == *entry || host.strip_suffix(entry.as_str()).is_some_and(|prefix| prefix.ends_with('.')))
    }
}

impl fmt::Debug for ScriptHttp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScriptHttp").field("body_bytes", &self.body.len()).finish_non_exhaustive()
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptHttpResponse {
    pub status: u16,
    pub headers: std::collections::BTreeMap<String, String>,
    pub body: String,
    /// The body's bytes, to be kept as a file the chat holds (`body` is then empty): one that
    /// isn't UTF-8 text, or any the script asked for as a file. Never given to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<Vec<u8>>,
}

impl fmt::Debug for ScriptHttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScriptHttpResponse")
            .field("status", &self.status)
            .field("body_bytes", &self.body.len())
            .field("file_bytes", &self.file.as_ref().map(Vec::len))
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_found_by_name_and_damaged_ones_are_skipped() {
        let text =
            format!("Bearer {} and {}x and \u{27e6}secret:Bad\u{27e7}", ScriptSecret::placeholder("postscan"), ScriptSecret::placeholder("a_2"));
        let names: Vec<&str> = ScriptSecret::names_in(&text).into_iter().map(|(_, n)| n).collect();
        assert_eq!(names, ["postscan", "a_2"]);
        let (at, _) = &ScriptSecret::names_in(&text)[0];
        assert_eq!(&text[at.clone()], ScriptSecret::placeholder("postscan"));
        assert!(ScriptSecret::held_in(&text));
        assert!(!ScriptSecret::held_in("secret(\"postscan\")"));
    }
}
