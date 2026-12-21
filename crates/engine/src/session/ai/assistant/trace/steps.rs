//! A reply's steps, for the record to show it step by step: each question to the model (which
//! model, how long it took, the tokens read, from its cache and written, what it cost, how it
//! went) and the tools its answer called, each by name with the shape of what it was given
//! (each argument's name, kind and size: never its value) and the size of what it gave back,
//! and how long the tools and the person's decisions took before the next question.

use mailcraft_model::{AiAnswer, AiToolCall};
use serde_json::Value;

use super::*;

/// The most steps a record keeps (a reply takes [`STEPS_MOST`], one in a browser
/// [`BROWSER_STEPS_MOST`], and fallbacks ask again).
const STEPS_KEPT: usize = 96;
/// The most arguments a tool's shape names, and the longest name kept.
const ARGS_KEPT: usize = 16;
const ARG_NAME_MOST: usize = 40;
/// The most tools a step names.
const STEP_TOOLS_KEPT: usize = 32;
/// The longest tool name kept.
const TOOL_NAME_MOST: usize = 64;

/// How a step's question went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepOutcome {
    /// Sent, its answer still to come.
    #[default]
    Asked,
    /// Answered with tools to call.
    Called,
    /// Answered without calling a tool.
    Answered,
    /// It failed, or another model was asked instead.
    Failed,
}

/// One argument a tool was given: its name, the kind of its value and its size in bytes (as
/// JSON), never the value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ArgShape {
    /// Its name, as the tool's schema names it; `?` for one that isn't a plain name.
    pub name: String,
    /// `text`, `number`, `bool`, `list`, `object` or `null`.
    pub kind: String,
    pub size: u64,
    /// A list's items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<u64>,
}

/// One step of a reply: a question to the model, and the tools its answer called.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TraceStep {
    /// When its question was sent, and its answer came (Unix seconds).
    pub at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered: Option<i64>,
    /// The profile asked, by its name then, and its model.
    pub profile: String,
    pub model: String,
    /// How long the question took, from sending it to its answer's end, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub millis: Option<u64>,
    /// Tokens read (of them, those from the server's cache) and written.
    pub read: u64,
    pub cached: u64,
    pub written: u64,
    /// What it cost, in millionths, where the model's prices are known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<u64>,
    pub outcome: StepOutcome,
    /// The tools its answer called.
    pub tools: Vec<TraceTool>,
    /// From its answer to the next question: the tools' work and the person's decisions, in
    /// seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools_seconds: Option<i64>,
}

/// A value's kind, as the shape says it.
fn kind(v: &Value) -> &'static str {
    match v {
        Value::String(_) => "text",
        Value::Number(_) => "number",
        Value::Bool(_) => "bool",
        Value::Array(_) => "list",
        Value::Object(_) => "object",
        Value::Null => "null",
    }
}

/// `name` as the record keeps it: a plain name (letters, digits, `_`, `-`, `.`, as tools and
/// their arguments are named) of at most `most` bytes, else `?`. What a model calls is its own
/// to say, and a name it made up may be words of the mail it read.
fn plain(name: &str, most: usize) -> String {
    let ok = !name.is_empty() && name.len() <= most && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if ok { name.to_string() } else { "?".into() }
}

/// A tool's name, as the record keeps it ([`plain`]).
pub(super) fn tool_named(name: &str) -> String {
    plain(name, TOOL_NAME_MOST)
}

/// The shape of what a tool was given: its arguments' names, kinds and sizes.
pub(crate) fn shape(input: &Value) -> Vec<ArgShape> {
    let Value::Object(map) = input else { return Vec::new() };
    map.iter()
        .take(ARGS_KEPT)
        .map(|(k, v)| ArgShape {
            name: plain(k, ARG_NAME_MOST),
            kind: kind(v).into(),
            size: u64::try_from(v.to_string().len()).unwrap_or(u64::MAX),
            items: v.as_array().map(|a| u64::try_from(a.len()).unwrap_or(u64::MAX)),
        })
        .collect()
}

impl ReplyTrace {
    /// A question sent at `now` to `profile`: the step before it, if its answer never came, failed
    /// (another model is asked instead); if it came, its tools took until now.
    pub(super) fn step_asked(&mut self, profile: &AiProfile, now: i64) {
        if let Some(last) = self.step_records.last_mut() {
            match last.answered {
                None => last.outcome = StepOutcome::Failed,
                Some(at) if last.tools_seconds.is_none() => last.tools_seconds = Some(now.saturating_sub(at).max(0)),
                Some(_) => {}
            }
        }
        if self.step_records.len() >= STEPS_KEPT {
            self.step_records_more = self.step_records_more.saturating_add(1);
            return;
        }
        self.step_records.push(TraceStep { at: now, profile: profile.name.clone(), model: profile.endpoint.model.clone(), ..TraceStep::default() });
    }

    /// The step's answer `a` came at `now`, read `read` and wrote `written` tokens, cost `cost`,
    /// calling `calls` (by the ids the chat gave them).
    pub(super) fn step_answered(&mut self, a: &AiAnswer, calls: &[AiToolCall], counted: (u64, u64, Option<u64>), now: i64) {
        let Some(step) = self.step_records.last_mut().filter(|s| s.answered.is_none()) else { return };
        let (read, written, cost) = counted;
        step.answered = Some(now);
        step.millis = a.millis;
        step.read = read;
        step.written = written;
        step.cached = a.cache_read_tokens.unwrap_or(0).min(read);
        step.cost = cost;
        step.outcome = if calls.is_empty() { StepOutcome::Answered } else { StepOutcome::Called };
        step.tools = calls
            .iter()
            .take(STEP_TOOLS_KEPT)
            .map(|c| TraceTool { tool: tool_named(&c.name), state: RunState::Waiting, call: c.id.clone(), args: shape(&c.input), result: 0 })
            .collect();
    }

    /// The reply ended at `now`: how each tool went, and what it gave back, taken from the
    /// chat's runs `mine`; a script's own calls go under the step that called the script. A
    /// question still waiting failed.
    pub(super) fn steps_ended(&mut self, chat: &Chat, mine: &[ToolRun], now: i64) {
        let given = |call: &str| {
            chat.turns.iter().flat_map(|t| t.turn.results.iter()).find(|r| r.id == call).map(|r| u64::try_from(r.content.len()).unwrap_or(u64::MAX))
        };
        for run in mine {
            let owner = run.part_of.as_deref().unwrap_or(&run.call);
            let Some(step) = self.step_records.iter_mut().find(|s| s.tools.iter().any(|t| t.call == owner)) else { continue };
            let result = given(&run.call).unwrap_or_else(|| u64::try_from(run.result.len()).unwrap_or(u64::MAX));
            let full = step.tools.len() >= STEP_TOOLS_KEPT;
            match step.tools.iter_mut().find(|t| t.call == run.call) {
                Some(t) => {
                    t.state = run.state;
                    t.result = result;
                }
                None if !full => step.tools.push(TraceTool {
                    tool: tool_named(&run.tool),
                    state: run.state,
                    call: run.call.clone(),
                    args: shape(&run.input),
                    result,
                }),
                None => {}
            }
        }
        if let Some(last) = self.step_records.last_mut() {
            match last.answered {
                None => last.outcome = StepOutcome::Failed,
                Some(at) if last.tools_seconds.is_none() && !last.tools.is_empty() => last.tools_seconds = Some(now.saturating_sub(at).max(0)),
                Some(_) => {}
            }
        }
    }
}
