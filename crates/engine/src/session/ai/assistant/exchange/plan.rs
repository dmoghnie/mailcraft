//! The model's plan for what the person asked: a short checklist it writes and updates with
//! `update_plan` as it works, each item pending, in progress or done. It's kept on the chat
//! ([`Chat::plan`], saved with it) and the pane shows it above the reply that wrote it, so the
//! person sees what's left and can stop or steer the assistant against it. It changes nothing of
//! theirs, so it's never a proposal; what it says is never in the AI record nor the log (its
//! `Debug` gives only its counts).

use std::fmt;

use serde_json::json;

use super::*;
use crate::session::ai::assistant::tools::Outcome;

/// The tool's name.
pub(in crate::session::ai::assistant) const PLAN_TOOL: &str = "update_plan";
/// The most items a plan holds.
pub const PLAN_ITEMS_MOST: usize = 12;
/// The most characters an item says.
pub const PLAN_ITEM_CHARS: usize = 160;

/// How far an item of a plan has come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanState {
    #[default]
    Pending,
    InProgress,
    Done,
}

impl PlanState {
    /// As the model writes it (`in_progress`, as the tool's schema says), or as it's kept.
    fn of(text: &str) -> Option<PlanState> {
        match text.trim().to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
            "pending" | "todo" | "not_started" => Some(PlanState::Pending),
            "in_progress" | "inprogress" | "doing" => Some(PlanState::InProgress),
            "done" | "completed" | "complete" => Some(PlanState::Done),
            _ => None,
        }
    }
}

/// An item of a plan.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanItem {
    pub text: String,
    pub state: PlanState,
}

/// A chat's plan, as the model last wrote it.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Plan {
    pub items: Vec<PlanItem>,
    /// The model's turn that wrote it, by index in the chat: the reply it's shown above.
    pub at: usize,
}

impl fmt::Debug for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Plan({} items, {} done, at {})", self.items.len(), self.done(), self.at)
    }
}

impl Plan {
    /// How many of its items are done.
    pub fn done(&self) -> usize {
        self.items.iter().filter(|i| i.state == PlanState::Done).count()
    }
}

impl Chat {
    /// Its plan, where it's still the one turn `at` wrote: a version switched to, or a turn
    /// edited away, leaves a plan no reply shows.
    pub fn plan_of(&self, at: usize) -> Option<&Plan> {
        let plan = self.plan.as_ref().filter(|p| p.at == at && !p.items.is_empty())?;
        let turn = self.turns.get(at)?;
        (turn.turn.role == AiRole::Assistant && turn.turn.calls.iter().any(|c| c.name == PLAN_TOOL)).then_some(plan)
    }
}

impl Chat {
    /// How many of its plan's steps the model marked done are borne out by what happened in the
    /// reply the plan belongs to (from what the person last said before it): a step counts only
    /// while as many of that reply's tool calls were seen to happen (one that ran, a change
    /// approved and made; never the plan's own updates, a failed call, one still proposed,
    /// declined or undone). The plan is the model's own writing, so the rest of it, done or not,
    /// is what it proposes and nothing more.
    pub fn plan_confirmed(&self) -> usize {
        let Some(plan) = &self.plan else { return 0 };
        let upto = self.turns.get(..plan.at.saturating_add(1)).unwrap_or(&self.turns);
        let from = upto.iter().rposition(|t| t.turn.role == AiRole::User && !t.turn.text.trim().is_empty()).unwrap_or(0);
        let calls: std::collections::HashSet<&str> = self.turns.iter().skip(from).flat_map(|t| t.turn.calls.iter().map(|c| c.id.as_str())).collect();
        let happened = |r: &&ToolRun| {
            calls.contains(r.call.as_str()) && matches!(r.state, RunState::Ran | RunState::Done) && r.tool != PLAN_TOOL && !r.undone
        };
        plan.done().min(self.runs.iter().filter(happened).count())
    }
}

/// The tool, as the model is told it.
pub(in crate::session::ai::assistant) fn plan_tool() -> AiTool {
    AiTool {
        name: PLAN_TOOL.into(),
        description: format!(
            "Keep a short checklist of the steps for what the person asked, shown to them above your reply as it changes: for work of three steps or more. Give every item each time (it replaces the last), each pending, in_progress or done, at most {PLAN_ITEMS_MOST}; update it as each step is done, so they see what's left and can steer you. It changes nothing of theirs. An empty list clears it."
        ),
        schema: json!({"type": "object", "properties": {"items": {"type": "array", "maxItems": PLAN_ITEMS_MOST, "items": {"type": "object", "properties": {
            "text": {"type": "string", "description": format!("The step, in a few words (at most {PLAN_ITEM_CHARS} characters)")},
            "state": {"type": "string", "enum": ["pending", "in_progress", "done"]}}, "required": ["text", "state"]}}}, "required": ["items"]}),
    }
}

/// The items `input` gives, checked: at most [`PLAN_ITEMS_MOST`], each said in one line of at
/// most [`PLAN_ITEM_CHARS`] characters, in a state the tool names. Why not, when they aren't.
fn items_of(input: &Value) -> Result<Vec<PlanItem>, String> {
    let Some(given) = input.get("items").and_then(Value::as_array) else {
        return Err("give `items`: a list of steps, each with its text and state".into());
    };
    if given.len() > PLAN_ITEMS_MOST {
        return Err(format!("a plan has at most {PLAN_ITEMS_MOST} items: put steps together"));
    }
    given
        .iter()
        .map(|item| {
            let text: String = item.get("text").and_then(Value::as_str).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            let text: String = text.chars().take(PLAN_ITEM_CHARS).collect();
            if text.is_empty() {
                return Err("each item says what the step is (`text`)".to_string());
            }
            let state = item.get("state").and_then(Value::as_str).and_then(PlanState::of);
            let state = state.ok_or_else(|| "each item's `state` is pending, in_progress or done".to_string())?;
            Ok(PlanItem { text, state })
        })
        .collect()
}

impl Session {
    /// The plan `input` gives, kept on `chat` as its latest turn's: what the model hears back.
    pub(in crate::session::ai::assistant) fn tool_plan(&self, chat: &mut Chat, input: &Value) -> Outcome {
        let items = match items_of(input) {
            Ok(items) => items,
            Err(why) => return Outcome::failed(Phrase::plain(PLAN_TOOL), why),
        };
        let at = chat.turns.len().saturating_sub(1);
        if items.is_empty() {
            chat.plan = None;
            return Outcome::ran(phrase!("Cleared the plan"), Vec::new(), "The plan is cleared.".into(), Value::Null);
        }
        let plan = Plan { items, at };
        let (done, all) = (plan.done(), plan.items.len());
        let doing = plan.items.iter().find(|i| i.state == PlanState::InProgress).map(|i| format!(" In progress: {}.", i.text)).unwrap_or_default();
        chat.plan = Some(plan);
        let what = phrase!("Updated the plan: {done} of {all} done", done = done, all = all);
        Outcome::ran(what, Vec::new(), format!("The plan is shown to the person: {done} of {all} done.{doing}"), Value::Null)
    }
}
