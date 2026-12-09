//! Whether each local browser could be used, found without starting one: agent-browser looked
//! for where a run looks for it, the packaged CEF looked for beside MailCraft, a debugging
//! endpoint asked for its version.

use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use mailcraft_model::job::{BrowserReadiness, BrowserTarget};

use crate::stream::stop::Stop;

/// How long an endpoint has to answer: a browser on this computer answers at once.
const ANSWER_WITHIN: Duration = Duration::from_secs(2);
/// At most this many targets are checked at once; the rest are left out.
pub const CHECKED_MOST: usize = 8;

/// Each of `targets` that is a local browser, with whether it's ready, handed to `each` as it's
/// found. A Chrome tab and an MCP server's tools aren't local browsers and are left out. Once
/// `stop` is stopped, the endpoint being asked is let go and nothing more is looked at.
pub fn check_each(targets: &[BrowserTarget], stop: &Stop, mut each: impl FnMut(BrowserTarget, BrowserReadiness)) {
    for target in targets.iter().take(CHECKED_MOST) {
        if stop.stopped() {
            return;
        }
        let state = match target {
            BrowserTarget::Cef => installed(std::env::current_exe().ok().and_then(|exe| super::owned::helper(&exe).ok()).as_deref()),
            BrowserTarget::AgentBrowser => agent_browser(&super::agent::places().unwrap_or_default()),
            BrowserTarget::Endpoint(address) => endpoint(*address, ANSWER_WITHIN, stop),
            BrowserTarget::ChromeTab | BrowserTarget::Mcp(_) => continue,
        };
        each(target.clone(), state);
    }
}

/// Ready when the program at `path` is there.
fn installed(path: Option<&Path>) -> BrowserReadiness {
    if path.is_some_and(Path::is_file) { BrowserReadiness::Ready } else { BrowserReadiness::NotInstalled }
}

/// Ready when agent-browser is at one of `places`, as a run looks for it.
fn agent_browser(places: &[PathBuf]) -> BrowserReadiness {
    installed(super::agent::find(places).as_deref())
}

/// What answers at `address`: nothing, a browser's debugging endpoint, or something else. Only
/// a loopback address is asked, as a run connects to no other. Stopped, the asking ends at once.
fn endpoint(address: SocketAddr, within: Duration, stop: &Stop) -> BrowserReadiness {
    if !address.ip().is_loopback() || address.port() == 0 {
        return BrowserReadiness::NotAnswering;
    }
    match TcpStream::connect_timeout(&address, within) {
        Err(_) => BrowserReadiness::NotAnswering,
        Ok(stream) => {
            drop(stream);
            match super::debugger_url(address, within, stop) {
                Ok(_) => BrowserReadiness::Ready,
                Err(_) => BrowserReadiness::NotABrowser,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// A listener that answers one request with `reply`, given its own address.
    fn answering(reply: impl FnOnce(SocketAddr) -> String + Send + 'static) -> (SocketAddr, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            // The check connects once to see something is there, then asks.
            let (first, _) = listener.accept().unwrap();
            drop(first);
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            for line in BufReader::new(&stream).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            stream.write_all(reply(address).as_bytes()).unwrap();
        });
        (address, server)
    }

    #[test]
    fn an_endpoint_is_ready_only_when_a_browser_debugger_answers() {
        let (address, server) = answering(|address| {
            let body = serde_json::json!({"webSocketDebuggerUrl": format!("ws://{address}/devtools/browser/abc-123")}).to_string();
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
        });
        assert_eq!(endpoint(address, Duration::from_secs(3), &Stop::default()), BrowserReadiness::Ready);
        server.join().unwrap();

        let (address, server) = answering(|_| "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nprivate".into());
        assert_eq!(endpoint(address, Duration::from_secs(3), &Stop::default()), BrowserReadiness::NotABrowser);
        server.join().unwrap();

        // A port nothing listens on any more.
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert_eq!(endpoint(closed, Duration::from_secs(3), &Stop::default()), BrowserReadiness::NotAnswering);
        // An address off this computer is never asked.
        assert_eq!(endpoint("192.0.2.1:9222".parse().unwrap(), Duration::from_secs(3), &Stop::default()), BrowserReadiness::NotAnswering);
    }

    #[test]
    fn a_program_is_ready_only_where_a_run_looks_for_it() {
        let dir = std::env::temp_dir().join(format!("mailcraft-readiness-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cli = dir.join("agent-browser");
        let places = vec![dir.join("missing"), cli.clone()];
        assert_eq!(agent_browser(&places), BrowserReadiness::NotInstalled);
        std::fs::write(&cli, b"").unwrap();
        assert_eq!(agent_browser(&places), BrowserReadiness::Ready);
        // A folder of that name isn't the program.
        assert_eq!(installed(Some(&dir)), BrowserReadiness::NotInstalled);
        assert_eq!(installed(None), BrowserReadiness::NotInstalled);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_local_browsers_are_checked() {
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let targets = [BrowserTarget::ChromeTab, BrowserTarget::Mcp("pages".into()), BrowserTarget::Endpoint(closed), BrowserTarget::Cef];
        let mut found = Vec::new();
        check_each(&targets, &Stop::default(), |target, state| found.push((target, state)));
        assert_eq!(found.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>(), [BrowserTarget::Endpoint(closed), BrowserTarget::Cef]);
        assert_eq!(found[0].1, BrowserReadiness::NotAnswering);
        // The test program has no CEF beside it.
        assert_eq!(found[1].1, BrowserReadiness::NotInstalled);
    }
}
