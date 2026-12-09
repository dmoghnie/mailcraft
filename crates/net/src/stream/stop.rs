//! Interrupting an operation blocked on a network socket.
use crate::stream::Stream;
use crate::{NetError, Result};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

#[cfg(any(windows, test))]
mod polled;
#[cfg(windows)]
use polled::Polled;

#[cfg(test)]
mod tests;

/// What a question stopped ends with.
pub(crate) const STOPPED: &str = "the question was stopped";

/// A question that can be stopped from another thread: its connection, once open, is shut, so
/// a read waiting on it (a model still reading the question, an answer half written) ends at
/// once. Windows doesn't reliably wake a read on a socket shut so: there, once secured, the
/// connection is read and written through [`polled`], which looks whether it was stopped.
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<Stopping>>);

#[derive(Default)]
struct Stopping {
    stopped: bool,
    socket: Option<TcpStream>,
}

/// A stoppable question's connection, open and secured: non-blocking, read and written in
/// polls that look whether it was stopped ([`polled`]).
#[cfg(windows)]
pub(crate) type Opened = Polled<Stream>;
/// A stoppable question's connection, open and secured: the connection itself, which shutting
/// its socket wakes.
#[cfg(not(windows))]
pub(crate) type Opened = Stream;

impl Stop {
    fn state(&self) -> std::sync::MutexGuard<'_, Stopping> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stopped: its connection shut now, or as it opens.
    pub fn stop(&self) {
        let mut s = self.state();
        s.stopped = true;
        if let Some(socket) = s.socket.take()
            && let Err(e) = socket.shutdown(Shutdown::Both)
        {
            log::debug!("a model's connection was closed already: {e}");
        }
    }

    pub fn stopped(&self) -> bool {
        self.state().stopped
    }

    /// The question's connection, `s`, open and secured: kept to be shut, and made ready to be
    /// stopped ([`Stop::secured`]), each read waiting up to `wait` as `s`'s read timeout says.
    /// Stopped already, it isn't used.
    pub(crate) fn opened(&self, s: Stream, wait: Duration) -> Result<Opened> {
        {
            let mut state = self.state();
            if state.stopped {
                return Err(NetError::Refused(STOPPED.into()));
            }
            state.socket = s.socket().ok();
        }
        self.secured(s, wait)
    }

    /// `s`, whose socket is kept already ([`Stop::watch_socket`]), its TLS handshake done: on
    /// Windows made non-blocking and read and written in polls, each read waiting up to `wait`
    /// and each write up to [`crate::stream::IO_TIMEOUT`]; elsewhere as it is. Connecting and
    /// the handshake end at their own time limits, a stop not seen during them on Windows.
    #[cfg(windows)]
    pub(crate) fn secured(&self, s: Stream, wait: Duration) -> Result<Opened> {
        Ok(Polled::over(s, self.clone(), wait)?)
    }

    /// `s`, whose socket is kept already ([`Stop::watch_socket`]), its TLS handshake done, as it
    /// is: shutting the socket wakes a read or write on it here.
    #[cfg(not(windows))]
    pub(crate) fn secured(&self, s: Stream, _wait: Duration) -> Result<Opened> {
        Ok(s)
    }

    /// Register before the HTTP handshake so a deadline can interrupt TLS as well as the body.
    pub(crate) fn watch_socket(&self, sock: &TcpStream) -> Result<()> {
        let mut state = self.state();
        if state.stopped {
            return Err(NetError::Refused("script request stopped".into()));
        }
        state.socket = Some(sock.try_clone()?);
        Ok(())
    }

    /// What `r` ended with, said as stopped when it was.
    pub(crate) fn said<T>(&self, r: Result<T>) -> Result<T> {
        r.map_err(|e| if self.stopped() { NetError::Refused(STOPPED.into()) } else { e })
    }
}
