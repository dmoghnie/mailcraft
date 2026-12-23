//! What MailCraft's AI used, day by day, kept beside the budgets in `ai-usage.json`: for each
//! day, model profile and feature (what the question was for, [`AiFeature`]), how many
//! questions, the tokens (those a server read from its cache too) and what they cost where the
//! model's prices are known. The last [`HISTORY_MONTHS`] months are kept; AI settings ›
//! Spending shows them by model, by feature, and by day or month ([`Session::ai_usage_report`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Session;

/// What a question of a chat an automation began is recorded as being for.
pub(crate) const AUTOMATION_PURPOSE: &str = "automation";
/// What a question of a helper is recorded as being for: one the person's chat started, and one
/// an automation's chat started. Each counts with its parent's feature.
pub(crate) const HELPER_PURPOSE: &str = "assistant helper";
pub(crate) const AUTOMATION_HELPER_PURPOSE: &str = "automation helper";

/// Every purpose a question MailCraft asks is recorded with, as the record keeps it: the
/// window shows each by a label of its own, in its language. One the `ai.ask` command was given
/// (an outside agent's), and an MCP server's sampling (`MCP sampling for` and its name), are
/// shown as they came.
pub const AI_PURPOSES: [&str; 37] = [
    "assistant",
    HELPER_PURPOSE,
    "assistant pictures",
    "assistant summary",
    "assistant script",
    AUTOMATION_PURPOSE,
    AUTOMATION_HELPER_PURPOSE,
    "needs me",
    "triage",
    "spam check",
    "spam check: likeness to Junk",
    "writing a rule",
    "a rule's question",
    "writing",
    "drafting a reply",
    "writing style",
    "summary",
    "translation",
    "facts",
    "attachment",
    "digest",
    "search by meaning",
    "memory",
    "commitments",
    "MCP tool",
    "chrome tab",
    "chrome download",
    "chrome upload",
    "save to folder",
    "index documents",
    "file as message",
    "web search",
    "web page",
    "script browser",
    "script HTTP",
    "test",
    "question",
];

/// How many months back the history goes, this one too.
pub const HISTORY_MONTHS: i64 = 13;
/// The most rows kept, the newest: a day's for each profile and feature.
const ROWS_MOST: usize = 40_000;

/// What a question was for, as the spending is told apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiFeature {
    /// The assistant's chats.
    Chat,
    /// The assistant's chats an automation began.
    Automations,
    /// Questions a script in a chat asked of its own.
    Scripts,
    /// Needs me and the suggestions for arriving mail.
    Triage,
    /// The spam check of a mailbox.
    SpamSweep,
    /// Rules written in words, and the questions a rule asks.
    Rules,
    /// Writing and rewriting, drafted replies, learning the person's style.
    Writing,
    /// Summaries, translations, what's to act on, what's in a file.
    Reading,
    Digest,
    /// Search by meaning: embedding the mail, what memory keeps, and the questions.
    Meaning,
    /// Tests, questions asked by command, MCP tools.
    #[default]
    Other,
}

impl AiFeature {
    pub const ALL: [AiFeature; 11] = [
        AiFeature::Chat,
        AiFeature::Automations,
        AiFeature::Scripts,
        AiFeature::Triage,
        AiFeature::SpamSweep,
        AiFeature::Rules,
        AiFeature::Writing,
        AiFeature::Reading,
        AiFeature::Digest,
        AiFeature::Meaning,
        AiFeature::Other,
    ];

    /// The feature a question recorded as being for `purpose` belongs to.
    pub fn of_purpose(purpose: &str) -> AiFeature {
        match purpose {
            // The chat's questions, its helpers', and those it asks the model for pictures
            // (`tools/seeing.rs`).
            "assistant" | HELPER_PURPOSE | "assistant pictures" => AiFeature::Chat,
            AUTOMATION_PURPOSE | AUTOMATION_HELPER_PURPOSE => AiFeature::Automations,
            "assistant script" => AiFeature::Scripts,
            "needs me" | "triage" => AiFeature::Triage,
            p if p.starts_with("spam check") => AiFeature::SpamSweep,
            "writing a rule" | "a rule's question" => AiFeature::Rules,
            "writing" | "drafting a reply" | "writing style" => AiFeature::Writing,
            "summary" | "translation" | "facts" | "attachment" => AiFeature::Reading,
            "digest" => AiFeature::Digest,
            // Embedding what memory keeps, and a recall's question (`memory/vectors.rs`).
            "search by meaning" | "memory" => AiFeature::Meaning,
            _ => AiFeature::Other,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            AiFeature::Chat => "chat",
            AiFeature::Automations => "automations",
            AiFeature::Scripts => "scripts",
            AiFeature::Triage => "triage",
            AiFeature::SpamSweep => "spamSweep",
            AiFeature::Rules => "rules",
            AiFeature::Writing => "writing",
            AiFeature::Reading => "reading",
            AiFeature::Digest => "digest",
            AiFeature::Meaning => "meaning",
            AiFeature::Other => "other",
        }
    }
}

