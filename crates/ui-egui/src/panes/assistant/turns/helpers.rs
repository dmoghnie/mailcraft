//! Helpers in the window: the card of a `delegate` call in its reply's trail (its task, the model
//! its helper asks, where it stands, its steps and cost, its answer folded, and Open helper),
//! with the changes it proposed that were decided under it; and, over a helper's own chat, the
//! line back to the chat that started it. A helper's chat has no box to write in: it answers
//! the assistant alone (the engine refuses what would change it).

use egui::{Margin, RichText, Stroke, Ui};
use mailcraft_engine::model::AiToolCall;
use mailcraft_engine::{Chat, ChatHead, ReplyTrace, RunState, Session, ToolRun, TraceEnd};

use super::super::{AssistantUi, markdown};
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, widgets};

/// The tool that starts a helper.
pub(in crate::panes::assistant) const DELEGATE: &str = "delegate";
/// The most of a helper's task its card shows, in characters.
const TASK_SHOWN: usize = 200;
/// The longest title a helper is given, as the engine cuts it.
const TITLE_MOST: usize = 80;

/// Where a helper stands, as its card says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::panes::assistant) enum Standing {
    /// Asked for, waiting for a place to start.
    Waiting,
    Working,
    Answered,
    /// It answered after reaching a limit, or was stopped.
    Stopped,
    Failed,
}

impl Standing {
    /// Where a helper stands, its call's run being in `state` and its reply `trace` (none: not
    /// begun).
    pub(in crate::panes::assistant) fn of(state: RunState, trace: Option<&ReplyTrace>) -> Standing {
        match (state, trace) {
            (RunState::Waiting, None) => Standing::Waiting,
            (RunState::Waiting, Some(_)) => Standing::Working,
            (RunState::Failed, _) => Standing::Failed,
            (_, Some(r)) if matches!(r.end, TraceEnd::Limit | TraceEnd::Stopped) => Standing::Stopped,
            _ => Standing::Answered,
        }
    }

    fn said(self) -> &'static str {
        match self {
            Standing::Waiting => tl!("Waiting to start"),
            Standing::Working => tl!("Working…"),
            Standing::Answered => tl!("Answered"),
            Standing::Stopped => tl!("Stopped"),
            Standing::Failed => tl!("Couldn't be done"),
        }
    }
}

/// The helper's title, as the engine names its chat: the one the model gave, or its task's first
/// line.
pub(in crate::panes::assistant) fn title_of(call: &AiToolCall) -> String {
    let given = |key: &str| call.input.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|t| !t.is_empty());
    let title = given("title").or_else(|| given("task")).unwrap_or_default();
    title.lines().next().unwrap_or_default().chars().take(TITLE_MOST).collect()
}

/// The model a helper asks, by the name its reply records, with whether it's on this computer
/// or its network.
fn model_said(s: &Session, trace: &ReplyTrace) -> String {
    let name = if trace.profile.is_empty() { trace.model.as_str() } else { trace.profile.as_str() };
    match s.prefs.ai.profiles.iter().find(|p| p.name == trace.profile) {
        Some(p) if p.local() => tf!("{model} · local", model = name),
        Some(_) => tf!("{model} · cloud", model = name),
        None => name.to_string(),
    }
}

/// The answer a helper gave back, without the lines the engine puts around it for the model.
fn answer_of(result: &str) -> String {
    let mut lines: Vec<&str> = result.trim().lines().collect();
    if lines.first().is_some_and(|l| l.starts_with("Helper ") && l.ends_with("answered:")) {
        lines.remove(0);
    }
    if lines.last().is_some_and(|l| l.starts_with("[Its whole answer")) {
        lines.pop();
    }
    lines.join("\n")
}

