//! A record of each reply of the assistant: from what the person said (or Try again) until the
//! model answers without calling a tool, fails, is stopped or reaches a limit. It keeps how it
//! went, never what was said: when, which model, how many questions and steps, the tools called
//! by name and how each went, the tokens read and written, and what they cost where the models'
//! prices are known; and each step ([`steps`]): its question's model, time, tokens and cost, and
//! the shape and size of what its tools were given and gave back. Kept in `ai-trace.json`, the
//! newest [`TRACES_MOST`] of the last [`TRACE_DAYS`] days; shown on request (`ai.trace`).
//!
//! A reply is also held to limits of its own, beside [`STEPS_MOST`]: [`REPLY_TOKENS_MOST`]
//! tokens, the time its model's profile allows a reply since the person last said or decided
//! something ([`AiProfile::reply_seconds`]), and the cost it allows one (`spend_reply`). Past one, it stops as when its
//! steps run out, and says so.

use mailcraft_model::{AiAnswer, AiToolCall};

use crate::Session;

use super::*;

mod steps;
mod usage;

#[cfg(test)]
pub(crate) use steps::shape;
pub use steps::{ArgShape, StepOutcome, TraceStep};
pub use usage::{CapStatus, FallbackCause, ModelFallback, RunUsage};

pub(crate) const TRACE_DOC: &str = "ai-trace.json";
/// The most replies kept, the newest.
pub const TRACES_MOST: usize = 500;
/// How long a reply's record is kept, in days.
pub const TRACE_DAYS: i64 = 30;
/// The most tokens one reply reads and writes, over all its questions (each step sends the
/// chat again): a few dozen long messages read, many times over.
pub const REPLY_TOKENS_MOST: u64 = 2_000_000;
/// The longest one reply goes on by itself, in seconds, since the person last said or decided
/// something in it, unless its model's profile says: with a cloud provider's model; and with
/// one on this computer or its network, slower.
pub const REPLY_SECONDS_MOST: i64 = 15 * 60;
pub const REPLY_SECONDS_LOCAL: i64 = 30 * 60;
/// The most tools a record names; past it, the count alone.
const TOOLS_KEPT: usize = 200;
/// Bytes a token is taken for, where a server doesn't count them (as the budget counts).
const BYTES_A_TOKEN: u64 = 3;
const DAY: i64 = 86_400;

/// How a reply ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TraceEnd {
    /// Still going, or waiting for the person to decide what it proposed.
    #[default]
    Going,
    /// The model answered without calling a tool.
    Answered,
    /// A question to the model failed, or couldn't be asked.
    Failed,
    /// The request could not fit the configured model window after trimming.
    ContextFull,
    /// The provider refused the fitted request because its context window was exceeded.
    ProviderContextFull,
    /// The person stopped it.
    Stopped,
    /// It reached a limit: [`ReplyTrace::limit`] says which.
    Limit,
    /// Something else was said in the chat before it ended, or MailCraft closed.
    Left,
}

/// A limit a reply reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Limit {
    Steps,
    Tokens,
    Time,
    /// What its model's profile allows a reply to cost.
    Money,
}

impl Limit {
    /// Why it stopped, said to the model and the person: "after …"; `steps` are the most its
    /// chat takes, and `seconds` the time its model's profile allows a reply.
    pub(super) fn said(self, steps: u32, seconds: i64) -> String {
        match self {
            Limit::Steps => format!("{steps} steps"),
            Limit::Tokens => format!("using {REPLY_TOKENS_MOST} tokens"),
            Limit::Time => format!("{} minutes", seconds / 60),
            Limit::Money => "costing what its model may cost for one reply".into(),
        }
    }
}

/// What an answer cost, in millionths (none: its model's prices aren't known), and what the
/// profile that gave it allows a reply: its cost, and its time in seconds.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub(crate) cost: Option<u64>,
    pub(crate) cost_most: Option<u64>,
    pub(crate) seconds_most: i64,
}

impl Bounds {
    /// An answer's, by `profile`, having cost `cost`.
    pub(crate) fn of(profile: Option<&AiProfile>, cost: Option<u64>) -> Bounds {
        Bounds { cost, cost_most: profile.and_then(|p| p.spend_reply), seconds_most: profile.map_or(REPLY_SECONDS_MOST, AiProfile::reply_seconds) }
    }
}

/// One tool a reply called, by name, and how it went; in a step, the shape of what it was given
/// and the size of what it gave back, in bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceTool {
    pub tool: String,
    pub state: RunState,
    /// The call it answers, as the chat named it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub call: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<ArgShape>,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub result: u64,
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

