//! What a model costs: its prices as the person gave them, and amounts of money as MailCraft
//! keeps them, in millionths of the currency the person pays in, so sums don't drift. No price
//! is ever looked up: a profile without prices has its tokens counted, and nothing else.

use serde::{Deserialize, Serialize};

use crate::Session;

/// Millionths in one of the currency.
pub const MILLIONTHS: u64 = 1_000_000;
/// The tokens a price is for.
const PRICED_TOKENS: u128 = 1_000_000;
/// The most a price or a limit may be, in millionths: a billion of the currency.
pub const MONEY_MOST: u64 = 1_000_000_000 * MILLIONTHS;
/// Places a typed amount may have after its point: millionths.
const PLACES: usize = 6;
/// Places an amount is shown with at least.
const PLACES_SHOWN: usize = 2;

/// A model's prices, in millionths of the currency for a million tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiPrices {
    /// For a million tokens it reads: the questions.
    pub read: u64,
    /// For a million it writes: its answers, and its thinking.
    pub written: u64,
}

impl AiPrices {
    /// What `read` tokens read and `written` written cost, in millionths, rounded up.
    pub fn cost(self, read: u64, written: u64) -> u64 {
        let read = u128::from(read).saturating_mul(u128::from(self.read));
        let written = u128::from(written).saturating_mul(u128::from(self.written));
        u64::try_from(read.saturating_add(written).div_ceil(PRICED_TOKENS)).unwrap_or(u64::MAX)
    }
}

/// `millionths` of the currency as a number, exactly: at least two places, more only where
/// they aren't 0 ("2.50", "0.075", "0.000001").
pub fn money_said(millionths: u64) -> String {
    let part = format!("{:0width$}", millionths % MILLIONTHS, width = PLACES);
    let trimmed = part.trim_end_matches('0');
    let shown = part.get(..trimmed.len().max(PLACES_SHOWN)).unwrap_or(&part);
    format!("{}.{shown}", millionths / MILLIONTHS)
}

/// An amount as typed ("2.5", "2,50", ".075"), in millionths; none when it isn't one: a sign,
/// letters, more than six places, or past [`MONEY_MOST`].
pub fn money_of_text(text: &str) -> Option<u64> {
    let t = text.trim();
    let (whole, part) = t.split_once(['.', ',']).unwrap_or((t, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if (whole.is_empty() && part.is_empty()) || part.len() > PLACES || !digits(whole) || !digits(part) {
        return None;
    }
    let whole: u64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let part: u64 = format!("{part:0<width$}", width = PLACES).parse().ok()?;
    whole.checked_mul(MILLIONTHS)?.checked_add(part).filter(|m| *m <= MONEY_MOST)
}

impl Session {
    /// What `profile` cost this month, in millionths, where its prices are known.
    pub fn ai_cost(&self, profile: &str) -> u64 {
        let u = &self.ai.usage;
        if u.month == self.this_month() { u.cost.get(profile).copied().unwrap_or(0) } else { 0 }
    }

    /// What `profile` cost today, in millionths, where its prices are known.
    pub fn ai_cost_today(&self, profile: &str) -> u64 {
        let u = &self.ai.usage;
        if u.day == self.this_day() { u.cost_today.get(profile).copied().unwrap_or(0) } else { 0 }
    }
}
