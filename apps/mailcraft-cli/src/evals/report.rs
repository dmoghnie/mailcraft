//! What an eval run came to: a line for each question, the totals, and how it compares with an
//! earlier run kept as JSON (`MAILCRAFT_EVAL_OUT`, then `MAILCRAFT_EVAL_BASELINE`), so a change
//! of prompt, skill or model shows which questions it broke or fixed.

use serde_json::{Value, json};

/// How one question went.
#[derive(Debug, Default, Clone)]
pub(super) struct Outcome {
    pub id: String,
    /// The checks it failed (the judge's too), each said; none: it passed.
    pub failed: Vec<String>,
    /// Questions to the model, tools called, and tokens its server counted.
    pub asks: u64,
    pub calls: usize,
    pub tokens: u64,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        self.failed.is_empty()
    }
}

/// A run's outcomes as JSON, to keep and compare a later run with.
pub(super) fn to_json(set: &str, model: &str, outcomes: &[Outcome]) -> Value {
    let each: Vec<Value> = outcomes
        .iter()
        .map(|o| json!({"id": o.id, "passed": o.passed(), "failed": o.failed, "asks": o.asks, "calls": o.calls, "tokens": o.tokens}))
        .collect();
    json!({"set": set, "model": model, "outcomes": each})
}

/// A line for each question, then the totals.
pub(super) fn lines(set: &str, outcomes: &[Outcome]) -> Vec<String> {
    let mut out: Vec<String> = outcomes
        .iter()
        .map(|o| {
            let said = if o.passed() { "pass".to_string() } else { format!("FAIL: {}", o.failed.join("; ")) };
            format!("{set}\t{}\tasked {}\tcalls {}\ttokens {}\t{said}", o.id, o.asks, o.calls, o.tokens)
        })
        .collect();
    let passed = outcomes.iter().filter(|o| o.passed()).count();
    out.push(format!("{set}\t{passed} of {} passed", outcomes.len()));
    out
}

/// What changed since `baseline` (a run kept with [`to_json`]): the questions that passed then
/// and fail now, and those that failed then and pass now.
pub(super) fn compared(baseline: &Value, outcomes: &[Outcome]) -> (Vec<String>, Vec<String>) {
    let before = |id: &str| baseline["outcomes"].as_array().and_then(|all| all.iter().find(|o| o["id"] == id)).and_then(|o| o["passed"].as_bool());
    let broke = outcomes.iter().filter(|o| !o.passed() && before(&o.id) == Some(true)).map(|o| o.id.clone()).collect();
    let fixed = outcomes.iter().filter(|o| o.passed() && before(&o.id) == Some(false)).map(|o| o.id.clone()).collect();
    (broke, fixed)
}