/// One reply, as it went.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReplyTrace {
    /// Its chat, by id.
    pub chat: String,
    /// When it began, and ended (Unix seconds); not ended while it's going.
    pub began: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<i64>,
    /// The model profile last asked, by its name then, and its model.
    pub profile: String,
    pub model: String,
    /// Questions to the model, and steps (answers with tool calls).
    pub asks: u32,
    pub steps: u32,
    /// Tokens read and written, as the server counted them (estimated where it didn't).
    pub read: u64,
    pub written: u64,
    /// Context of the most recent model request in this reply. Absent in older records.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<RequestContext>,
    /// Earlier requests in this reply, ordered by dispatch.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub previous_requests: Vec<RequestContext>,
    /// What its answers cost, in millionths of the currency, where the model's prices are known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<u64>,
    /// The tools called, in order, and how many past those named.
    pub tools: Vec<TraceTool>,
    #[serde(skip_serializing_if = "is_zero")]
    pub tools_more: usize,
    /// Each step, in order, and how many past those kept.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub step_records: Vec<TraceStep>,
    #[serde(skip_serializing_if = "is_zero")]
    pub step_records_more: usize,
    pub end: TraceEnd,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<Limit>,
    /// A helper's reply: the chat whose `delegate` call started it, and that call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_call: Option<String>,
    /// The helpers this reply started, by chat: their replies count in its own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub helpers: Vec<String>,
    /// Where the model last asked is: its server's host (none in a record kept before it was).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server: String,
    /// How long it waited on the person to decide what it proposed, in seconds.
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub waited: i64,
    /// Each time another model was asked in place of the one wanted, and why (`usage`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<ModelFallback>,
    /// Where the chat's tool runs stood as it began: those after it are its.
    #[serde(skip)]
    from: usize,
    /// When its model last answered.
    #[serde(skip)]
    heard: i64,
    /// When the person last said or decided something in it.
    #[serde(skip)]
    since: i64,
}

/// Counts for one fitted model request. A server count is available only after it replies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestContext {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub profile: String,
    #[serde(default)]
    pub remaining: Option<u64>,
    #[serde(default)]
    pub shortened_results: usize,
    #[serde(default)]
    pub provider_context_full: bool,
    #[serde(default)]
    pub output_cut: bool,
    pub window: u32,
    pub output_reserve: u32,
    pub estimated_input: u64,
    pub reported_input: Option<u64>,
    #[serde(default)]
    pub turns_omitted: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn is_zero_i64(n: &i64) -> bool {
    *n == 0
}

/// The records kept, and whether they changed since saved.
#[derive(Debug, Default)]
pub(crate) struct Traces {
    replies: Vec<ReplyTrace>,
    changed: bool,
    /// The file couldn't be read: it isn't written over.
    unread: bool,
}

/// What a reply going now has used: its tokens read and written, and both together, when its
/// time goes from, and what it cost where its model's prices are known.
#[derive(Clone, Copy, Debug)]
pub(super) struct Used {
    pub(super) read: u64,
    pub(super) written: u64,
    pub(super) tokens: u64,
    pub(super) since: i64,
    pub(super) cost: Option<u64>,
}

impl Traces {
    /// Chat `chat`'s reply going now, if one is.
    fn going(&mut self, chat: &str) -> Option<&mut ReplyTrace> {
        self.replies.iter_mut().rev().find(|r| r.chat == chat && r.end == TraceEnd::Going)
    }

    /// What chat `chat`'s reply going now has used, if one is going.
    pub(super) fn used(&self, chat: &str) -> Option<Used> {
        let r = self.replies.iter().rev().find(|r| r.chat == chat && r.end == TraceEnd::Going)?;
        Some(Used { read: r.read, written: r.written, tokens: r.read.saturating_add(r.written), since: r.since, cost: r.cost })
    }

    /// What a question asked for chat `chat` read, wrote and cost (summing up its start, a
    /// server's, a helper's answer) counted with its reply going now.
    pub(super) fn add_used(&mut self, chat: &str, read: u64, written: u64, cost: Option<u64>) {
        let Some(r) = self.going(chat) else { return };
        r.read = r.read.saturating_add(read);
        r.written = r.written.saturating_add(written);
        if let Some(c) = cost {
            r.cost = Some(r.cost.unwrap_or(0).saturating_add(c));
        }
        self.changed = true;
    }

