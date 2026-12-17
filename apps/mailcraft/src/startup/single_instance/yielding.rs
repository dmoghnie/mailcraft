//! The socket's side of the hand-over between the window and a process working in the
//! background (design H, `mailcraft_net::instance::presence`). The background process answers on
//! the same socket a window does, made to with [`Server::answer_as_background`]: asked to
//! `yield` (by a window starting, or the CLI), it says `yielding` and its owner, woken, lets the
//! data folder go; asked to `quit` (background work turned off), `quitting`. A launch handing
//! over links or files is answered `yielding` too: its own window opens them once it has the
//! data folder ([`Claim::Yielded`]). A window asked either stays, and says `ok`.

use mailcraft_net::instance::presence::{Answer, Ask, ask_in};

use super::*;

/// What the background process was asked, and whether this socket is one's.
#[derive(Default)]
pub(super) struct Flags {
    /// This socket is a background process's.
    background: AtomicBool,
    yield_asked: AtomicBool,
    quit_asked: AtomicBool,
}

/// The ask in a request line, when it's a yield or quit with `key`.
pub(super) fn asked(line: &str, key: &str) -> Option<Ask> {
    let value: serde_json::Value = serde_json::from_str(line.trim_end()).ok()?;
    let sent = value.get("key")?.as_str()?;
    if key.is_empty() || !keys_match(sent.as_bytes(), key.as_bytes()) {
        return None;
    }
    ask_in(&value)
}

/// `ask` answered: a window stays; a background process notes it, and its owner is woken.
pub(super) fn answer(asks: &Asks, ask: Ask) -> Answer {
    if !asks.yielding.background.load(Ordering::Acquire) {
        return Answer::Stays;
    }
    let answer = match ask {
        Ask::Yield => {
            asks.yielding.yield_asked.store(true, Ordering::Release);
            Answer::Yielding
        }
        Ask::Quit => {
            asks.yielding.quit_asked.store(true, Ordering::Release);
            Answer::Quitting
        }
    };
    asks.wake_window();
    answer
}

/// A launch's hand-over reaching a background process: it yields to that launch's window, which
/// keeps what it was started with. `None` for a window, which takes it.
pub(super) fn launch_reached(asks: &Asks) -> Option<Answer> {
    asks.yielding.background.load(Ordering::Acquire).then(|| answer(asks, Ask::Yield))
}

// Read by the background runner (design H's next step); the tests use them meanwhile.
#[cfg_attr(not(test), allow(dead_code))]
impl Server {
    /// Answer as the background process: yield and quit asks are taken, and a launch is told
    /// to wait for the data folder rather than handing over to this process.
    pub fn answer_as_background(&self) {
        self.asks.yielding.background.store(true, Ordering::Release);
    }

    /// Whether this background process was asked to let the data folder go.
    pub fn asked_to_yield(&self) -> bool {
        self.asks.yielding.yield_asked.load(Ordering::Acquire)
    }

    /// Whether this background process was asked to end.
    pub fn asked_to_quit(&self) -> bool {
        self.asks.yielding.quit_asked.load(Ordering::Acquire)
    }
}
