//! A stoppable connection on Windows: non-blocking, waiting in short polls that look whether
//! its question was stopped.
//!
//! Shutting a socket from another thread ends a read or write blocked on it on Linux and macOS,
//! but not reliably on Windows: there a stopped question went on waiting for the model until
//! the time it may think ran out. A socket read timeout to wake it now and then won't do, as
//! after one Windows leaves the socket in an unknown state, and data may be lost. So once the
//! connection is secured (after the TLS handshake) its socket is made non-blocking, and a read
//! or write that would block ([`io::ErrorKind::WouldBlock`], which takes nothing from the
//! connection) waits a poll, looks whether it was stopped or out of time, and is made again.
//! rustls keeps what part of a record came in its own buffer and says `WouldBlock` before the
//! rest comes, so a stop is seen within a poll even while an answer arrives.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use super::{STOPPED, Stop};
use crate::stream::{IO_TIMEOUT, Stream};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tls_tests;

/// How long a read or write that would block waits before it's made again: a stop ends it
/// within about this.
pub(crate) const POLL_EVERY: Duration = Duration::from_millis(25);

/// A connection whose reads wait up to `read_wait` each and whose writes up to `write_wait`,
/// as a blocking socket with those timeouts would, but in polls of `every`, ending as stopped
/// once its [`Stop`] is. `s` must be non-blocking for a stop to be seen while it waits.
pub(crate) struct Polled<S> {
    s: S,
    stop: Stop,
    read_wait: Duration,
    write_wait: Duration,
    every: Duration,
}

impl<S> Polled<S> {
    pub(crate) fn new(s: S, stop: Stop, read_wait: Duration, write_wait: Duration, every: Duration) -> Polled<S> {
        Polled { s, stop, read_wait, write_wait, every }
    }
}

impl Polled<Stream> {
    /// `s`, secured, its socket made non-blocking: each read waits up to `read_wait` (the read
    /// timeout `s` had), each write up to [`IO_TIMEOUT`] (the write timeout every connection
    /// has), in polls of [`POLL_EVERY`].
    pub(crate) fn over(s: Stream, stop: Stop, read_wait: Duration) -> io::Result<Polled<Stream>> {
        match &s {
            Stream::Plain(sock) => sock.set_nonblocking(true)?,
            Stream::Tls(tls) => tls.sock.set_nonblocking(true)?,
        }
        Ok(Polled::new(s, stop, read_wait, IO_TIMEOUT, POLL_EVERY))
    }
}

/// What a read or write ends with once its question is stopped. Not
/// [`io::ErrorKind::Interrupted`], after which `read_exact` and `write_all` would go on.
fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionAborted, STOPPED)
}

/// `op` on `s`, made again a poll of `every` later each time it would block, until it does
/// something, `stop` is stopped, or `wait` is out ([`io::ErrorKind::TimedOut`]).
fn polling<S, T>(s: &mut S, stop: &Stop, wait: Duration, every: Duration, mut op: impl FnMut(&mut S) -> io::Result<T>) -> io::Result<T> {
    let until = Instant::now().checked_add(wait);
    loop {
        if stop.stopped() {
            return Err(stopped());
        }
        match op(s) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                let left = until.map_or(every, |u| u.saturating_duration_since(Instant::now()));
                if left.is_zero() {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "no answer came in time"));
                }
                std::thread::sleep(left.min(every));
            }
            r => return r,
        }
    }
}

impl<S: Read> Read for Polled<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        polling(&mut self.s, &self.stop, self.read_wait, self.every, |s| s.read(buf))
    }
}

impl<S: Write> Write for Polled<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Nothing taken of something to write is the connection full, not its end: rustls says so
        // when its own output can't go yet and the server sent something meanwhile (session
        // tickets, an early answer). Passed on, `write_all` would fail with WriteZero.
        polling(&mut self.s, &self.stop, self.write_wait, self.every, |s| match s.write(buf) {
            Ok(0) if !buf.is_empty() => Err(io::Error::from(io::ErrorKind::WouldBlock)),
            r => r,
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        polling(&mut self.s, &self.stop, self.write_wait, self.every, Write::flush)
    }
}