    /// A reply of `chat` begun at `now`: one still going there is left. The oldest go.
    pub(super) fn begin(&mut self, chat: &Chat, now: i64) {
        self.end(chat, TraceEnd::Left, None, now);
        let helper = chat.helper.as_ref();
        // A helper's reply is listed in its parent's, which it counts in.
        if let Some(r) = helper.and_then(|h| self.going(&h.parent))
            && !r.helpers.contains(&chat.id)
            && r.helpers.len() < TOOLS_KEPT
        {
            r.helpers.push(chat.id.clone());
        }
        self.replies.push(ReplyTrace {
            chat: chat.id.clone(),
            began: now,
            from: chat.runs.len(),
            since: now,
            parent: helper.map(|h| h.parent.clone()),
            parent_call: helper.map(|h| h.call.clone()),
            ..ReplyTrace::default()
        });
        let before = now.saturating_sub(TRACE_DAYS.saturating_mul(DAY));
        self.replies.retain(|r| r.began >= before);
        let skip = self.replies.len().saturating_sub(TRACES_MOST);
        self.replies.drain(..skip);
        self.changed = true;
    }

    /// Chat `chat`'s reply asked `profile` again.
    pub(super) fn ask(
        &mut self,
        chat: &str,
        profile: &AiProfile,
        estimated_input: u64,
        output_reserve: u32,
        turns_omitted: usize,
        shortened_results: usize,
        now: i64,
    ) {
        let Some(r) = self.going(chat) else { return };
        r.step_asked(profile, now);
        r.asks = r.asks.saturating_add(1);
        r.profile.clone_from(&profile.name);
        r.model.clone_from(&profile.endpoint.model);
        r.server = crate::session::ai::ai_server(&profile.endpoint.url);
        if let Some(previous) = r.context.take() {
            // Cap history even if a configured fallback chain is unusually long.
            if r.previous_requests.len() >= TOOLS_KEPT {
                r.previous_requests.remove(0);
            }
            r.previous_requests.push(previous);
        }
        let remaining = Some(u64::from(profile.takes_in()).saturating_sub(u64::from(output_reserve)).saturating_sub(estimated_input));
        r.context = Some(RequestContext {
            profile: profile.name.clone(),
            model: profile.endpoint.model.clone(),
            shortened_results,
            remaining,
            output_cut: false,
            provider_context_full: false,
            window: profile.takes_in(),
            output_reserve,
            estimated_input,
            reported_input: None,
            turns_omitted,
        });
        self.changed = true;
    }

    pub(crate) fn provider_context_full(&mut self, chat: &str) {
        if let Some(context) = self.going(chat).and_then(|r| r.context.as_mut()) {
            context.provider_context_full = true;
            self.changed = true;
        }
    }

    /// The person decided something in chat `chat`'s reply at `now`: its time goes from then.
    pub(super) fn decided(&mut self, chat: &str, now: i64) {
        if let Some(r) = self.going(chat) {
            // It waited on them until now (`usage`).
            r.waited_until(now);
            r.since = now;
            self.changed = true;
        }
    }

    /// Chat `chat`'s reply answered at `now` with `a`, calling `calls` (as the chat named them):
    /// `asked` is the question's tokens as estimated, for a server that doesn't count them;
    /// `bounds` what the answer cost, and what the profile that gave it allows a reply. The limit
    /// it's past now, if one.
    pub(super) fn answered(&mut self, chat: &str, asked: Option<u64>, a: &AiAnswer, calls: &[AiToolCall], bounds: Bounds, now: i64) -> Option<Limit> {
        let answered = u64::try_from(a.text.len().saturating_add(a.thinking.len())).unwrap_or(u64::MAX);
        let read = a.input_tokens.or(asked).unwrap_or(0);
        let written = a.output_tokens.unwrap_or_else(|| answered.div_ceil(BYTES_A_TOKEN));
        let r = self.going(chat)?;
        if let Some(context) = &mut r.context {
            context.reported_input = a.input_tokens;
            context.output_cut = a.cut;
            // A server that reuses what it read before counts only what's new: the estimate then.
            let taken = read.max(context.estimated_input);
            context.remaining = Some(u64::from(context.window).saturating_sub(u64::from(context.output_reserve)).saturating_sub(taken));
        }
        r.step_answered(a, calls, (read, written, bounds.cost), now);
        r.heard = now;
        r.read = r.read.saturating_add(read);
        r.written = r.written.saturating_add(written);
        if !calls.is_empty() {
            r.steps = r.steps.saturating_add(1);
        }
        if let Some(c) = bounds.cost {
            r.cost = Some(r.cost.unwrap_or(0).saturating_add(c));
        }
        let over = if r.read.saturating_add(r.written) > REPLY_TOKENS_MOST {
            Some(Limit::Tokens)
        } else if now.saturating_sub(r.since) > bounds.seconds_most {
            Some(Limit::Time)
        } else if bounds.cost_most.is_some_and(|most| r.cost.unwrap_or(0) >= most) {
            Some(Limit::Money)
        } else {
            None
        };
        self.changed = true;
        over
    }

