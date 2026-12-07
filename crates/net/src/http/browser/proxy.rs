//! Check the destination supplied by Chromium in a proxy CONNECT request.
mod listener;
use crate::{NetError, Result};
pub use listener::Proxy;
use std::net::{IpAddr, TcpStream};

fn refused() -> NetError {
    NetError::Protocol("browser proxy destination refused".into())
}

/// Parse authority-form only. The request line, which can include secrets, stays out of errors.
fn destination<'a>(line: &'a str, blocked: &mailcraft_model::job::BrowserNetworkPolicy) -> Result<(&'a str, u16)> {
    if line.len() > 1024 {
        return Err(refused());
    }
    let authority = line.strip_prefix("CONNECT ").and_then(|s| s.strip_suffix(" HTTP/1.1")).ok_or_else(refused)?;
    let (host, port) = authority.rsplit_once(':').ok_or_else(refused)?;
    let port = port.parse::<u16>().ok().filter(|p| *p != 0).ok_or_else(refused)?;
    let host = if let Some(v6) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        v6.parse::<std::net::Ipv6Addr>().map_err(|_| refused())?;
        v6
    } else {
        let host = host.strip_suffix('.').unwrap_or(host);
        if host.len() > 253
            || !host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(refused());
        }
        host
    };
    if blocked.denies(host) || host.parse::<IpAddr>().is_ok_and(|ip| !crate::stream::is_public(ip)) {
        return Err(refused());
    }
    Ok((host, port))
}

/// DNS names are checked against the public-address policy on the actual socket connection.
pub fn connect(line: &str, blocked: &[String]) -> Result<TcpStream> {
    connect_with_policy(line, &blocked.to_vec().into())
}
fn connect_with_policy(line: &str, blocked: &mailcraft_model::job::BrowserNetworkPolicy) -> Result<TcpStream> {
    let (host, port) = destination(line, blocked)?;
    crate::stream::tcp_public(host, port).map_err(|_| refused())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_hosts_are_checked_for_each_tunnel_alongside_global_denials() {
        let p = mailcraft_model::job::BrowserNetworkPolicy {
            allowed: Some(vec!["assets.example".into(), "blocked.example".into()]),
            blocked: vec!["blocked.example".into()],
        };
        assert!(destination("CONNECT assets.example:443 HTTP/1.1", &p).is_ok());
        for h in ["elsewhere.example", "evil.assets.example", "blocked.example", "assets.example.invalid"] {
            assert!(destination(&format!("CONNECT {h}:443 HTTP/1.1"), &p).is_err());
        }
    }
    #[test]
    fn checks_authority_and_domain_boundaries_before_connecting() {
        let blocked = vec!["example.com".to_owned()].into();
        for host in [
            "example.com:443",
            "cdn.Example.com.:443",
            "127.0.0.1:443",
            "[::ffff:127.0.0.1]:443",
            "[::1]:443",
            "host.example:0",
            "user@host.example:443",
            "host.example/private:443",
            "broken..name:443",
        ] {
            assert!(destination(&format!("CONNECT {host} HTTP/1.1"), &blocked).is_err());
        }
        assert_eq!(destination("CONNECT notexample.com:8443 HTTP/1.1", &blocked).unwrap(), ("notexample.com", 8443));
        assert!(connect("CONNECT localhost:443 HTTP/1.1", &[]).is_err());
        assert!(destination("GET http://example.net/private HTTP/1.1", &Default::default()).is_err());
    }
}
