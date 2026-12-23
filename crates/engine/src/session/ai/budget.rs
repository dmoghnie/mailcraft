//! A model's budgets, in tokens, for a calendar month and for a day: what each profile used this
//! month and today, as its server counted (or a token for every three bytes, where it doesn't
//! say), kept in `ai-usage.json`; and, where the person gave its prices, what that cost, against
//! limits of its own for a month and a day ([`money`]). A profile that has used any isn't asked:
//! the model it falls back to is, or none. What each used, day by day and by feature, is kept
//! too ([`history`]).

use std::collections::BTreeMap;

use mailcraft_model::{AiAnswer, dates};
use serde::{Deserialize, Serialize};

use super::{AiProfile, AiTask};
use crate::Session;

mod history;
mod money;

pub use history::{AI_PURPOSES, AiFeature, HISTORY_MONTHS, UsageDay, UsageRange, UsageReport, Used};
pub(crate) use history::{AUTOMATION_HELPER_PURPOSE, AUTOMATION_PURPOSE, HELPER_PURPOSE};
pub use money::{AiPrices, AiTokens, MONEY_MOST, money_of_text, money_said};

pub(crate) const AI_USAGE_DOC: &str = "ai-usage.json";

/// What each profile used in a month.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AiUsage {
    /// The month counted, as months since the year 0 (year × 12 + month − 1), in local time.
    month: i64,
    /// The tokens each profile used in it, by its id.
    tokens: BTreeMap<String, u64>,
    /// The day counted (year × 10000 + month × 100 + day, in local time), and the tokens each
    /// profile used in it.
    day: i64,
    today: BTreeMap<String, u64>,
    /// What each profile cost this month and today, in millionths of the currency its prices
    /// are in: only those with prices.
    cost: BTreeMap<String, u64>,
    cost_today: BTreeMap<String, u64>,
    /// Of what each profile read this month, the tokens read from its provider's cache and
    /// written into it, as its server counted them.
    cache_read: BTreeMap<String, u64>,
    cache_written: BTreeMap<String, u64>,
    /// Each day's, by profile and feature ([`history`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    history: Vec<UsageDay>,
}

/// The profiles that have used a budget or a spending limit, by id: which one, as an error says
/// it.
pub type Spent = BTreeMap<String, &'static str>;

/// A budget used, as an error says it: "{model} has used its …".
/// A budget of a model's own that it has used up, with its cap: tokens for the month or the
/// day, or what it may cost for them (millionths), in the order they're looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetUsed {
    MonthTokens(u64),
    DayTokens(u64),
    MonthSpend(u64),
    DaySpend(u64),
}

const MONTH_USED: &str = "monthly budget";
const DAY_USED: &str = "budget for today";
const MONTH_SPENT: &str = "spending limit for the month";
const DAY_SPENT: &str = "spending limit for today";

/// Bytes a token is taken for, where a server doesn't count them: few, so more are counted.
const BYTES_A_TOKEN: u64 = 3;

impl Session {
    /// This month, as [`AiUsage`] counts months.
    fn this_month(&self) -> i64 {
        let c = dates::civil(self.clock.now, &self.clock);
        c.year.saturating_mul(12).saturating_add(i64::from(c.month)).saturating_sub(1)
    }

    /// Today, as [`AiUsage`] counts days.
    fn this_day(&self) -> i64 {
        let c = dates::civil(self.clock.now, &self.clock);
        c.year.saturating_mul(10_000).saturating_add(i64::from(c.month) * 100).saturating_add(i64::from(c.day))
    }

    /// The tokens `profile` used this month.
    pub fn ai_used(&self, profile: &str) -> u64 {
        let u = &self.ai.usage;
        if u.month == self.this_month() { u.tokens.get(profile).copied().unwrap_or(0) } else { 0 }
    }

    /// The tokens `profile` used today.
    pub fn ai_used_today(&self, profile: &str) -> u64 {
        let u = &self.ai.usage;
        if u.day == self.this_day() { u.today.get(profile).copied().unwrap_or(0) } else { 0 }
    }

    /// Of what `profile` read this month, the tokens read from its provider's cache, and those
    /// written into it.
    pub fn ai_cached(&self, profile: &str) -> (u64, u64) {
        let u = &self.ai.usage;
        if u.month != self.this_month() {
            return (0, 0);
        }
        let of = |m: &BTreeMap<String, u64>| m.get(profile).copied().unwrap_or(0);
        (of(&u.cache_read), of(&u.cache_written))
    }

