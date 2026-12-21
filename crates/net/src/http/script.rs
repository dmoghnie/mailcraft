//! HTTPS requests from approved scripts. Each destination is checked against the blocked domains.
//! Redirects are returned to the script, so following one takes a new, separately checked call.
//! A body that isn't UTF-8 text (a PDF, a picture) comes back as bytes, to be kept as a file the
//! chat holds, as does any the script asked for as a file (up to [`SCRIPT_FILE_MOST`] bytes).

use mailcraft_model::SCRIPT_FILE_MOST;

use super::{Request, Response, Url, exchange};
use crate::{NetError, Result};

pub const MAX_RESPONSE: usize = 2 << 20;

fn refused(reason: &str) -> NetError {
    NetError::Protocol(reason.to_string())
}

fn destination(req: &Request, hosts: &[String]) -> Result<Url> {
    // The generic URL parser may quote its input. A script URL can carry a key in its query.
    let url = Url::parse(&req.url).map_err(|_| refused("invalid script URL"))?;
    if !url.https {
        return Err(refused("script requests require HTTPS"));
    }
    if mailcraft_model::ScriptHttp::host_blocked(&url.host, hosts) {
        return Err(refused("this domain is blocked for scripts"));
    }
    if !matches!(req.method.as_str(), "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS") {
        return Err(refused("unsupported script HTTP method"));
    }
    for (name, value) in &req.headers {
        // Framing, routing and upgrades belong to the transport.
        let reserved = ["host", "content-length", "transfer-encoding", "connection", "upgrade", "trailer", "te", "expect"];
        let token = |c: u8| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c);
        if name.is_empty()
            || !name.bytes().all(token)
            || value.bytes().any(|b| b.is_ascii_control())
            || reserved.iter().any(|key| name.eq_ignore_ascii_case(key))
            || name.to_ascii_lowercase().starts_with("proxy-")
        {
            return Err(refused("invalid script request header"));
        }
    }
    Ok(url)
}

pub(crate) fn perform(
    request: mailcraft_model::ScriptHttp,
    hosts: &[String],
    stop: &crate::stream::stop::Stop,
) -> Result<mailcraft_model::ScriptHttpResponse> {
    let file = request.file;
    let req = Request {
        url: request.url,
        method: request.method,
        headers: request.headers.into_iter().collect(),
        body: request.body.into_bytes(),
        max: if file { SCRIPT_FILE_MOST } else { MAX_RESPONSE },
    };
    let response = send_with(req, hosts, |url| {
        let sock = crate::stream::tcp_public(&url.host, url.port)?;
        stop.watch_socket(&sock)?;
        stop.secured(crate::stream::tls(sock, &url.host)?, crate::stream::IO_TIMEOUT)
    })?;
    Ok(kept(response, file))
}

/// The response as the script gets it: its body as text, or as a file's bytes when it isn't
/// UTF-8 text or the script asked for a file.
fn kept(response: Response, file: bool) -> mailcraft_model::ScriptHttpResponse {
    let headers = response.headers.into_iter().collect();
    match (file, String::from_utf8(response.body)) {
        (false, Ok(body)) => mailcraft_model::ScriptHttpResponse { status: response.status, headers, body, file: None },
        (_, Ok(text)) => {
            mailcraft_model::ScriptHttpResponse { status: response.status, headers, file: Some(text.into_bytes()), ..Default::default() }
        }
        (_, Err(bytes)) => {
            mailcraft_model::ScriptHttpResponse { status: response.status, headers, file: Some(bytes.into_bytes()), ..Default::default() }
        }
    }
}

