//! What a model's server that said no asked of the question, read from its answer's head: how
//! long to wait (`retry-after-ms`, OpenAI's; `retry-after`, in seconds; else when the limit it
//! ran into fills again: Anthropic's `anthropic-ratelimit-*-reset`, a time, and OpenAI's
//! `x-ratelimit-reset-*`, a span, of a limit with none `remaining`), and whether to ask again
//! at all (`x-should-retry`). Hostile as all a server sends: what can't be read is as if unsaid,
//! and a wait past a day is a day (the caller won't wait that long).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mailcraft_model::dates::days_from_civil;

use super::SECOND_MS;
use crate::http::Response;

/// The longest wait read, in milliseconds: a day.
const LONGEST_MS: u64 = 86_400_000;
/// Anthropic's limits, each with its `-remaining` and `-reset`.
const ANTHROPIC_LIMITS: [&str; 4] = ["requests", "tokens", "input-tokens", "output-tokens"];
/// OpenAI's.
const OPENAI_LIMITS: [&str; 2] = ["requests", "tokens"];

/// What the server asked: how long to wait before asking again, and whether to ask again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Asked {
    pub wait: Option<Duration>,
    pub again: Option<bool>,
}

/// What `resp`'s head asks.
pub(crate) fn asked(resp: &Response) -> Asked {
    let again = match resp.header("x-should-retry").map(str::trim) {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => None,
    };
    let said = resp.header("retry-after-ms").and_then(|v| decimal_ms(v, 1)).or_else(|| resp.header("retry-after").and_then(|v| decimal_ms(v, 1_000)));
    let ms = said.or_else(|| reset_ms(resp, now_ms()));
    Asked { wait: ms.map(|ms| scaled(ms.min(LONGEST_MS))), again }
}

/// `ms` milliseconds as the waits count them (the tests' seconds are short).
fn scaled(ms: u64) -> Duration {
    Duration::from_millis(ms.saturating_mul(SECOND_MS) / 1_000)
}

/// When the limits that ran out fill again, the latest of them, in milliseconds from `now`
/// (milliseconds since 1970).
fn reset_ms(resp: &Response, now: i64) -> Option<u64> {
    let out = |remaining: String| resp.header(&remaining).is_some_and(|r| r.trim() == "0");
    let anthropic = ANTHROPIC_LIMITS.iter().filter(|l| out(format!("anthropic-ratelimit-{l}-remaining"))).filter_map(|l| {
        let at = unix_ms(resp.header(&format!("anthropic-ratelimit-{l}-reset"))?)?;
        u64::try_from(at.saturating_sub(now)).ok()
    });
    let openai = OPENAI_LIMITS
        .iter()
        .filter(|l| out(format!("x-ratelimit-remaining-{l}")))
        .filter_map(|l| span_ms(resp.header(&format!("x-ratelimit-reset-{l}"))?));
    anthropic.chain(openai).max()
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_millis()).ok()).unwrap_or(0)
}

