//! Discover the browser WebSocket at the debugging endpoint chosen in AI settings.

mod agent;
mod owned;
mod pacing;
pub mod page;
pub mod proxy;
pub mod readiness;
pub mod run;
use std::net::SocketAddr;
use std::time::Duration;

use serde::Deserialize;

use super::{Request, Url, exchange};
use crate::stream::stop::Stop;
use crate::{NetError, Result};

/// Create a fresh profile directory, private to its owner on Unix.
fn create_profile_dir(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    std::fs::create_dir(path)
}

#[derive(Deserialize)]
struct Version {
    #[serde(rename = "webSocketDebuggerUrl")]
    websocket: String,
}

/// Ask the configured loopback endpoint for its browser socket. A response may not
/// redirect the next connection to another program, even one on the same computer.
fn debugger_url(addr: SocketAddr, timeout: Duration, stop: &Stop) -> Result<String> {
    let request = Request::get(&format!("http://{addr}/json/version"), 16 * 1024);
    let url = Url::parse(&request.url)?;
    let mut stream = std::net::TcpStream::connect_timeout(&addr, timeout)?;
    stop.watch_socket(&stream)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let reply = exchange(&mut stream, &request, &url)?;
    if reply.status != 200 {
        return Err(NetError::Protocol("the local browser did not return its debugging endpoint".into()));
    }
    let invalid = || NetError::Protocol("invalid local browser debugging endpoint".into());
    let version: Version = serde_json::from_slice(&reply.body).map_err(|_| NetError::Protocol(format!("the service at {addr} did not identify itself as a Chromium debugger. Check the browser endpoint in AI settings and choose the port of your debugging browser.")))?;
    let prefix = format!("ws://{addr}/devtools/browser/");
    let id = version.websocket.strip_prefix(&prefix).ok_or_else(invalid)?;
    if id.is_empty() || id.len() > 128 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(invalid());
    }
    Ok(version.websocket)
}

/// Connect to the configured loopback socket using the browser path from discovery.
pub fn connect(endpoint: Option<SocketAddr>, timeout: Duration) -> Result<tungstenite::WebSocket<std::net::TcpStream>> {
    connect_stoppable(endpoint, timeout, &Stop::default())
}

fn connect_stoppable(endpoint: Option<SocketAddr>, timeout: Duration, stop: &Stop) -> Result<tungstenite::WebSocket<std::net::TcpStream>> {
    let addr = endpoint
        .filter(|a| a.ip().is_loopback() && a.port() != 0)
        .ok_or_else(|| NetError::Protocol("enable a local browser endpoint in AI settings".into()))?;
    let start = std::time::Instant::now();
    let remaining =
        || timeout.checked_sub(start.elapsed()).filter(|t| !t.is_zero()).ok_or_else(|| NetError::Protocol("browser connection timed out".into()));
    let url = debugger_url(addr, remaining()?, stop)?;
    let stream = std::net::TcpStream::connect_timeout(&addr, remaining()?)?;
    stop.watch_socket(&stream)?;
    stream.set_read_timeout(Some(remaining()?))?;
    stream.set_write_timeout(Some(remaining()?))?;
    let config = tungstenite::protocol::WebSocketConfig::default()
        .max_frame_size(Some(super::script::MAX_RESPONSE))
        .max_message_size(Some(super::script::MAX_RESPONSE));
    let (socket, _) = tungstenite::client::client_with_config(url.as_str(), stream, Some(config))
        .map_err(|_| NetError::Protocol("the local browser refused the debugging connection".into()))?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn discovery_accepts_only_the_configured_socket() {
        let wait = Duration::from_secs(3);
        assert!(connect(None, wait).is_err());
        assert!(connect(Some("192.0.2.1:9222".parse().unwrap()), wait).is_err());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let good = format!("ws://{addr}/devtools/browser/abc-123");
        let other = format!("ws://127.0.0.1:{}/devtools/browser/fake", if addr.port() == 9222 { 9223 } else { 9222 });
        let bodies = [good.clone(), other, format!("{good}?secret=hidden")];
        let server = std::thread::spawn(move || {
            for url in bodies {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(wait)).unwrap();
                let mut request = BufReader::new(&stream).lines().map_while(std::result::Result::ok);
                assert_eq!(request.next().as_deref(), Some("GET /json/version HTTP/1.1"));
                for line in request {
                    if line.is_empty() {
                        break;
                    }
                }
                let body = serde_json::json!({"webSocketDebuggerUrl":url}).to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        assert_eq!(debugger_url(addr, wait, &Stop::default()).unwrap(), good);
        assert!(debugger_url(addr, wait, &Stop::default()).is_err());
        assert!(!debugger_url(addr, wait, &Stop::default()).unwrap_err().to_string().contains("hidden"));
        server.join().unwrap();
    }
    #[test]
    fn occupied_endpoint_reports_the_address_without_the_response_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let timeout = Duration::from_secs(3);
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(timeout)).unwrap();
            for line in BufReader::new(&socket).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nprivate").unwrap();
        });
        let error = debugger_url(addr, timeout, &Stop::default()).unwrap_err().to_string();
        assert!(error.contains(&addr.to_string()) && error.contains("AI settings"));
        assert!(!error.contains("private"));
        server.join().unwrap();
    }

    #[test]
    fn discovery_never_follows_an_http_redirect() {
        let destination = TcpListener::bind("127.0.0.1:0").unwrap();
        destination.set_nonblocking(true).unwrap();
        let target = destination.local_addr().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let configured = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            for line in BufReader::new(&stream).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            write!(stream, "HTTP/1.1 302 Found\r\nLocation: http://{target}/json/version\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let err = debugger_url(configured, Duration::from_millis(500), &Stop::default()).unwrap_err();
        assert!(err.to_string().contains("did not return its debugging endpoint"));
        server.join().unwrap();
        assert_eq!(destination.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    }

    #[test]
    fn connects_to_the_browser_returned_by_discovery() {
        use tungstenite::Message;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            for line in BufReader::new(&stream).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let body = serde_json::json!({"webSocketDebuggerUrl":format!("ws://{addr}/devtools/browser/fixture")}).to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            drop(stream);
            let (client, _) = listener.accept().unwrap();
            client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut socket = tungstenite::accept(client).unwrap();
            assert_eq!(socket.read().unwrap().to_text().unwrap(), r#"{"id":1,"method":"Browser.getVersion"}"#);
            socket.send(Message::text(r#"{"id":1,"result":{"product":"fixture"}}"#)).unwrap();
        });
        let mut socket = connect(Some(addr), Duration::from_secs(3)).unwrap();
        socket.send(Message::text(r#"{"id":1,"method":"Browser.getVersion"}"#)).unwrap();
        assert_eq!(socket.read().unwrap().to_text().unwrap(), r#"{"id":1,"result":{"product":"fixture"}}"#);
        server.join().unwrap();
    }
}
