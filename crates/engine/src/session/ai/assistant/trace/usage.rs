//! What one reply used, summed up for its usage detail (fork issue 193): the model profile last
//! asked and where it is, the tokens it read and wrote and what they cost where its model's
//! prices are known, how it stands against what a reply may cost, how long it worked and how
//! long it waited on the person, and each time another model was asked in place of the one
//! wanted, with why.
//!
//! A helper's tokens and cost are in its parent's reply already (`helpers/spending.rs`): the
//! summary gives the reply's own figures and says how many helpers they include, and nothing
//! adds a helper's again.

use super::*;

/// The most fallbacks a record keeps.
const FALLBACKS_KEPT: usize = 8;

/// Why another model was asked in place of the one wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FallbackCause {
    /// Its question failed, or no answer came.
    Failed,
    /// Its provider refused the question as more than its window holds.
    ContextFull,
    /// It had used its budget.
    OverBudget,
    /// The chat holds mail that may not go to it.
    MailNotAllowed,
}

/// Another model asked in place of the one wanted: both by their profiles' names then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFallback {
    pub from: String,
    pub to: String,
    pub cause: FallbackCause,
}

/// How a reply stands against what one may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapStatus {
    /// It stopped at this limit.
    Reached(Limit),
    /// Its model's profile allows a reply this much, in millionths: it's within it.
    Within { most: u64 },
    /// A helper's: held to the limits of the reply it works for, not to its own.
    OfParent,
    /// Its model's profile sets no cost for a reply (its tokens and its time are always held).
    NoCostCap,
}

/// What one reply used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunUsage {
    /// The model profile last asked, by its name then, its model, and its server's host
    /// (empty in a record kept before the host was).
    pub profile: String,
    pub model: String,
    pub server: String,
    /// Tokens read and written, its helpers' among them.
    pub read: u64,
    pub written: u64,
    /// What they cost, in millionths, where the model's prices are known; its helpers' too.
    pub cost: Option<u64>,
    pub cap: CapStatus,
    /// Seconds it worked, and seconds it waited on the person to decide what it proposed.
    pub active: i64,
    pub waited: i64,
    pub fallbacks: Vec<ModelFallback>,
    /// How many helpers it started: their tokens and cost are counted in its own.
    pub helpers: usize,
}

impl ReplyTrace {
    /// Since when it has waited on the person, once its model answered: that answer, or the
    /// person's last decision after it. (What its tools did after the answer is counted with
    /// the wait: the record doesn't say when they ended.)
    fn waits_from(&self) -> Option<i64> {
        (self.heard > 0).then(|| self.heard.max(self.since))
    }

    /// The person decided something at `now`: it waited on them until then.
    pub(super) fn waited_until(&mut self, now: i64) {
        if let Some(from) = self.waits_from() {
            self.waited = self.waited.saturating_add(now.saturating_sub(from).max(0));
        }
    }
}

impl Traces {
    /// Chat `chat`'s reply asks `to` in place of `from`, for `cause`: kept once.
    pub(in crate::session::ai::assistant) fn fell_back(&mut self, chat: &str, from: &str, to: &str, cause: FallbackCause) {
        let Some(r) = self.going(chat) else { return };
        let fallback = ModelFallback { from: from.to_string(), to: to.to_string(), cause };
        if from == to || r.fallbacks.contains(&fallback) || r.fallbacks.len() >= FALLBACKS_KEPT {
            return;
        }
        r.fallbacks.push(fallback);
        self.changed = true;
    }

    /// Chat `chat`'s question failed, and `to` is asked in place of the model last asked.
    pub(in crate::session::ai::assistant) fn failed_over(&mut self, chat: &str, to: &str) {
        let Some(r) = self.going(chat) else { return };
        let refused = r.context.as_ref().is_some_and(|c| c.provider_context_full);
        let cause = if refused { FallbackCause::ContextFull } else { FallbackCause::Failed };
        let from = r.profile.clone();
        self.fell_back(chat, &from, to, cause);
    }
}

impl Session {
    /// The reply of chat `chat` whose model made call `call`, as far as its steps were kept;
    /// else the chat's reply going now, which a call not yet in a step is of.
    pub fn trace_of_call(&self, chat: &str, call: &str) -> Option<&ReplyTrace> {
        let made = |r: &&ReplyTrace| r.chat == chat && r.step_records.iter().any(|step| step.tools.iter().any(|t| t.call == call));
        let replies = &self.ai.assistant.traces.replies;
        replies.iter().rev().find(made).or_else(|| self.latest_chat_trace(chat).filter(|r| r.end == TraceEnd::Going))
    }

    /// What reply `r` used, as its usage detail says it: read only.
    pub fn run_usage(&self, r: &ReplyTrace) -> RunUsage {
        let now = self.clock.now;
        let going = r.end == TraceEnd::Going;
        // Waiting still: counted up to now.
        let waiting = going && self.ai.assistant.chat(&r.chat).is_some_and(Chat::waits_on_person);
        let still = if waiting { r.waits_from().map_or(0, |from| now.saturating_sub(from).max(0)) } else { 0 };
        let waited = r.waited.saturating_add(still);
        let ended = if going { now } else { r.ended.unwrap_or(r.began) };
        let active = ended.saturating_sub(r.began).saturating_sub(waited).max(0);
        let most = self.prefs.ai.profiles.iter().find(|p| p.name == r.profile).and_then(|p| p.spend_reply);
        let cap = match (r.limit, r.parent.is_some(), most) {
            (Some(limit), _, _) => CapStatus::Reached(limit),
            (None, true, _) => CapStatus::OfParent,
            (None, false, Some(most)) => CapStatus::Within { most },
            (None, false, None) => CapStatus::NoCostCap,
        };
        RunUsage {
            profile: r.profile.clone(),
            model: r.model.clone(),
            server: r.server.clone(),
            read: r.read,
            written: r.written,
            cost: r.cost,
            cap,
            active,
            waited,
            fallbacks: r.fallbacks.clone(),
            helpers: r.helpers.len(),
        }
    }
}
