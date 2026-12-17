//! A chat compacted for its model's context (fork issue 145): once a request would fill a set
//! share of the room ([`AiProfile::compacts_at`]), what tools read early on gives way to a note,
//! then the oldest turns to the ledger, down to [`COMPACT_FALL`] points below that share. What
//! was left out is kept with the chat ([`LeftOut`]), so the requests after it begin the same,
//! and a server that reuses what it read before (Ollama) reads only what's new, until the chat
//! fills the share again.

use mailcraft_model::{AiRole, AiTurn};

use super::super::ledger::ledger;
use super::summary::told;
use super::{Chat, left_out, turn_tokens};

/// The share of the room a chat is compacted at, in percent, unless its profile says.
pub const COMPACT_AT_FIRST: u8 = 80;
/// The least share a profile may set: lower, a chat would be compacted most of the time.
pub const COMPACT_AT_LEAST: u8 = 50;
/// The most a profile may set: higher, a compaction would come too late to leave room for the
/// next step's results.
pub const COMPACT_AT_MOST: u8 = 95;
/// How far below the share it's compacted at a chat is brought, in percentage points.
pub const COMPACT_FALL: u8 = 30;
/// The room kept for the ledger of a chat's start left out, in tokens.
pub(super) const LEDGER_ROOM: usize = 1000;
/// The most bytes the ledger is: a fixed size, so it doesn't change with the room left.
pub(super) const LEDGER_BYTES: usize = LEDGER_ROOM * 3;

/// What a chat's compaction left out of what its model is sent: kept with the chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LeftOut {
    /// Its first turns, said in the ledger.
    pub dropped: usize,
    /// The turns before this one have what tools read replaced by a note of what they found.
    pub noted: usize,
}

/// The room a chat's turns have, in tokens as estimated: where it's compacted, and what to.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shares {
    pub at: usize,
    pub to: usize,
}

impl Shares {
    /// For `room` tokens, compacted at `at` percent of it.
    pub(super) fn of(room: usize, at: u8) -> Shares {
        // Whole hundredths and what's left apart, so a room of any size can't overflow.
        let share = |percent: u8| {
            let p = usize::from(percent);
            (room / 100).saturating_mul(p).saturating_add((room % 100).saturating_mul(p) / 100)
        };
        Shares { at: share(at), to: share(at.saturating_sub(COMPACT_FALL)) }
    }
}

/// `sent` (`chat`'s turns as its model is sent them) with `left` left out, kept within what the
/// chat holds now: the turns left, and the ledger of those left out (empty: none).
pub(super) fn apply(chat: &Chat, sent: &[AiTurn], left: LeftOut) -> (Vec<AiTurn>, String) {
    let left = clamped(sent, left);
    let mut turns: Vec<AiTurn> = sent.iter().skip(left.dropped).cloned().collect();
    for t in turns.iter_mut().take(left.noted.saturating_sub(left.dropped)) {
        for r in &mut t.results {
            if let Some(note) = left_out(chat, r).filter(|n| r.content.len() > n.len()) {
                r.content = note;
            }
        }
    }
    if left.dropped == 0 {
        return (turns, String::new());
    }
    // What came first answered calls now left out.
    if let Some(t) = turns.first_mut() {
        t.results.clear();
    }
    // A model's summary of them, where the chat keeps one (`summary.rs`); else the ledger.
    (turns, told(chat, left.dropped).unwrap_or_else(|| ledger(chat, left.dropped, LEDGER_BYTES)))
}

/// What to leave out of `sent` (`chat`'s turns as sent) so that it's `to` tokens or fewer, as
/// `est` scales an estimate: what tools read, oldest first, but the last turn's; then the oldest
/// turns, never the person's latest words nor what came after them, with room kept for the
/// ledger. Each turn's size is measured once.
pub(super) fn compact(chat: &Chat, sent: &[AiTurn], to: usize, est: &dyn Fn(usize) -> usize) -> LeftOut {
    let mut sizes: Vec<usize> = sent.iter().map(turn_tokens).collect();
    let mut size = est(sizes.iter().fold(0usize, |a, b| a.saturating_add(*b)));
    let last = sent.len().saturating_sub(1);
    let mut noted = 0;
    while size > to && noted < last {
        if let Some(t) = sent.get(noted) {
            let mut t = t.clone();
            for r in &mut t.results {
                if let Some(note) = left_out(chat, r).filter(|n| r.content.len() > n.len()) {
                    r.content = note;
                }
            }
            if let Some(s) = sizes.get_mut(noted) {
                *s = turn_tokens(&t);
            }
            size = est(sizes.iter().fold(0usize, |a, b| a.saturating_add(*b)));
        }
        noted += 1;
    }
    let latest = latest(sent);
    let mut dropped = 0;
    if size > to {
        let fits = to.saturating_sub(est(LEDGER_ROOM));
        let mut kept = sizes.iter().fold(0usize, |a, b| a.saturating_add(*b));
        while est(kept) > fits && dropped < latest {
            kept = kept.saturating_sub(sizes.get(dropped).copied().unwrap_or(0));
            dropped += 1;
        }
    }
    clamped(sent, LeftOut { dropped, noted })
}

/// Where the person last said something in `sent`: never left out.
fn latest(sent: &[AiTurn]) -> usize {
    sent.iter().rposition(|t| t.role == AiRole::User && !t.text.is_empty()).unwrap_or(0)
}

/// `left` kept within `sent` as it is now (an edit may have changed it since, or a damaged file
/// say anything): never the person's latest words left out, nor the last turn's results noted;
/// and once turns are left out, what's sent begins with the person (what came before them may
/// answer a call now gone).
pub(super) fn clamped(sent: &[AiTurn], left: LeftOut) -> LeftOut {
    let latest = latest(sent);
    let mut dropped = left.dropped.min(latest);
    while dropped > 0 && dropped < latest && sent.get(dropped).is_some_and(|t| t.role == AiRole::Assistant || t.text.is_empty()) {
        dropped += 1;
    }
    LeftOut { dropped, noted: left.noted.min(sent.len().saturating_sub(1)).max(dropped) }
}

#[cfg(test)]
mod tests;
