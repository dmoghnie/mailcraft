//! Which of several mail servers answer: account setup's last guess, when nothing is published
//! for an address's domain ([`crate::autoconfig`] names the servers). Only a server that answers
//! as IMAP or SMTP over TLS or STARTTLS, with a certificate an authority vouches for for its
//! name, counts: nothing is signed in to, and nothing is said but hello and goodbye.
//!
//! The names asked often lead to one machine (`imap.`, `mail.`, `smtp.` and the domain itself),
//! and it's asked as a mail client would ([`machines`]): [`PER_SERVER`] connections at a time,
//! best first, each ended with `LOGOUT` or `QUIT` once it was greeted, and one silent for
//! [`PROBE_TRY`] given up for the next server. A dozen at once to four ports, dropped after the
//! hello, is what a server watching for port scans bans an address for (Stalwart's
//! `portScanning`), after which it closes every connection unanswered.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[cfg(test)]
use mailcraft_model::Security;
use mailcraft_model::ServerConfig;

use crate::NetError;
use crate::stream::Trusted;

mod machines;

/// How long the servers asked have, together, to answer.
pub const PROBE_WAIT: Duration = Duration::from_secs(10);

/// Most connections open to one machine at once (names that share an address are one machine).
pub const PER_SERVER: usize = 2;

/// How long a server asked may stay silent (taking the connection, greeting, or answering a
/// step) before it counts as not answering, freeing its connection for the next. Well short of
/// [`PROBE_WAIT`]: a machine's best ports hanging (993 and 465) must leave time to ask the next
/// two (143 and 587), as when every server was asked at once.
pub const PROBE_TRY: Duration = Duration::from_secs(3);

/// What to take of servers asked best first, from what each said so far (`None`: not yet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// This one answered, and every better one didn't.
    Take(usize),
    /// None answered.
    Nothing,
    /// A better one than any that answered hasn't said yet.
    Waiting,
}

pub(crate) fn pick(answers: &[Option<bool>]) -> Pick {
    for (i, a) in answers.iter().enumerate() {
        match a {
            Some(true) => return Pick::Take(i),
            Some(false) => {}
            None => return Pick::Waiting,
        }
    }
    Pick::Nothing
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Imap,
    Smtp,
}

/// What a server asked said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// It answers as asked.
    Yes,
    /// It doesn't: it isn't that kind of server, can't be secured, or its certificate isn't
    /// vouched for.
    No,
    /// Nothing took the connection, or nothing answered on it: no other name for that address
    /// and port need be tried.
    Unreachable,
}

/// What `server` says asked as `kind` says, trusting `pinned` besides the authorities, given
/// `within` to take the connection and for each step after.
fn answers(kind: Kind, server: &ServerConfig, pinned: &[String], within: Duration) -> Answer {
    let trusted = Trusted::pinned(pinned);
    let started = Instant::now();
    let tried = match kind {
        Kind::Imap => crate::imap::Client::connect_within(server, trusted, Some(within)).map(|mut c| c.logout()),
        Kind::Smtp => crate::smtp::reach(server, trusted, Some(within)),
    };
    match tried {
        Ok(()) => Answer::Yes,
        Err(NetError::Io(e))
            if matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::HostUnreachable
                    | std::io::ErrorKind::NetworkUnreachable
            ) =>
        {
            Answer::Unreachable
        }
        // A TLS handshake that waited all of `within` for the server's answer fails as a TLS
        // error, not a timeout: nothing answered there either.
        Err(_) if started.elapsed() >= within => Answer::Unreachable,
        Err(_) => Answer::No,
    }
}

/// The best IMAP and SMTP servers of `imap` and `smtp` (each best first) that answer, given
/// [`PROBE_WAIT`]: what account setup asks.
pub fn answering(imap: &[ServerConfig], smtp: &[ServerConfig]) -> (Option<ServerConfig>, Option<ServerConfig>) {
    probe(imap, smtp, &[], PROBE_WAIT)
}

/// What each server asked said: its list, its place there, and whether it answered.
type Said = mpsc::Sender<(Kind, usize, bool)>;