    /// The budget or spending limit `profile` has used, this month's or today's, as an error
    /// says it.
    pub(crate) fn ai_budget_used(&self, profile: &AiProfile) -> Option<&'static str> {
        let past = |most: Option<u64>, used: u64| most.is_some_and(|m| used >= m);
        let id = &profile.id;
        if past(profile.budget, self.ai_used(id)) {
            Some(MONTH_USED)
        } else if past(profile.daily, self.ai_used_today(id)) {
            Some(DAY_USED)
        } else if past(profile.spend_month, self.ai_cost(id)) {
            Some(MONTH_SPENT)
        } else if past(profile.spend_day, self.ai_cost_today(id)) {
            Some(DAY_SPENT)
        } else {
            None
        }
    }

    /// Which budget or spending limit `profile` has used, with its cap ([`BudgetUsed`]); none: none.
    pub fn ai_budget(&self, profile: &AiProfile) -> Option<BudgetUsed> {
        let past = |most: Option<u64>, used: u64| most.filter(|m| used >= *m);
        let id = &profile.id;
        if let Some(cap) = past(profile.budget, self.ai_used(id)) {
            Some(BudgetUsed::MonthTokens(cap))
        } else if let Some(cap) = past(profile.daily, self.ai_used_today(id)) {
            Some(BudgetUsed::DayTokens(cap))
        } else if let Some(cap) = past(profile.spend_month, self.ai_cost(id)) {
            Some(BudgetUsed::MonthSpend(cap))
        } else {
            past(profile.spend_day, self.ai_cost_today(id)).map(BudgetUsed::DaySpend)
        }
    }

    /// Whether `profile` has used its budget this month, or its budget for today.
    pub fn ai_over_budget(&self, profile: &AiProfile) -> bool {
        self.ai_budget_used(profile).is_some()
    }

    /// The profiles that have used a budget, by id, and which.
    pub(crate) fn ai_spent(&self) -> Spent {
        self.prefs.ai.profiles.iter().filter_map(|p| self.ai_budget_used(p).map(|why| (p.id.clone(), why))).collect()
    }

    /// The profile `task` goes to with mail of `account`, as [`super::AiPrefs::route`] says,
    /// past those that have used their budget.
    pub(crate) fn ai_route(&self, task: AiTask, account: Option<&str>) -> Result<&AiProfile, String> {
        self.prefs.ai.route(task, account, &self.ai_spent())
    }

    /// An answer `profile` gave counted against its budget: its tokens as its server said, the
    /// question's (`asked`, in bytes) and the answer's, each estimated where it didn't, those
    /// of its provider's cache at the cache's prices ([`AiPrices::counted`]); and what they
    /// cost, where its prices are known, which is given back (in millionths). Kept in the
    /// history too, under the feature `purpose` is for.
    pub(super) fn ai_count(&mut self, profile: &str, purpose: &str, asked: usize, a: &AiAnswer) -> Option<u64> {
        let t = tokens_of(asked, a);
        let prices = self.prefs.ai.profile(profile).and_then(|p| p.prices);
        let cost = prices.map(|p| p.cost(t));
        let counted = prices.map_or(t.read.saturating_add(t.written), |p| p.counted(t));
        let (month, day) = (self.this_month(), self.this_day());
        let u = &mut self.ai.usage;
        if u.month != month {
            u.month = month;
            u.tokens.clear();
            u.cost.clear();
            u.cache_read.clear();
            u.cache_written.clear();
        }
        if u.day != day {
            u.day = day;
            u.today.clear();
            u.cost_today.clear();
        }
        add(&mut [&mut u.tokens, &mut u.today], profile, counted);
        if let Some(c) = cost {
            add(&mut [&mut u.cost, &mut u.cost_today], profile, c);
        }
        if t.cache_read > 0 {
            add(&mut [&mut u.cache_read], profile, t.cache_read);
        }
        if t.cache_written > 0 {
            add(&mut [&mut u.cache_written], profile, t.cache_written);
        }
        let used = Used { asks: 1, tokens: t.read.saturating_add(t.written), cached: t.cache_read, cost: cost.unwrap_or(0) };
        history::record(&mut u.history, day, profile, AiFeature::of_purpose(purpose), used);
        self.ai.usage_changed = true;
        cost
    }

    /// What each profile used, as the last run left it: a damaged file is set aside, and the
    /// count begins again.
    pub(crate) fn load_ai_usage(&mut self) {
        let Some(store) = self.store.clone() else { return };
        match store.load_doc::<AiUsage>(AI_USAGE_DOC) {
            Ok(u) => self.ai.usage = u,
            Err(e) => log::warn!("what MailCraft's AI used this month couldn't be read: {e}"),
        }
    }

    /// What each profile used, saved once it changed.
    pub(crate) fn save_ai_usage(&mut self) {
        if !std::mem::take(&mut self.ai.usage_changed) {
            return;
        }
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(AI_USAGE_DOC, &self.ai.usage)
        {
            log::warn!("what MailCraft's AI used this month couldn't be saved: {e}");
        }
    }
}

/// The tokens of answer `a` to a question of `asked` bytes: as its server counted them, or a
/// token for every [`BYTES_A_TOKEN`] where it didn't; what came from the cache and went into
/// it never more than it read.
fn tokens_of(asked: usize, a: &AiAnswer) -> AiTokens {
    let bytes = |n: usize| u64::try_from(n).unwrap_or(u64::MAX).div_ceil(BYTES_A_TOKEN);
    let answered = a.text.len().saturating_add(a.thinking.len());
    let read = a.input_tokens.unwrap_or_else(|| bytes(asked));
    let cache_read = a.cache_read_tokens.unwrap_or(0).min(read);
    let cache_written = a.cache_write_tokens.unwrap_or(0).min(read.saturating_sub(cache_read));
    AiTokens { read, cache_read, cache_written, written: a.output_tokens.unwrap_or_else(|| bytes(answered)) }
}

/// `n` added to `profile`'s count in each of `maps`.
fn add(maps: &mut [&mut BTreeMap<String, u64>], profile: &str, n: u64) {
    for m in maps.iter_mut() {
        let count = m.entry(profile.to_string()).or_insert(0);
        *count = count.saturating_add(n);
    }
}
