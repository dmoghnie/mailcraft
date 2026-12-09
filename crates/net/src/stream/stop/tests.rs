//! A stopped question's connection, on whatever system the tests run: not used when stopped
//! before it opens, and a read on it ends soon when stopped while waiting.

use super::*;
use std::io::Read;
use std::time::Instant;

/// Stopped before its connection opens, a question doesn't use it.
#[test]
fn a_question_stopped_before_it_opens_doesnt_use_its_connection() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let sock = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let stop = Stop::default();
    stop.stop();
    let opened = stop.opened(Stream::Plain(sock), Duration::from_secs(1));
    assert!(matches!(opened, Err(NetError::Refused(ref m)) if m == STOPPED));
}

/// On a real connection whose server says nothing, a stopped read ends soon: woken by the
/// socket shut on Linux and macOS, by a poll on Windows.
#[test]
fn a_real_read_stopped_ends_soon() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let sock = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let _held = listener.accept().unwrap();
    let stop = Stop::default();
    let mut s = stop.opened(Stream::Plain(sock), Duration::from_secs(300)).unwrap();
    let stopping = stop.clone();
    let by = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        stopping.stop();
    });
    let start = Instant::now();
    // Shut, the socket may end the read with nothing (0) rather than as stopped: either ends it.
    let r = s.read(&mut [0u8; 8]);
    by.join().unwrap();
    assert!(matches!(r, Ok(0) | Err(_)), "{r:?}");
    assert!(start.elapsed() < Duration::from_secs(2), "took {:?}", start.elapsed());
}