    /// Chat `chat`'s reply ended at `now`, as `end` says: the tools it called taken from the
    /// chat, by name and how each went.
    pub(super) fn end(&mut self, chat: &Chat, end: TraceEnd, limit: Option<Limit>, now: i64) {
        let Some(r) = self.going(&chat.id) else { return };
        let mine = chat.runs.get(r.from..).unwrap_or_default();
        r.tools = mine
            .iter()
            .take(TOOLS_KEPT)
            .map(|run| TraceTool { tool: steps::tool_named(&run.tool), state: run.state, call: String::new(), args: Vec::new(), result: 0 })
            .collect();
        r.tools_more = mine.len().saturating_sub(TOOLS_KEPT);
        r.steps_ended(chat, mine, now);
        r.end = end;
        r.ended = Some(now);
        r.limit = limit;
        self.changed = true;
    }
}

impl Session {
    /// The latest reply for the visible chat, including its active request.
    pub fn latest_chat_trace(&self, chat: &str) -> Option<&ReplyTrace> {
        self.ai.assistant.traces.replies.iter().rev().find(|r| r.chat == chat)
    }

    /// The reply of the helper that call `call` of chat `parent` started, once it began: its
    /// chat, model, steps and cost (`delegate`'s card in the window).
    pub fn helper_trace(&self, parent: &str, call: &str) -> Option<&ReplyTrace> {
        self.ai.assistant.traces.replies.iter().rev().find(|r| r.parent.as_deref() == Some(parent) && r.parent_call.as_deref() == Some(call))
    }

    /// What each chat's replies that began today cost, in millionths, by chat: only those with
    /// a reply whose model's prices are known. Read only: the Agents board says it.
    pub fn ai_cost_today_by_chat(&self) -> std::collections::HashMap<&str, u64> {
        let today = self.clock.local_day(self.clock.now);
        let mut by_chat = std::collections::HashMap::new();
        for r in self.ai.assistant.traces.replies.iter().filter(|r| self.clock.local_day(r.began) == today) {
            if let Some(cost) = r.cost {
                let sum: &mut u64 = by_chat.entry(r.chat.as_str()).or_default();
                *sum = sum.saturating_add(cost);
            }
        }
        by_chat
    }

    /// What chat `chat`'s replies that began at `since` or later cost, in millionths: those
    /// whose model's prices are known. An automation's run keeps it.
    pub(in crate::session::ai::assistant) fn chat_cost_since(&self, chat: &str, since: i64) -> u64 {
        let replies = self.ai.assistant.traces.replies.iter().filter(|r| r.chat == chat && r.began >= since);
        replies.filter_map(|r| r.cost).fold(0, u64::saturating_add)
    }

    /// The replies kept, newest first; of chat `chat` alone when named.
    pub fn ai_traces(&self, chat: Option<&str>) -> Vec<ReplyTrace> {
        self.ai.assistant.traces.replies.iter().rev().filter(|r| chat.is_none_or(|c| r.chat == c)).cloned().collect()
    }

    /// The records, as the last run left them: one going when MailCraft closed went no
    /// further. A damaged file is set aside, and never written over.
    pub(crate) fn load_traces(&mut self) {
        let Some(store) = self.store.clone() else { return };
        let t = &mut self.ai.assistant.traces;
        match store.load_doc::<Vec<ReplyTrace>>(TRACE_DOC) {
            Ok(replies) => {
                let skip = replies.len().saturating_sub(TRACES_MOST);
                t.replies = replies
                    .into_iter()
                    .skip(skip)
                    .map(|r| if r.end == TraceEnd::Going { ReplyTrace { end: TraceEnd::Left, ..r } } else { r })
                    .collect();
            }
            Err(e) => {
                log::warn!("the record of MailCraft's AI's replies couldn't be read: {e}");
                t.unread = true;
            }
        }
    }

    /// The records saved, once they changed.
    pub(crate) fn save_traces(&mut self) {
        let t = &mut self.ai.assistant.traces;
        if !std::mem::take(&mut t.changed) || t.unread {
            return;
        }
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(TRACE_DOC, &t.replies)
        {
            log::warn!("the record of MailCraft's AI's replies couldn't be saved: {e}");
        }
    }
}