fn send_with<S: std::io::Read + std::io::Write>(mut req: Request, hosts: &[String], open: impl FnOnce(&Url) -> Result<S>) -> Result<Response> {
    let url = destination(&req, hosts)?;
    req.max = req.max.min(SCRIPT_FILE_MOST);
    let mut stream = open(&url)?;
    exchange(&mut stream, &req, &url).map_err(|e| match e {
        NetError::Protocol(msg) if msg.starts_with("the response is larger than ") => NetError::Protocol(msg),
        _ => refused("could not read an HTTP response from the script host"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_check_blocked_domains_and_subdomains() {
        let hosts = ["api.example".to_string()];
        let valid = Request::get("https://api.example/v1", MAX_RESPONSE);
        assert!(destination(&valid, &hosts).is_err());
        assert!(destination(&valid, &[]).is_ok());
        assert!(destination(&Request::get("https://api.example.evil.example", MAX_RESPONSE), &hosts).is_ok());
        for url in ["http://api.example", "https://a.api.example", "https://deep.a.API.example./", "https://api.example@evil.example"] {
            assert!(destination(&Request::get(url, MAX_RESPONSE), &hosts).is_err());
        }
    }

    #[test]
    fn allowed_name_cannot_override_transport_headers_or_inject_a_method() {
        let hosts = [];
        let request = || Request::get("https://api.example", MAX_RESPONSE);
        for (name, value) in [(" Host", "other"), ("HOST", "other"), ("Content-Length", "3"), ("X-Tag", "a\r\nb"), ("Transfer-Encoding", "chunked")] {
            assert!(destination(&request().header(name, value), &hosts).is_err());
        }
        let mut bad = request();
        bad.method = "GET\r\n".into();
        assert!(destination(&bad, &hosts).is_err());
    }

    #[test]
    fn empty_denylist_still_refuses_loopback() {
        let req = Request::get("https://127.0.0.1", MAX_RESPONSE);
        assert!(
            matches!(send_with(req, &[], |url| super::super::connect(url, true)), Err(NetError::Protocol(reason)) if reason.contains("only addresses on the internet"))
        );
    }

    #[test]
    fn a_redirect_is_returned_and_a_body_above_the_script_limit_is_refused() {
        use crate::http::tests::serve;
        use std::net::TcpStream;

        let (local, server) = serve(vec![
            b"HTTP/1.1 302 Found\r\nLocation: https://other.example/\r\nContent-Length: 0\r\n\r\n".to_vec(),
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", MAX_RESPONSE + 1).into_bytes(),
        ]);
        let send_one = || {
            // A text response's bound, as `perform` sets it.
            send_with(Request::get("https://api.example/test", MAX_RESPONSE), &[], |url| {
                assert_eq!(url.host, "api.example");
                Ok(TcpStream::connect(local.strip_prefix("http://").unwrap())?)
            })
        };
        let redirect = send_one().unwrap();
        assert_eq!(redirect.status, 302);
        assert_eq!(redirect.header("Location"), Some("https://other.example/"));
        assert!(matches!(send_one(), Err(NetError::Protocol(reason)) if reason.contains("larger")));
        assert_eq!(server.join().unwrap().len(), 2);
    }

    /// A PDF (bytes that aren't UTF-8 text) comes back as a file's bytes, never as text; text
    /// asked for as a file does too; a file past its bound is refused.
    #[test]
    fn a_binary_body_comes_back_as_a_file_and_one_past_its_bound_is_refused() {
        use crate::http::tests::serve;
        use std::net::TcpStream;

        let pdf = b"%PDF-1.7\n\xff\xfe\x00binary";
        let mut first = format!("HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Length: {}\r\n\r\n", pdf.len()).into_bytes();
        first.extend_from_slice(pdf);
        let (local, server) = serve(vec![
            first,
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi".to_vec(),
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", SCRIPT_FILE_MOST + 1).into_bytes(),
        ]);
        let send_one = |max| {
            send_with(Request::get("https://files.example/scan.pdf", max), &[], |_| Ok(TcpStream::connect(local.strip_prefix("http://").unwrap())?))
        };
        let got = kept(send_one(MAX_RESPONSE).unwrap(), false);
        assert_eq!(got.file.as_deref(), Some(&pdf[..]));
        assert!(got.body.is_empty());
        let text = kept(send_one(MAX_RESPONSE).unwrap(), true);
        assert_eq!(text.file.as_deref(), Some(&b"hi"[..]));
        assert!(matches!(send_one(SCRIPT_FILE_MOST), Err(NetError::Protocol(reason)) if reason.contains("larger")));
        assert_eq!(server.join().unwrap().len(), 3);
    }
}
