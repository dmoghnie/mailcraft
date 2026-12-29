//! [`Polled`] over a real TLS connection on this computer, its socket non-blocking as on
//! Windows (made so here on every system), with a stop that only the polls can see (no socket
//! kept to be shut): an answer arriving in pieces, part records among them, is read whole; a
//! stop while a record is half come ends the read; a long question the server is slow to take
//! is written whole.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

use rustls::{ServerConfig, ServerConnection, StreamOwned};

use super::*;
use crate::stream::secure;
use crate::stream::trust::test_certs::{internal_ca, server_identity};
use crate::stream::trust::tests::check;
use crate::stream::trust::{client_config, ring_provider};

/// Longer than any test waits.
const LONG: Duration = Duration::from_secs(300);

/// A TLS connection over loopback, its handshake done: the client's end made non-blocking and
/// polled by `stop` ([`Polled::over`], as on Windows); the server's TLS state and socket, for a
/// test to send what it likes, as it likes.
fn connected(stop: &Stop) -> (Polled<Stream>, ServerConnection, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        let (chain, key) = server_identity();
        let config = ServerConfig::builder_with_provider(ring_provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .unwrap();
        let mut conn = ServerConnection::new(Arc::new(config)).unwrap();
        while conn.is_handshaking() {
            conn.complete_io(&mut tcp).unwrap();
        }
        while conn.wants_write() {
            conn.write_tls(&mut tcp).unwrap();
        }
        tcp.set_nodelay(true).unwrap();
        (conn, tcp)
    });
    let sock = TcpStream::connect(addr).unwrap();
    let client = secure(sock, "mail.corp.test", client_config(check(vec![internal_ca()], &[]), None).unwrap(), None).unwrap();
    let (conn, tcp) = server.join().unwrap();
    (Polled::over(client, stop.clone(), LONG).unwrap(), conn, tcp)
}

/// `plain`, as the TLS bytes the server would send for it.
fn sealed(conn: &mut ServerConnection, plain: &[u8]) -> Vec<u8> {
    conn.writer().write_all(plain).unwrap();
    let mut wire = Vec::new();
    while conn.wants_write() {
        conn.write_tls(&mut wire).unwrap();
    }
    wire
}

/// An answer whose record comes in pieces a few polls apart (rustls gets part of the record,
/// then nothing for a while) is read whole and in order.
#[test]
fn a_tls_answer_arriving_in_pieces_is_read_whole() {
    let (mut s, mut conn, mut tcp) = connected(&Stop::default());
    let answer: Vec<u8> = (0..3000u32).map(|i| b"Thought long, then answered. "[(i % 29) as usize]).collect();
    let mut wire = sealed(&mut conn, &answer);
    conn.send_close_notify();
    while conn.wants_write() {
        conn.write_tls(&mut wire).unwrap();
    }
    let pieces = wire.chunks(500).count();
    let sender = std::thread::spawn(move || {
        for piece in wire.chunks(500) {
            tcp.write_all(piece).unwrap();
            std::thread::sleep(POLL_EVERY * 2);
        }
        tcp
    });
    let start = Instant::now();
    let mut got = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => got.extend_from_slice(&buf[..n]),
            Err(e) => panic!("the read failed: {e}"),
        }
    }
    let _tcp = sender.join().unwrap();
    assert_eq!(got, answer);
    let waited = POLL_EVERY * 2 * u32::try_from(pieces - 1).unwrap();
    assert!(start.elapsed() >= waited, "read before it all came: {:?}", start.elapsed());
}

/// Stopped while a record is half come and the rest doesn't, the read ends within a poll or
/// so, saying it was stopped, though nothing shuts the socket.
#[test]
fn a_tls_read_stopped_with_half_a_record_come_ends_soon() {
    let stop = Stop::default();
    let (mut s, mut conn, mut tcp) = connected(&stop);
    let wire = sealed(&mut conn, &[b'x'; 2000]);
    tcp.write_all(&wire[..wire.len() / 2]).unwrap();
    let stopping = stop.clone();
    let by = std::thread::spawn(move || {
        std::thread::sleep(POLL_EVERY * 4);
        stopping.stop();
    });
    let start = Instant::now();
    let e = s.read(&mut [0u8; 64]).unwrap_err();
    let took = start.elapsed();
    by.join().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::ConnectionAborted, "{e}");
    assert_eq!(e.to_string(), STOPPED);
    assert!(took >= POLL_EVERY * 4, "ended before the stop: {took:?}");
    assert!(took < Duration::from_secs(2), "the stopped read took {took:?}");
    drop(tcp);
}

/// A question larger than the connection holds at once, written while the server is slow to
/// read it, waits for the server and arrives whole and in order.
#[test]
fn a_long_tls_question_is_written_whole() {
    let (mut s, conn, tcp) = connected(&Stop::default());
    let question: Vec<u8> = (0..16u32 << 20).map(|i| (i % 251) as u8).collect();
    let size = question.len();
    let server = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let mut tls = StreamOwned::new(conn, tcp);
        let mut got = vec![0u8; size];
        tls.read_exact(&mut got).unwrap();
        got
    });
    let start = Instant::now();
    s.write_all(&question).unwrap();
    s.flush().unwrap();
    let took = start.elapsed();
    assert!(server.join().unwrap() == question, "the question arrived changed");
    assert!(took >= Duration::from_millis(150), "the writes never waited for the server: {took:?}");
}