/// Ask each of `imap` and `smtp` (best first) whether it answers, [`PER_SERVER`] at a time to
/// each machine, trusting `pinned` besides the authorities (the tests' certificate; none
/// otherwise): the best IMAP and SMTP servers that did, each once that's known, or once `wait`
/// is up (one that hasn't answered by then doesn't count).
pub(crate) fn probe(imap: &[ServerConfig], smtp: &[ServerConfig], pinned: &[String], wait: Duration) -> (Option<ServerConfig>, Option<ServerConfig>) {
    let until = Instant::now() + wait;
    let (tx, rx) = mpsc::channel::<(Kind, usize, bool)>();
    let shared = Arc::new(machines::Shared::default());
    machines::ask(imap, smtp, until, &shared, pinned, &tx);
    drop(tx);
    let mut said = (vec![None; imap.len()], vec![None; smtp.len()]);
    while pick(&said.0) == Pick::Waiting || pick(&said.1) == Pick::Waiting {
        let Ok((kind, i, ok)) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) else { break };
        let list = if kind == Kind::Imap { &mut said.0 } else { &mut said.1 };
        if let Some(a) = list.get_mut(i) {
            *a = Some(ok);
        }
    }
    shared.over.store(true, Ordering::Relaxed);
    // What hasn't answered by now didn't.
    let best = |list: &[ServerConfig], said: &[Option<bool>]| said.iter().position(|a| *a == Some(true)).and_then(|i| list.get(i).cloned());
    (best(imap, &said.0), best(smtp, &said.1))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use rustls::{ServerConnection, StreamOwned};

    use super::*;
    use crate::http::tests::{TEST_SERVER_WAIT, accept_within};
    use crate::stream::trust::fingerprint;
    use crate::stream::trust::test_certs::server_identity;

    const IMAP: &[u8] = b"* OK [CAPABILITY IMAP4rev1] ready\r\n";
    /// An IMAP server offering STARTTLS, which it then refuses.
    const IMAP_STARTTLS: &[u8] = b"* OK [CAPABILITY IMAP4rev1 STARTTLS] ready\r\n";
    const SMTP: &[u8] = b"220 test ESMTP\r\n";
    /// An SMTP server offering STARTTLS (its EHLO names it), which it then refuses.
    const SMTP_STARTTLS: &[u8] = b"220 test ESMTP STARTTLS\r\n";
    /// An SMTP server that greets, but takes nothing from this client (RFC 5321 §3.1).
    const SMTP_REFUSES: &[u8] = b"554 no service here\r\n";
    /// How long a server that hangs says nothing: far past any wait a test gives the probe.
    const HANGS_FOR: Duration = Duration::from_secs(30);

    /// What the servers of one test saw, together.
    #[derive(Default)]
    struct Seen {
        /// Connections open now, and the most open at once.
        open: usize,
        most: usize,
        /// Connections greeted, and those of them the client left with LOGOUT or QUIT.
        greeted: usize,
        goodbyes: usize,
        /// Greeted ones the client dropped without goodbye: soon after the greeting (what looks
        /// like a port scan), or only once it had waited for an answer as long as a step may take
        /// (a server too slow on a busy machine, given up as one that hangs is).
        dropped: usize,
        given_up: usize,
        /// What each dropped one had said and last heard, to tell which in a failure.
        dropped_by: Vec<String>,
    }

    type Watch = Arc<Mutex<Seen>>;

    /// After `hold`, the greeting, then an answer to each line until the client goes, as IMAP or
    /// SMTP answers it (STARTTLS refused). A connection left with LOGOUT or QUIT is counted closed
    /// before the answer, so the client can't have opened another first: whether it was left so.
    /// No greeting: says nothing for a while, as a server that took the connection and hangs.
    fn talk(s: &mut (impl Read + Write), greeting: &[u8], hold: Duration, watch: &Watch) -> bool {
        if greeting.is_empty() {
            std::thread::sleep(HANGS_FOR);
            return false;
        }
        std::thread::sleep(hold);
        // Greeted once the greeting is out (over TLS, the handshake done): a client whose
        // handshake gave up first was never greeted.
        if s.write_all(greeting).and_then(|()| s.flush()).is_err() {
            return false;
        }
        watch.lock().unwrap().greeted += 1;
        let greeted_at = Instant::now();
        let offers = if greeting.windows(8).any(|w| w == b"STARTTLS") { " STARTTLS" } else { "" };
        // Line by line, as a server reads: TCP may hand a line over in pieces (Linux often
        // gives its CR LF a read of its own), or several at once.
        let mut buf = [0u8; 512];
        let mut pending: Vec<u8> = Vec::new();
        let mut heard = Vec::new();
        let ended = 'reading: loop {
            let n = match s.read(&mut buf) {
                Ok(0) => break "closed".to_string(),
                Ok(n) => n,
                Err(e) => break format!("{:?}", e.kind()),
            };
            pending.extend_from_slice(&buf[..n]);
            while let Some(end) = pending.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = pending.drain(..=end).collect();
                let said = String::from_utf8_lossy(&line).trim_end().to_string();
                heard.push(said.clone());
                let tag = said.split(' ').next().unwrap_or("a");
                let line = said.to_ascii_uppercase();
                let imap = line.split_once(' ').map_or("", |(_, command)| command);
                let left = line.starts_with("QUIT") || imap == "LOGOUT";
                let reply = match line.as_str() {
                    l if l.starts_with("EHLO") && offers.is_empty() => "250 test\r\n".to_string(),
                    l if l.starts_with("EHLO") => "250-test\r\n250 STARTTLS\r\n".to_string(),
                    l if l.starts_with("QUIT") => "221 bye\r\n".to_string(),
                    "STARTTLS" => "454 not now\r\n".to_string(),
                    _ => match imap {
                        "LOGOUT" => format!("* BYE bye\r\n{tag} OK done\r\n"),
                        "CAPABILITY" => format!("* CAPABILITY IMAP4rev1{offers}\r\n{tag} OK done\r\n"),
                        "STARTTLS" => format!("{tag} NO not now\r\n"),
                        _ => format!("{tag} BAD unknown\r\n"),
                    },
                };
                if left {
                    let mut w = watch.lock().unwrap();
                    w.goodbyes += 1;
                    w.open -= 1;
                }
                if s.write_all(reply.as_bytes()).and_then(|()| s.flush()).is_err() || left {
                    if left {
                        return true;
                    }
                    break 'reading "unwritable".to_string();
                }
            }
        };
        // Left without goodbye: soon after the greeting, or given up as too slow.
        let mut w = watch.lock().unwrap();
        if greeted_at.elapsed() < PROBE_TRY / 2 {
            w.dropped += 1;
            let greeted = String::from_utf8_lossy(greeting).trim_end().to_string();
            w.dropped_by.push(format!("greeted {greeted:?}, heard {heard:?}, then {ended} after {:?}", greeted_at.elapsed()));
        } else {
            w.given_up += 1;
        }
        false
    }

    /// A server on 127.0.0.1 for one connection: over TLS with the test certificate when `tls`,
    /// else in the clear. Its port.
    fn serve(tls: bool, greeting: &'static [u8]) -> u16 {
        serve_watched(tls, greeting, Duration::ZERO, &Watch::default())
    }

    /// [`serve`], counting in `watch` what it sees, its greeting after `hold`.
    fn serve_watched(tls: bool, greeting: &'static [u8], hold: Duration, watch: &Watch) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let watch = Arc::clone(watch);
        std::thread::spawn(move || {
            let Some(mut tcp) = accept_within(&listener, TEST_SERVER_WAIT) else { return };
            {
                let mut w = watch.lock().unwrap();
                w.open += 1;
                w.most = w.most.max(w.open);
            }
            let left = if tls {
                let (chain, key) = server_identity();
                let config = rustls::ServerConfig::builder_with_provider(crate::stream::trust::ring_provider())
                    .with_safe_default_protocol_versions()
                    .unwrap()
                    .with_no_client_auth()
                    .with_single_cert(chain, key)
                    .unwrap();
                let conn = ServerConnection::new(Arc::new(config)).unwrap();
                talk(&mut StreamOwned::new(conn, tcp), greeting, hold, &watch)
            } else {
                talk(&mut tcp, greeting, hold, &watch)
            };
            if !left {
                watch.lock().unwrap().open -= 1;
            }
        });
        port
    }

    fn starting_tls(port: u16) -> ServerConfig {
        ServerConfig { host: "127.0.0.1".into(), port, security: Security::StartTls }
    }

    /// A port nothing listens on.
    fn closed() -> u16 {
        TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    fn at(port: u16) -> ServerConfig {
        ServerConfig { host: "127.0.0.1".into(), port, security: Security::Tls }
    }

    fn the_certificate() -> Vec<String> {
        vec![fingerprint(&server_identity().0[0])]
    }

    #[test]
    fn the_best_that_answered_once_each_better_one_said() {
        assert_eq!(pick(&[]), Pick::Nothing);
        assert_eq!(pick(&[Some(false), Some(false)]), Pick::Nothing);
        assert_eq!(pick(&[Some(false), Some(true), None]), Pick::Take(1));
        assert_eq!(pick(&[None, Some(true)]), Pick::Waiting);
    }

    /// Of servers that don't listen, answer in the clear where TLS is asked, or answer as they
    /// should, the best of the last; for SMTP as for IMAP. A certificate nobody vouches for
    /// (none trusted by hand) doesn't count.
    #[test]
    fn takes_the_best_server_that_answers_securely() {
        let imap = [at(closed()), at(serve(false, IMAP)), at(serve(true, IMAP)), at(serve(true, IMAP))];
        let smtp = [at(closed()), at(serve(true, SMTP))];
        let (i, s) = probe(&imap, &smtp, &the_certificate(), TEST_SERVER_WAIT);
        assert_eq!(i.as_ref(), imap.get(2));
        assert_eq!(s.as_ref(), smtp.get(1));

        let imap = [at(serve(true, IMAP))];
        let smtp = [at(serve(true, SMTP))];
        assert_eq!(probe(&imap, &smtp, &[], TEST_SERVER_WAIT), (None, None), "its certificate trusted by no one");
    }

    /// A better server that took the connection and says nothing isn't waited for past the
    /// time given: the one that answered is taken then. The time given leaves the one that
    /// answers room for its TLS handshake on a busy machine; the one that hangs would hold the
    /// probe far longer.
    #[test]
    fn a_server_that_hangs_isnt_waited_for() {
        let imap = [at(serve(true, b"")), at(serve(true, IMAP))];
        let started = Instant::now();
        let (i, s) = probe(&imap, &[], &the_certificate(), Duration::from_secs(3));
        assert_eq!((i.as_ref(), s), (imap.get(1), None));
        assert!(started.elapsed() < HANGS_FOR / 2, "{:?}", started.elapsed());
    }

    /// A port that hangs, under two of the names asked (`imap.` and `mail.` on one machine),
    /// holds one of the machine's connections, not both: the server on another port is still
    /// asked, and taken, as when every server was asked at once.
    #[test]
    fn a_port_that_hangs_holds_one_connection_not_all() {
        let hangs = serve(true, b"");
        let imap = [at(hangs), at(hangs), at(serve(true, IMAP))];
        let (i, s) = probe(&imap, &[], &the_certificate(), Duration::from_secs(3));
        assert_eq!((i.as_ref(), s), (imap.get(2), None));
    }

    /// The best ports of one machine (993 and 465) both take the connection and say nothing,
    /// under each name asked (`imap.`, `mail.` and the domain), and the ones after them (143 and
    /// 587) answer: those are taken within the probe's wait, as when every server was asked at
    /// once. A port that hangs gives up its connection after [`PROBE_TRY`], and isn't asked
    /// again under another name, so both connections aren't held until the wait is up.
    #[test]
    fn the_best_ports_hanging_dont_keep_the_others_from_being_asked() {
        let (imap_hangs, smtp_hangs) = (serve(true, b""), serve(true, b""));
        let imap = [at(imap_hangs), at(imap_hangs), at(imap_hangs), at(serve(true, IMAP))];
        let smtp = [at(smtp_hangs), at(smtp_hangs), at(smtp_hangs), at(serve(true, SMTP))];
        let started = Instant::now();
        let (i, s) = probe(&imap, &smtp, &the_certificate(), PROBE_WAIT);
        assert_eq!((i.as_ref(), s.as_ref()), (imap.get(3), smtp.get(3)));
        assert!(started.elapsed() < PROBE_TRY * 2, "a port that hangs was asked again: {:?}", started.elapsed());
    }

    /// The same, the hanging ports in the clear (STARTTLS asked): no greeting, where over TLS no
    /// answer to the hello.
    #[test]
    fn the_best_ports_hanging_in_the_clear_dont_keep_the_others_from_being_asked() {
        let imap = [starting_tls(serve(false, b"")), at(serve(true, IMAP))];
        let smtp = [starting_tls(serve(false, b"")), at(serve(true, SMTP))];
        let (i, s) = probe(&imap, &smtp, &the_certificate(), PROBE_WAIT);
        assert_eq!((i.as_ref(), s.as_ref()), (imap.get(1), smtp.get(1)));
    }

    /// One machine under every name asked (as `imap.`, `mail.`, `smtp.` and the domain often
    /// are) has no more than [`PER_SERVER`] connections from the probe at once: a dozen at once
    /// is what a server watching for port scans bans an address for. Each server holds its
    /// greeting a moment, so connections made together are open together; every one is asked,
    /// none of the better ones answering, and the best that does is still taken.
    #[test]
    fn the_probe_keeps_to_a_few_connections_to_one_machine() {
        let watch = Watch::default();
        let hold = Duration::from_millis(50);
        // Five that greet but offer no STARTTLS, then one that answers over TLS.
        let some = |greeting| -> Vec<ServerConfig> {
            let mut servers: Vec<ServerConfig> = (0..5).map(|_| starting_tls(serve_watched(false, greeting, hold, &watch))).collect();
            servers.push(at(serve_watched(true, greeting, hold, &watch)));
            servers
        };
        let (imap, smtp) = (some(IMAP), some(SMTP));
        let (i, s) = probe(&imap, &smtp, &the_certificate(), TEST_SERVER_WAIT);
        assert_eq!((i.as_ref(), s.as_ref()), (imap.get(5), smtp.get(5)));
        let seen = watch.lock().unwrap();
        assert_eq!(seen.greeted, 12, "every server was asked");
        const { assert!(PER_SERVER <= 2, "a mail client keeps one or two connections to its server") };
        assert!(seen.most <= PER_SERVER, "{} connections open at once", seen.most);
    }

    /// Each connection the probe made that was greeted ends with goodbye (IMAP's LOGOUT, SMTP's
    /// QUIT), whether the server answers as asked or not (no STARTTLS, STARTTLS refused, an SMTP
    /// server that takes nothing from this client): dropped after the hello, it looks like a
    /// port scan.
    #[test]
    fn each_greeted_probe_connection_ends_with_goodbye() {
        let watch = Watch::default();
        let plain = |greeting| starting_tls(serve_watched(false, greeting, Duration::ZERO, &watch));
        let secure = |greeting| at(serve_watched(true, greeting, Duration::ZERO, &watch));
        let imap = [plain(IMAP), plain(IMAP_STARTTLS), secure(IMAP)];
        let smtp = [plain(SMTP_REFUSES), plain(SMTP), plain(SMTP_STARTTLS), secure(SMTP)];
        let (i, s) = probe(&imap, &smtp, &the_certificate(), TEST_SERVER_WAIT);
        assert_eq!((i.as_ref(), s.as_ref()), (imap.get(2), smtp.get(3)));
        // The probe answers once it has the best; a connection it no longer needs ends on its own
        // thread, which a busy machine may run after this: waited for, a while.
        let ended = |seen: &Seen| seen.goodbyes + seen.dropped + seen.given_up;
        let until = Instant::now() + TEST_SERVER_WAIT;
        while Instant::now() < until && watch.lock().map(|seen| ended(&seen) < seen.greeted || seen.greeted < 7).unwrap_or(false) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let seen = watch.lock().unwrap();
        assert!(seen.greeted >= 6, "every server was asked: {} greeted", seen.greeted);
        assert_eq!(seen.dropped, 0, "a greeted connection was dropped soon after the hello, without goodbye: {:?}", seen.dropped_by);
        // A busy machine may leave one too slow for a step: given up as one that hangs is.
        assert!(
            seen.goodbyes + seen.given_up == seen.greeted && seen.given_up <= 1,
            "{} goodbyes, {} given up, of {}",
            seen.goodbyes,
            seen.given_up,
            seen.greeted
        );
    }
}
