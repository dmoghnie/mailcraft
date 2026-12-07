//! Coordinate browser navigations to a host across script runs without sharing page data.
use crate::stream::stop::Stop;
use crate::{NetError, Result};
use mailcraft_model::ScriptHttp;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

const SPACING: Duration = Duration::from_millis(250);
const MAX_HOSTS: usize = 1024;
// An unreasonable server date must not keep a slot in process memory forever.
const MAX_BACKOFF: Duration = Duration::from_secs(24 * 3600);
static SITES: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Mutex::default);

struct Slot {
    busy: bool,
    ready: Instant,
}

pub(super) struct Navigation(String);

impl Drop for Navigation {
    fn drop(&mut self) {
        if let Some(slot) = SITES.lock().unwrap_or_else(PoisonError::into_inner).get_mut(&self.0) {
            slot.busy = false;
        }
    }
}

fn host_key(host: &str) -> String {
    host.trim_end_matches('.').to_ascii_lowercase()
}

pub(super) fn enter(url: &str, deadline: Instant, stop: &Stop) -> Result<Option<Navigation>> {
    let Some(host) = ScriptHttp::https_host(url) else { return Ok(None) };
    let host = host_key(host);
    loop {
        if stop.stopped() {
            return Err(NetError::Refused("browser run stopped".into()));
        }
        let mut sites = SITES.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        if now >= deadline {
            return Err(NetError::Protocol("browser navigation timed out waiting for this site".into()));
        }
        sites.retain(|_, slot| slot.busy || slot.ready > now);
        if sites.len() >= MAX_HOSTS && !sites.contains_key(&host) {
            return Err(NetError::Refused("too many sites have pending browser navigations".into()));
        }
        let slot = sites.entry(host.clone()).or_insert(Slot { busy: false, ready: now });
        let ready = slot.ready;
        if ready >= deadline {
            return Err(NetError::Refused("this site's navigation backoff exceeds the action deadline".into()));
        }
        if !slot.busy && ready <= now {
            slot.busy = true;
            slot.ready = now + SPACING;
            return Ok(Some(Navigation(host)));
        }
        let until = if ready > now { ready } else { deadline };
        drop(sites);
        std::thread::sleep(until.saturating_duration_since(now).min(Duration::from_millis(25)));
    }
}

/// Ignore subframes, unrelated targets and subresources. A page cannot use an embedded
/// image to set another site's backoff. Keep only the hostname and monotonic expiry.
pub(super) fn observe(event: &Value, session: &str, frame: &str) {
    let params = &event["params"];
    if event["sessionId"] != session || params["frameId"] != frame || params["type"] != "Document" {
        return;
    }
    let response = match event["method"].as_str() {
        Some("Network.responseReceived") => &params["response"],
        Some("Network.requestWillBeSent") => &params["redirectResponse"],
        _ => return,
    };
    let Some(host) = response["url"].as_str().and_then(ScriptHttp::https_host) else { return };
    let Some(header) = response["headers"]
        .as_object()
        .and_then(|headers| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("retry-after")))
        .and_then(|(_, value)| value.as_str())
    else {
        return;
    };
    let Some(delay) = retry_after(header.trim(), SystemTime::now()) else { return };
    let now = Instant::now();
    let mut sites = SITES.lock().unwrap_or_else(PoisonError::into_inner);
    sites.retain(|_, slot| slot.busy || slot.ready > now);
    let key = host_key(host);
    if !sites.contains_key(&key) && sites.len() >= MAX_HOSTS {
        return;
    }
    let slot = sites.entry(key).or_insert(Slot { busy: false, ready: now });
    slot.ready = slot.ready.max(now + delay);
}

fn retry_after(header: &str, now: SystemTime) -> Option<Duration> {
    if header.len() > 128 {
        return None;
    }
    if !header.is_empty() && header.bytes().all(|byte| byte.is_ascii_digit()) {
        return Some(Duration::from_secs(header.parse().unwrap_or(u64::MAX)).min(MAX_BACKOFF));
    }
    Some(httpdate::parse_http_date(header).ok()?.duration_since(now).unwrap_or_default().min(MAX_BACKOFF))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn separate_chats_share_slots_other_sites_remain_available_and_waits_stop() {
        let stop = Stop::default();
        let deadline = Instant::now() + Duration::from_secs(4);
        let start = Instant::now();
        let first = enter("https://pace-test.invalid/one", deadline, &stop).unwrap();
        let waiting = stop.clone();
        let other = std::thread::spawn(move || enter("https://PACE-TEST.INVALID./two", deadline, &waiting).is_err());
        let independent = enter("https://elsewhere.invalid/", deadline, &stop).unwrap();
        assert!(!other.is_finished());
        stop.stop();
        assert!(other.join().unwrap());
        drop((first, independent));

        assert!(enter("https://pace-test.invalid/", deadline, &Stop::default()).is_ok());
        assert!(start.elapsed() >= SPACING);
    }

    #[test]
    fn only_a_document_on_its_own_target_can_postpone_later_navigation() {
        let address = "https://backoff-fixture.invalid/path";
        let event = json!({"sessionId":"session","method":"Network.responseReceived","params":{"frameId":"top","type":"Document",
            "response":{"url":address,"status":429,"headers":{"rEtRy-AfTeR":"60"}}}});
        observe(&event, "session", "unrelated");
        observe(&event, "unrelated", "top");
        assert!(enter(address, Instant::now() + Duration::from_secs(1), &Stop::default()).is_ok());
        observe(&event, "session", "top");
        let deadline = Instant::now() + Duration::from_secs(1);
        assert!(enter(address, deadline, &Stop::default()).is_err());
    }

    #[test]
    fn retry_after_accepts_delay_or_http_date_without_overflow() {
        let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let date = httpdate::fmt_http_date(base + Duration::from_secs(725));
        assert_eq!(retry_after(&date, base), Some(Duration::from_secs(725)));
        assert_eq!(retry_after("0", base), Some(Duration::ZERO));
        assert_eq!(retry_after("999999999999999999999", base), Some(MAX_BACKOFF));
        assert_eq!(retry_after("0.4", base), None);
        assert_eq!(retry_after(&"0".repeat(129), base), None);
    }
}