/// A number like `12`, `1.5` or `0.250` of `unit` milliseconds, in milliseconds (fractions of a
/// millisecond dropped); none for a sign, letters or nothing.
fn decimal_ms(text: &str, unit: u64) -> Option<u64> {
    let (whole, part) = text.trim().split_once('.').unwrap_or((text.trim(), ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(part) || whole.len() > 12 {
        return None;
    }
    let whole: u64 = whole.parse().ok()?;
    // Thousandths of the unit, from the first three places.
    let thousandths: u64 = format!("{:0<3}", part.get(..3.min(part.len())).unwrap_or("")).parse().ok()?;
    Some(whole.saturating_mul(unit).saturating_add(thousandths.saturating_mul(unit) / 1_000))
}

/// A span as OpenAI writes it (`1s`, `6m0s`, `20ms`, `1h2m3.5s`), in milliseconds.
fn span_ms(text: &str) -> Option<u64> {
    let mut rest = text.trim();
    if rest.is_empty() {
        return None;
    }
    let mut ms: u64 = 0;
    while !rest.is_empty() {
        let at = rest.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
        let (number, tail) = rest.split_at(at);
        let unit_len = tail.find(|c: char| c.is_ascii_digit()).unwrap_or(tail.len());
        let (unit, next) = tail.split_at(unit_len);
        let unit = match unit {
            "h" => 3_600_000,
            "m" => 60_000,
            "s" => 1_000,
            "ms" => 1,
            _ => return None,
        };
        ms = ms.saturating_add(decimal_ms(number, unit)?);
        rest = next;
    }
    Some(ms)
}

/// An RFC 3339 time (`2026-04-21T14:38:25Z`, `…25.5+02:00`), in milliseconds since 1970.
fn unix_ms(text: &str) -> Option<i64> {
    let (date, time) = text.trim().split_once(['T', 't', ' '])?;
    let mut d = date.split('-');
    let (y, m, day): (i64, u32, u32) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || !(1970..=9999).contains(&y) {
        return None;
    }
    let (clock, offset_s) = match time.strip_suffix(['Z', 'z']) {
        Some(clock) => (clock, 0),
        None => {
            let at = time.rfind(['+', '-'])?;
            let (clock, offset) = time.split_at(at);
            let sign = if offset.starts_with('-') { -1 } else { 1 };
            let (oh, om) = offset.get(1..)?.split_once(':')?;
            let (oh, om): (i64, i64) = (oh.parse().ok()?, om.parse().ok()?);
            (clock, sign * (oh * 3_600 + om * 60))
        }
    };
    let (hms, fraction) = clock.split_once('.').unwrap_or((clock, ""));
    let mut parts = hms.split(':');
    let (h, mi, s): (i64, i64, i64) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    if h > 23 || mi > 59 || s > 60 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ms: i64 = format!("{:0<3}", fraction.get(..3.min(fraction.len())).unwrap_or("")).parse().ok()?;
    let seconds = days_from_civil(y, m, day).saturating_mul(86_400).saturating_add(h * 3_600 + mi * 60 + s).saturating_sub(offset_s);
    Some(seconds.saturating_mul(1_000).saturating_add(ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(headers: &[(&str, &str)]) -> Response {
        Response { status: 429, headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), body: Vec::new() }
    }

    #[test]
    fn numbers_spans_and_times_are_read_and_junk_is_not() {
        assert_eq!(decimal_ms("25", 1_000), Some(25_000));
        assert_eq!(decimal_ms(" 1.5 ", 1_000), Some(1_500));
        assert_eq!(decimal_ms("0.0004", 1_000), Some(0));
        for junk in ["", "-1", "1e3", "ten", "1.2.3", "Wed, 21 Oct 2026 07:28:00 GMT", "9999999999999999"] {
            assert_eq!(decimal_ms(junk, 1_000), None, "{junk}");
        }
        assert_eq!(span_ms("1s"), Some(1_000));
        assert_eq!(span_ms("6m0s"), Some(360_000));
        assert_eq!(span_ms("20ms"), Some(20));
        assert_eq!(span_ms("1h2m3.5s"), Some(3_723_500));
        for junk in ["", "5", "1x", "m", "1s2"] {
            assert_eq!(span_ms(junk), None, "{junk}");
        }
        assert_eq!(unix_ms("1970-01-01T00:00:01Z"), Some(1_000));
        assert_eq!(unix_ms("1970-01-01T01:00:00.250+01:00"), Some(250));
        assert_eq!(unix_ms("2026-04-21T14:38:25Z"), Some(1_776_782_305_000));
        for junk in ["", "2026-13-01T00:00:00Z", "2026-04-21", "2026-04-21T25:00:00Z", "yesterday"] {
            assert_eq!(unix_ms(junk), None, "{junk}");
        }
    }

    /// The server's own wait first; else when an exhausted limit fills again, the latest of
    /// them; a limit with some left isn't waited for; nothing said, no wait.
    #[test]
    fn the_wait_asked_is_read_from_the_head() {
        let ms = |a: Asked| a.wait.map(|d| d.as_millis());
        // In the tests a second is 20 ms.
        assert_eq!(ms(asked(&head(&[("retry-after", "3")]))), Some(60));
        assert_eq!(ms(asked(&head(&[("retry-after-ms", "1500"), ("retry-after", "9")]))), Some(30));
        assert_eq!(asked(&head(&[("x-should-retry", "false")])).again, Some(false));
        let openai = head(&[("x-ratelimit-remaining-requests", "0"), ("x-ratelimit-reset-requests", "2s"), ("x-ratelimit-reset-tokens", "6m0s")]);
        assert_eq!(ms(asked(&openai)), Some(40), "only the limit used up");
        let r = head(&[
            ("anthropic-ratelimit-tokens-remaining", "0"),
            ("anthropic-ratelimit-tokens-reset", "1970-01-01T00:00:10Z"),
            ("anthropic-ratelimit-requests-remaining", "0"),
            ("anthropic-ratelimit-requests-reset", "1970-01-01T00:00:04Z"),
            ("anthropic-ratelimit-input-tokens-remaining", "1000"),
            ("anthropic-ratelimit-input-tokens-reset", "1970-01-01T00:01:00Z"),
        ]);
        assert_eq!(reset_ms(&r, 2_000), Some(8_000), "the latest of those used up");
        assert_eq!(reset_ms(&r, 20_000), None, "past");
        assert_eq!(asked(&head(&[("retry-after", "forever")])), Asked::default());
        assert_eq!(ms(asked(&head(&[("retry-after", "999999999")]))), Some(u128::from(LONGEST_MS * SECOND_MS / 1_000)));
    }
}
