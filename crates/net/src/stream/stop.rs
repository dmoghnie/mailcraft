//! Interrupting an operation blocked on a network socket.
use crate::{NetError, Result};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};

/// What a question stopped ends with.
pub(crate) const STOPPED: &str = "the question was stopped";

/// A question that can be stopped from another thread: its connection, once open, is shut, so
/// a read waiting on it (a model still reading the question, an answer half written) ends at
/// once.
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<Stopping>>);

#[derive(Default)]
struct Stopping {
    stopped: bool,
    socket: Option<TcpStream>,
}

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

    /// The question's connection, `s`, open: kept to be shut. Stopped already, it isn't used.
    pub(crate) fn opened(&self, s: &crate::stream::Stream) -> Result<()> {
        let mut state = self.state();
        if state.stopped {
            return Err(NetError::Refused(STOPPED.into()));
        }
        state.socket = s.socket().ok();
        Ok(())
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