/// `delegate`'s card in chat `chat`, for `call` and its `run`; under it, what its helper
/// proposed that was decided (what waits is out of the fold, as any proposal).
pub(in crate::panes::assistant) fn card(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    a: &mut AssistantUi,
    chat: &Chat,
    (call, run): (&AiToolCall, &ToolRun),
    acts: &mut Vec<Action>,
) {
    let trace = s.helper_trace(&chat.id, &call.id);
    let standing = Standing::of(run.state, trace);
    let color = match standing {
        Standing::Failed => t.warn,
        Standing::Stopped => t.faint,
        _ => t.dim,
    };
    ui.add_space(4.0);
    let frame = egui::Frame::new().fill(t.chrome).stroke(Stroke::new(1.0, t.border)).corner_radius(6).inner_margin(Margin::symmetric(8, 6));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::Sparkle, color);
            ui.label(RichText::new(tf!("Helper: {title}", title = title_of(call))).small().strong().color(t.text));
            if matches!(standing, Standing::Working) {
                crate::progress::busy(ui, t.dim);
            }
            ui.label(RichText::new(standing.said()).small().color(color));
        });
        let task = call.input.get("task").and_then(|v| v.as_str()).unwrap_or_default();
        if !task.trim().is_empty() {
            ui.add(egui::Label::new(RichText::new(widgets::shorten(task.trim(), TASK_SHOWN)).small().color(t.dim)).wrap());
        }
        if let Some(r) = trace {
            let mut line = vec![model_said(s, r)];
            line.push(if r.steps == 1 { tl!("1 step").to_string() } else { tf!("{n} steps", n = r.steps) });
            if let Some(c) = r.cost {
                line.push(tf!("Cost: {cost}", cost = mailcraft_engine::money_said(c)));
            }
            ui.add(egui::Label::new(RichText::new(line.join(" · ")).small().color(t.faint)).wrap());
        }
        if run.state == RunState::Failed && !run.result.is_empty() {
            ui.add(egui::Label::new(RichText::new(widgets::shorten(&run.result, 200)).small().color(t.faint)).wrap());
        }
        let answer = if run.state == RunState::Ran { answer_of(&run.result) } else { String::new() };
        if !answer.is_empty() {
            egui::CollapsingHeader::new(RichText::new(tl!("Its answer")).small().color(t.dim))
                .id_salt(("assistant-helper-answer", &chat.id, &call.id))
                .show(ui, |ui| {
                    // Its links open in this chat, which has what it read.
                    markdown::show(ui, &mut a.markdown, ui.make_persistent_id(("assistant-helper", &chat.id, &call.id)), &chat.id, &answer, acts);
                });
        }
        if let Some(r) = trace
            && ui.link(RichText::new(tl!("Open helper")).small()).clicked()
        {
            a.show_chat(Some(r.chat.clone()));
        }
    });
    let decided: Vec<&ToolRun> =
        chat.runs.iter().filter(|r| r.part_of.as_deref() == Some(call.id.as_str()) && !r.input.is_null() && r.state != RunState::Proposed).collect();
    if !decided.is_empty() {
        ui.indent(("assistant-helper-decided", &chat.id, &call.id), |ui| {
            for part in decided {
                super::card(ui, s, t, chat, (part, None), acts);
            }
        });
    }
}

/// Over a helper's chat `chat`: the line back to the chat that started it, and why there's no
/// box to write in.
pub(in crate::panes::assistant) fn back(ui: &mut Ui, s: &Session, t: &Tokens, a: &mut AssistantUi, chat: &Chat) {
    let Some(h) = &chat.helper else { return };
    let parent = s.ai.assistant.heads().find(|x| x.id == h.parent);
    // One line, the chat's title cut short to fit (all of it to a screen reader): wrapped, its
    // second line went under the arrow.
    crate::bidi::horizontal(ui, |ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        back_line(ui, t, a, parent);
    });
    ui.add(egui::Label::new(RichText::new(tl!("A helper's chat is read-only: it answers the chat that started it")).small().color(t.faint)).wrap());
}

/// The way back to the chat that started a helper, or that it was deleted.
fn back_line(ui: &mut Ui, t: &Tokens, a: &mut AssistantUi, parent: Option<&ChatHead>) {
    match parent {
        Some(p) => {
            let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::Back, t.dim);
            if ui.link(RichText::new(tf!("Back to {chat}", chat = widgets::shorten(&p.title, 60))).small()).clicked() {
                a.show_chat(Some(p.id.clone()));
            }
        }
        None => {
            ui.label(RichText::new(tl!("The chat that started this helper was deleted")).small().color(t.faint));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a helper gave back shows without the lines put around it for the model.
    #[test]
    fn a_helpers_answer_shows_without_the_lines_around_it() {
        let given = "Helper Zoe (Local) answered:\nShe wants the frames.\nBy Thursday.\n[Its whole answer: helper chat c4]";
        assert_eq!(answer_of(given), "She wants the frames.\nBy Thursday.");
        assert_eq!(answer_of("Just this"), "Just this");
        assert_eq!(answer_of("Helper X answered:\n[Its whole answer: helper chat c4]"), "");
        assert_eq!(answer_of(""), "");
    }

    /// Where a helper stands follows its call and its reply.
    #[test]
    fn a_helpers_standing_follows_its_call_and_its_reply() {
        let reply = |end| {
            let mut r = ReplyTrace::default();
            r.end = end;
            r
        };
        assert_eq!(Standing::of(RunState::Waiting, None), Standing::Waiting);
        assert_eq!(Standing::of(RunState::Waiting, Some(&reply(TraceEnd::Going))), Standing::Working);
        assert_eq!(Standing::of(RunState::Ran, Some(&reply(TraceEnd::Answered))), Standing::Answered);
        assert_eq!(Standing::of(RunState::Ran, Some(&reply(TraceEnd::Limit))), Standing::Stopped);
        assert_eq!(Standing::of(RunState::Failed, Some(&reply(TraceEnd::Going))), Standing::Failed);
    }
}