/// What one profile used for one feature on one day.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UsageDay {
    /// Year × 10000 + month × 100 + day, in local time.
    pub day: i64,
    /// The profile, by id.
    pub profile: String,
    pub feature: AiFeature,
    #[serde(flatten)]
    pub used: Used,
}

/// Questions, tokens and cost, added up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Used {
    pub asks: u64,
    /// Read and written, as the server counted them (estimated where it didn't).
    pub tokens: u64,
    /// Of those read, the ones the server took from its cache.
    pub cached: u64,
    /// In millionths of the currency the prices are in, where they're known.
    pub cost: u64,
}

impl Used {
    fn add(&mut self, other: Used) {
        self.asks = self.asks.saturating_add(other.asks);
        self.tokens = self.tokens.saturating_add(other.tokens);
        self.cached = self.cached.saturating_add(other.cached);
        self.cost = self.cost.saturating_add(other.cost);
    }
}

/// The time a report covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageRange {
    Today,
    /// This month, by day.
    Month,
    /// The months kept, by month.
    Year,
}

impl UsageRange {
    pub fn from_code(s: &str) -> Option<UsageRange> {
        match s {
            "today" => Some(UsageRange::Today),
            "month" => Some(UsageRange::Month),
            "year" => Some(UsageRange::Year),
            _ => None,
        }
    }
}

/// What was used over a range: in all, by profile (id), by feature, and by day (`Month`, as
/// days are counted) or month (`Year`, year × 100 + month), the oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    pub all: Used,
    pub profiles: BTreeMap<String, Used>,
    pub features: BTreeMap<AiFeature, Used>,
    pub times: Vec<(i64, Used)>,
}

/// Month `day` is in, as months are counted since the year 0.
fn month_of(day: i64) -> i64 {
    let (y, m) = (day / 10_000, (day / 100) % 100);
    y.saturating_mul(12).saturating_add(m).saturating_sub(1)
}

/// What `profile` used for `feature` on `day` added to `rows`; those older than the months kept,
/// and the oldest past the most kept, go.
pub(super) fn record(rows: &mut Vec<UsageDay>, day: i64, profile: &str, feature: AiFeature, used: Used) {
    match rows.iter_mut().rev().find(|r| r.day == day && r.feature == feature && r.profile == profile) {
        Some(r) => r.used.add(used),
        None => rows.push(UsageDay { day, profile: profile.to_string(), feature, used }),
    }
    let oldest = month_of(day).saturating_sub(HISTORY_MONTHS - 1);
    rows.retain(|r| month_of(r.day) >= oldest);
    let skip = rows.len().saturating_sub(ROWS_MOST);
    rows.drain(..skip);
}

impl Session {
    /// What MailCraft's AI used over `range`, from the history kept.
    pub fn ai_usage_report(&self, range: UsageRange) -> UsageReport {
        let today = self.this_day();
        let (month, oldest) = (today / 100, month_of(today).saturating_sub(HISTORY_MONTHS - 1));
        let mut report = UsageReport::default();
        let mut times: BTreeMap<i64, Used> = BTreeMap::new();
        for r in &self.ai.usage.history {
            let (inside, time) = match range {
                UsageRange::Today => (r.day == today, r.day),
                UsageRange::Month => (r.day / 100 == month, r.day),
                UsageRange::Year => (month_of(r.day) >= oldest && r.day <= today, r.day / 100),
            };
            if !inside {
                continue;
            }
            report.all.add(r.used);
            report.profiles.entry(r.profile.clone()).or_default().add(r.used);
            report.features.entry(r.feature).or_default().add(r.used);
            times.entry(time).or_default().add(r.used);
        }
        report.times = times.into_iter().collect();
        report
    }
}
