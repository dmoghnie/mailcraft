//! A kept script's HTTPS exchange: what it asks and what comes back. URLs, headers and bodies
//! can hold credentials, so neither type's `Debug` shows them.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A script's HTTP exchange. URLs, headers and bodies can hold credentials.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptHttp {
    pub url: String,
    pub method: String,
    pub headers: std::collections::BTreeMap<String, String>,
    pub body: String,
    pub timeout_ms: u64,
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

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptHttpResponse {
    pub status: u16,
    pub headers: std::collections::BTreeMap<String, String>,
    pub body: String,
}

impl fmt::Debug for ScriptHttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScriptHttpResponse").field("status", &self.status).field("body_bytes", &self.body.len()).finish_non_exhaustive()
    }
}
