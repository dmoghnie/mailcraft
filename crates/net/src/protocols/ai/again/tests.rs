use super::*;
use std::cell::Cell;

fn busy() -> NetError {
    NetError::Later("the model's server: HTTP 503".into())
}

/// Asked with `came`, failing with `e` and the server asking `said` each time: how many times
/// it was asked, and what came of it.
fn asked_with(stop: &Stop, came: bool, said: Asked, e: fn() -> NetError) -> (u32, Result<()>) {
    let n = Cell::new(0);
    let r = retried(stop, &|| came, 7, |asked| {
        n.set(n.get() + 1);
        asked.set(said);
        Err(e())
    });
    (n.get(), r)
}

fn asked(stop: &Stop, came: bool, e: fn() -> NetError) -> (u32, Result<()>) {
    asked_with(stop, came, Asked::default(), e)
}

/// Busy, it's asked again, a few times at most, each wait longer; refused, it isn't.
#[test]
fn a_busy_server_is_asked_again_a_few_times_a_refusal_never() {
    let stop = Stop::default();
    let start = Instant::now();
    assert_eq!(asked(&stop, false, busy).0, TRIES);
    // Waited about 2 + 4 + 8 seconds (the tests' short ones), each within a quarter.
    let waited = start.elapsed();
    assert!(waited >= SECOND * 14 * 3 / 4 && waited < WAITED_MOST, "{waited:?}");
    assert_eq!(asked(&stop, false, || NetError::No("the model's server: the key was refused".into())).0, 1);
    let n = Cell::new(0);
    let r = retried(&stop, &|| false, 1, |_| {
        n.set(n.get() + 1);
        if n.get() == 1 { Err(busy()) } else { Ok("answered") }
    });
    assert_eq!((n.get(), r.ok()), (2, Some("answered")));
}

/// An answer that came in part, or a question stopped, isn't asked again.
#[test]
fn an_answer_begun_or_a_question_stopped_isnt_asked_again() {
    assert_eq!(asked(&Stop::default(), true, busy).0, 1);
    let stop = Stop::default();
    stop.stop();
    assert_eq!(asked(&stop, false, busy).0, 1);
}

/// The server's word goes: not to ask again, it isn't; to wait longer than a question waits in
/// all, it isn't either (its fallback is better asked); to wait a while, that's waited.
#[test]
fn the_servers_word_on_waiting_goes() {
    let stop = Stop::default();
    assert_eq!(asked_with(&stop, false, Asked { again: Some(false), wait: None }, busy).0, 1);
    let long = Asked { wait: Some(WAITED_MOST + SECOND), again: None };
    let start = Instant::now();
    assert_eq!(asked_with(&stop, false, long, busy).0, 1);
    assert!(start.elapsed() < SECOND, "not waited: {:?}", start.elapsed());
    // Half the most each time: asked twice more would wait past it, so once more.
    let half = Asked { wait: Some(WAITED_MOST / 2), again: None };
    assert_eq!(asked_with(&stop, false, half, busy).0, 3);
}

/// The same question waits the same; questions that differ, differently; always between three
/// and five quarters of the wait.
#[test]
fn the_wait_varies_by_the_question_within_a_quarter() {
    let d = Duration::from_secs(8);
    let waits: Vec<Duration> = (0..200).map(|seed| jittered(d, seed, 1)).collect();
    assert!(waits.iter().all(|w| *w >= d * 3 / 4 && *w <= d * 5 / 4), "{waits:?}");
    assert_eq!(jittered(d, 5, 2), jittered(d, 5, 2));
    let distinct: std::collections::HashSet<&Duration> = waits.iter().collect();
    assert!(distinct.len() > 100, "{}", distinct.len());
}

/// Stopped while it waits, the wait ends at once, and says it was stopped.
#[test]
fn stopped_while_it_waits_the_wait_ends() {
    let stop = Stop::default();
    let by = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        by.stop();
    });
    let start = Instant::now();
    let r = wait(&stop, Duration::from_secs(60));
    assert!(r.unwrap_err().to_string().contains(STOPPED));
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
}

/// What may pass: busy, timed out, cut; not a server that isn't there, nor one that refused.
#[test]
fn what_may_pass() {
    let io = |k: io::ErrorKind| NetError::Io(io::Error::from(k));
    for k in [io::ErrorKind::TimedOut, io::ErrorKind::WouldBlock, io::ErrorKind::ConnectionReset, io::ErrorKind::ConnectionAborted] {
        assert!(may_pass(&io(k)), "{k:?}");
    }
    assert!(may_pass(&busy()));
    assert!(!may_pass(&io(io::ErrorKind::ConnectionRefused)));
    assert!(!may_pass(&NetError::No("the model's server: no such model or address".into())));
    assert!(!may_pass(&NetError::Protocol("cut short".into())));
}
