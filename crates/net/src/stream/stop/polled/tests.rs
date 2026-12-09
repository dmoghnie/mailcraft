//! [`Polled`]'s waiting, on connections made up for it: a read or write that would block is
//! made again until it does something, losing nothing, and ends when stopped or out of time.

use super::*;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The tests' poll: short, so several pass while a test waits.
const EVERY: Duration = Duration::from_millis(10);
/// Longer than any test waits.
const LONG: Duration = Duration::from_secs(300);

/// What a made-up connection does at one call.
enum Step {
    /// Nothing there yet: [`io::ErrorKind::WouldBlock`].
    Blocks,
    /// Bytes come (a read), or this many are taken (a write).
    Data(&'static [u8]),
    Takes(usize),
}

/// A non-blocking connection whose calls go as `steps` says, then block for ever (`blocks`) or
/// end (a read gives 0). How many calls were made is counted.
struct Scripted {
    steps: VecDeque<Step>,
    blocks: bool,
    written: Vec<u8>,
    calls: Arc<AtomicUsize>,
}

impl Scripted {
    fn new(steps: Vec<Step>, blocks: bool) -> (Scripted, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (Scripted { steps: steps.into(), blocks, written: Vec::new(), calls: calls.clone() }, calls)
    }

    fn next(&mut self) -> Option<Step> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        match self.steps.pop_front() {
            None if self.blocks => Some(Step::Blocks),
            step => step,
        }
    }
}

fn would_block() -> io::Error {
    io::Error::from(io::ErrorKind::WouldBlock)
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.next() {
            Some(Step::Blocks) => Err(would_block()),
            Some(Step::Data(piece)) => {
                // A piece longer than `buf` is given in parts, the rest kept for the next read.
                let n = piece.len().min(buf.len());
                buf[..n].copy_from_slice(&piece[..n]);
                if n < piece.len() {
                    self.steps.push_front(Step::Data(&piece[n..]));
                }
                Ok(n)
            }
            Some(Step::Takes(_)) => panic!("a write's step met by a read"),
            None => Ok(0),
        }
    }
}

impl Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.next() {
            Some(Step::Blocks) => Err(would_block()),
            Some(Step::Takes(n)) => {
                let n = n.min(buf.len());
                self.written.extend_from_slice(&buf[..n]);
                Ok(n)
            }
            Some(Step::Data(_)) => panic!("a read's step met by a write"),
            None => {
                self.written.extend_from_slice(buf);
                Ok(buf.len())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.next() {
            Some(Step::Blocks) => Err(would_block()),
            _ => Ok(()),
        }
    }
}

fn polled(s: Scripted, stop: &Stop, wait: Duration) -> Polled<Scripted> {
    Polled::new(s, stop.clone(), wait, wait, EVERY)
}

/// Everything read from `s` until it ends.
fn read_all(s: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut got = Vec::new();
    let mut buf = [0u8; 4];
    loop {
        match s.read(&mut buf)? {
            0 => return Ok(got),
            n => got.extend_from_slice(&buf[..n]),
        }
    }
}

/// A read that would block a few times is made again until the answer comes, and gets it.
#[test]
fn a_read_that_would_block_waits_for_the_answer() {
    let (s, calls) = Scripted::new(vec![Step::Blocks, Step::Blocks, Step::Blocks, Step::Data(b"hi")], false);
    let mut s = polled(s, &Stop::default(), LONG);
    let start = Instant::now();
    let mut buf = [0u8; 8];
    assert_eq!(s.read(&mut buf).unwrap(), 2);
    assert_eq!(&buf[..2], b"hi");
    assert_eq!(calls.load(Ordering::Relaxed), 4);
    assert!(start.elapsed() >= EVERY * 3, "it didn't wait between tries: {:?}", start.elapsed());
}

/// An answer in pieces, with waits between them, is read whole and in order: a read that would
/// block takes nothing.
#[test]
fn an_answer_in_pieces_is_read_whole() {
    let steps =
        vec![Step::Blocks, Step::Data(b"Thought long, "), Step::Blocks, Step::Blocks, Step::Data(b"then "), Step::Blocks, Step::Data(b"answered.")];
    let (s, _) = Scripted::new(steps, false);
    let mut s = polled(s, &Stop::default(), LONG);
    assert_eq!(read_all(&mut s).unwrap(), b"Thought long, then answered.");
}

