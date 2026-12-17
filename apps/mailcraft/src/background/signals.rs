//! The system's ask to end, to the background process: `SIGTERM` (signing out, `launchctl
//! bootout`, a Linux session's end) or `SIGINT` (Ctrl-C in a terminal). Ended without a word, it
//! left its data files unsealed, and the next start checked them through (minutes for a big one).
//! signal-hook's own thread waits for them (a safe interface: what it registers is its own).

/// Call `ended` once the system asks the process to end. Where it can't be listened for, the
/// system's default stands (the process ends at once).
#[cfg(unix)]
pub(super) fn on_end(ended: impl Fn() + Send + 'static) {
    use signal_hook::consts::{SIGINT, SIGTERM};
    let mut signals = match signal_hook::iterator::Signals::new([SIGTERM, SIGINT]) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("background work: the system's signal to end can't be listened for ({e})");
            return;
        }
    };
    let listening = std::thread::Builder::new().name("signals".into()).spawn(move || {
        for signal in signals.forever() {
            log::info!("background work: asked to end by the system (signal {signal})");
            ended();
        }
    });
    if let Err(e) = listening {
        log::warn!("background work: no thread to listen for the system's signal to end ({e})");
    }
}

/// Windows ends a process without a signal it could take.
#[cfg(not(unix))]
pub(super) fn on_end(_ended: impl Fn() + Send + 'static) {}
