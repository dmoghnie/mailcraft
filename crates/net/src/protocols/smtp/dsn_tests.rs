//! Delivery reports asked for as a message goes (RFC 3461), against scripted servers that
//! offer DSN and that don't.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use super::*;

/// A server whose `EHLO` names `offers` (with `AUTH PLAIN`), and which refuses a `MAIL` or
/// `RCPT` with a parameter it doesn't offer (`NOTIFY`, `RET`, `ENVID`, `ORCPT` without DSN), as
/// RFC 5321 §4.1.1.11 lets it; each line it was sent is kept.
fn server(offers: &'static str) -> (u16, Arc<Mutex<Vec<String>>>) {
    let socket = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = socket.local_addr().unwrap().port();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&lines);
    std::thread::spawn(move || {
        let Ok((sock, _)) = socket.accept() else { return };
        let mut out = sock.try_clone().unwrap();
        let _ = out.write_all(b"220 scripted.test ready\r\n");
        let mut in_data = false;
        let dsn = offers.split_whitespace().any(|o| o == "DSN");
        for line in BufReader::new(sock).lines().map_while(std::result::Result::ok) {
            kept.lock().unwrap().push(line.clone());
            let unoffered = ["NOTIFY=", "RET=", "ENVID=", "ORCPT="].iter().any(|p| line.contains(p)) && !dsn;
            let answer = if in_data {
                in_data = line != ".";
                if in_data { String::new() } else { "250 2.0.0 queued\r\n".into() }
            } else if line.starts_with("EHLO") {
                let mut said = String::from("250-scripted.test\r\n");
                for o in offers.split_whitespace() {
                    said.push_str(&format!("250-{o}\r\n"));
                }
                said + "250 AUTH PLAIN\r\n"
            } else if line.starts_with("AUTH") {
                "235 2.7.0 welcome\r\n".into()
            } else if unoffered {
                "555 5.5.4 unsupported parameter\r\n".into()
            } else if line == "DATA" {
                in_data = true;
                "354 go on\r\n".into()
            } else if line == "QUIT" {
                let _ = out.write_all(b"221 2.0.0 bye\r\n");
                break;
            } else {
                "250 2.0.0 fine\r\n".into()
            };
            let _ = out.write_all(answer.as_bytes());
        }
    });
    (port, lines)
}

/// A message from Riley to `to` through the server on `port`, asking for reports as `dsn` says.
fn send_asking(port: u16, to: &[&str], dsn: Option<&DsnAsk>) -> Result<bool> {
    let server = ServerConfig { security: Security::None, port, host: "127.0.0.1".into() };
    let sign_in = SignIn { user: "riley@studio.example", password: "pw", oauth: false, method: SignInMethod::Automatic };
    let to: Vec<String> = to.iter().map(|t| t.to_string()).collect();
    send_trusting(&server, sign_in, "riley@studio.example", &to, b"Subject: s\r\n\r\nhi\r\n", Trusted::default(), dsn)
}

fn commands(lines: &Arc<Mutex<Vec<String>>>, verb: &str) -> Vec<String> {
    lines.lock().unwrap().iter().filter(|l| l.starts_with(verb)).cloned().collect()
}

fn ask() -> DsnAsk {
    DsnAsk { envid: "mc.l0a1b2c3d4e.1".into(), success: true, ret_headers: true }
}

/// A server that offers DSN is asked for every report, the envelope id given and each
/// recipient's address as it was sent to; the send says they were asked for.
#[test]
fn a_server_offering_dsn_is_asked_for_reports() {
    let (port, lines) = server("DSN 8BITMIME");
    assert!(send_asking(port, &["ana@example.org", "lee+work@example.org"], Some(&ask())).unwrap());
    assert_eq!(commands(&lines, "MAIL"), ["MAIL FROM:<riley@studio.example> RET=HDRS ENVID=mc.l0a1b2c3d4e.1"]);
    assert_eq!(
        commands(&lines, "RCPT"),
        [
            "RCPT TO:<ana@example.org> NOTIFY=SUCCESS,FAILURE,DELAY ORCPT=rfc822;ana@example.org",
            "RCPT TO:<lee+work@example.org> NOTIFY=SUCCESS,FAILURE,DELAY ORCPT=rfc822;lee+2Bwork@example.org",
        ]
    );
}

/// A server that doesn't offer DSN (which would refuse the message with the parameters) is
/// asked for nothing, and the message goes; the send says no reports were asked for.
#[test]
fn a_server_without_dsn_gets_the_message_and_no_parameters() {
    let (port, lines) = server("8BITMIME");
    assert!(!send_asking(port, &["ana@example.org"], Some(&ask())).unwrap());
    assert_eq!(commands(&lines, "MAIL"), ["MAIL FROM:<riley@studio.example>"]);
    assert_eq!(commands(&lines, "RCPT"), ["RCPT TO:<ana@example.org>"]);
    assert!(lines.lock().unwrap().iter().any(|l| l == "."), "the message went");
}

/// Reports not asked for: none asked of a server that offers them (an ordinary send).
#[test]
fn reports_not_asked_for_are_not_asked_of_the_server() {
    let (port, lines) = server("DSN");
    assert!(!send_asking(port, &["ana@example.org"], None).unwrap());
    assert_eq!(commands(&lines, "MAIL"), ["MAIL FROM:<riley@studio.example>"]);
    assert_eq!(commands(&lines, "RCPT"), ["RCPT TO:<ana@example.org>"]);
}

/// Failures and delays alone, the return left to the server and no envelope id; an address
/// outside ASCII goes without its `ORCPT`, beside SMTPUTF8.
#[test]
fn failures_only_and_an_address_outside_ascii() {
    let (port, lines) = server("DSN SMTPUTF8");
    assert!(send_asking(port, &["jürgen@example.org", "ana@example.org"], Some(&DsnAsk::default())).unwrap());
    assert_eq!(commands(&lines, "MAIL"), ["MAIL FROM:<riley@studio.example> SMTPUTF8"]);
    assert_eq!(
        commands(&lines, "RCPT"),
        ["RCPT TO:<jürgen@example.org> NOTIFY=FAILURE,DELAY", "RCPT TO:<ana@example.org> NOTIFY=FAILURE,DELAY ORCPT=rfc822;ana@example.org"]
    );
}