/// Stopped while a read waits for an answer that doesn't come, the read ends within a poll or
/// so, saying it was stopped, and so does any read after.
#[test]
fn a_read_stopped_while_it_waits_ends_within_a_poll() {
    let (s, calls) = Scripted::new(vec![], true);
    let stop = Stop::default();
    let mut s = polled(s, &stop, LONG);
    let stopping = stop.clone();
    let by = std::thread::spawn(move || {
        std::thread::sleep(EVERY * 5);
        stopping.stop();
    });
    let start = Instant::now();
    let e = s.read(&mut [0u8; 8]).unwrap_err();
    let took = start.elapsed();
    by.join().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::ConnectionAborted);
    assert_eq!(e.to_string(), STOPPED);
    assert!(took < Duration::from_secs(2), "the stopped read took {took:?}");
    assert!(calls.load(Ordering::Relaxed) >= 2, "the read never looked again");
    assert_eq!(s.read(&mut [0u8; 8]).unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
}

/// A read whose answer doesn't come ends when its wait is out, as a socket's read timeout
/// would end it: not sooner, and not without end.
#[test]
fn a_read_ends_when_its_wait_is_out() {
    let (s, _) = Scripted::new(vec![], true);
    let mut s = polled(s, &Stop::default(), EVERY * 6);
    let start = Instant::now();
    let e = s.read(&mut [0u8; 4]).unwrap_err();
    let took = start.elapsed();
    assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
    assert!(took >= EVERY * 6, "gave up after {took:?}");
    assert!(took < Duration::from_secs(2), "waited {took:?}");
}

/// The wait is each read's own, as a socket's read timeout is: a long answer whose pieces each
/// come within it is read whole, however long it takes in all.
#[test]
fn the_wait_is_each_reads_own() {
    let mut steps = Vec::new();
    for _ in 0..12 {
        steps.extend([Step::Blocks, Step::Blocks, Step::Blocks, Step::Data(b"ok ")]);
    }
    let (s, _) = Scripted::new(steps, false);
    // Each piece comes after 3 polls, well within 15; all of them after 36.
    let mut s = polled(s, &Stop::default(), EVERY * 15);
    let start = Instant::now();
    assert_eq!(read_all(&mut s).unwrap(), b"ok ".repeat(12));
    assert!(start.elapsed() > EVERY * 15, "the answer came within one wait: {:?}", start.elapsed());
}

/// A write that would block is made again until the connection takes it, and what it takes in
/// parts arrives whole and in order; a flush that would block is made again too.
#[test]
fn a_write_that_would_block_is_made_again_and_loses_nothing() {
    let steps = vec![Step::Blocks, Step::Takes(3), Step::Blocks, Step::Blocks, Step::Takes(4), Step::Blocks, Step::Takes(100), Step::Blocks];
    let (s, calls) = Scripted::new(steps, false);
    let mut s = polled(s, &Stop::default(), LONG);
    s.write_all(b"POST /api/chat").unwrap();
    s.flush().unwrap();
    assert_eq!(s.s.written, b"POST /api/chat");
    assert_eq!(calls.load(Ordering::Relaxed), 9);
}

/// A write that takes nothing of something to write (rustls, when its output can't go yet and
/// the server sent something meanwhile) is the connection full: made again, never WriteZero.
#[test]
fn a_write_that_takes_nothing_is_made_again() {
    let steps = vec![Step::Takes(0), Step::Takes(5), Step::Takes(0), Step::Takes(0), Step::Takes(100)];
    let (s, calls) = Scripted::new(steps, false);
    let mut s = polled(s, &Stop::default(), LONG);
    s.write_all(b"a long question").unwrap();
    assert_eq!(s.s.written, b"a long question");
    assert_eq!(calls.load(Ordering::Relaxed), 5);
}

/// Stopped while a write waits for the connection to take it, the write ends as stopped.
#[test]
fn a_write_stopped_while_it_waits_ends_within_a_poll() {
    let (s, _) = Scripted::new(vec![], true);
    let stop = Stop::default();
    let mut s = polled(s, &stop, LONG);
    let stopping = stop.clone();
    let by = std::thread::spawn(move || {
        std::thread::sleep(EVERY * 5);
        stopping.stop();
    });
    let start = Instant::now();
    let e = s.write_all(b"a question").unwrap_err();
    by.join().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::ConnectionAborted);
    assert!(start.elapsed() < Duration::from_secs(2), "the stopped write took {:?}", start.elapsed());
    assert!(s.s.written.is_empty());
}

/// A write the connection never takes ends when its wait is out.
#[test]
fn a_write_ends_when_its_wait_is_out() {
    let (s, _) = Scripted::new(vec![], true);
    let mut s = polled(s, &Stop::default(), EVERY * 4);
    let start = Instant::now();
    assert_eq!(s.flush().unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert!(start.elapsed() >= EVERY * 4, "gave up after {:?}", start.elapsed());
}
