//! How the replies of MailCraft's AI went (the assistant's chats menu): each reply of the chat
//! shown, or of every chat, newest first: when, the model, its questions, steps, tokens and
//! time, the tools it called and how each went, and how it ended; then step by step: each
//! question's model, time, tokens and cost, and the shape and size of what each tool was given
//! and gave back. Never what was said: the engine keeps none of it
//! ([`mailcraft_engine::ReplyTrace`]). AI settings › Record shows the newest the same way.

use mailcraft_engine::model::dates;
use mailcraft_engine::{ArgShape, ReplyLimit, ReplyTrace, RunState, StepOutcome, TRACE_DAYS, TraceEnd, TraceStep};

use super::*;
use crate::i18n::number;

/// The list's height at most: past it, it scrolls.
const LIST_HEIGHT: f32 = 420.0;
/// The most replies shown, the newest.
const SHOWN_MOST: usize = 100;

/// How reply `r` ended, in a few words.
fn ended(r: &ReplyTrace) -> &'static str {
    match (r.end, r.limit) {
        (TraceEnd::Going, _) => tl!("Still going"),
        (TraceEnd::Answered, _) => tl!("Answered"),
        (TraceEnd::ProviderContextFull, _) => tl!("Provider context limit"),
        (TraceEnd::ContextFull, _) => tl!("Request exceeds the model context window"),
        (TraceEnd::Failed, _) => tl!("Failed"),
        (TraceEnd::Stopped, _) => tl!("Stopped"),
        (TraceEnd::Limit, Some(ReplyLimit::Tokens)) => tl!("Stopped: too many tokens"),
        (TraceEnd::Limit, Some(ReplyLimit::Time)) => tl!("Stopped: it took too long"),
        (TraceEnd::Limit, Some(ReplyLimit::Money)) => tl!("Stopped: it cost too much"),
        (TraceEnd::Limit, _) => tl!("Stopped: too many steps"),
        (TraceEnd::Left, _) => tl!("Not finished"),
    }
}

/// How a tool call went, as the chat's cards say it.
fn state_said(state: RunState) -> &'static str {
    match state {
        RunState::Ran => tl!("Ran"),
        RunState::Failed => tl!("Couldn't be done"),
        RunState::Waiting => tl!("Waiting"),
        RunState::Proposed => tl!("Needs your approval"),
        RunState::Done => tl!("Done"),
        RunState::Declined => tl!("Declined"),
        RunState::PutOff => tl!("Put off"),
    }
}

/// The replies of chat `chat` (none: of every chat); whether the dialog stays open.
pub(crate) fn draw(ui: &mut Ui, chat: Option<&str>, s: &Session, t: &Tokens) -> bool {
    ui.set_width(560.0);
    title(ui, t, tl!("How the replies went"));
    let note = tf!("How each reply of MailCraft's AI went, never what was said: kept on this computer for {days} days", days = TRACE_DAYS);
    ui.add(egui::Label::new(RichText::new(note).color(t.faint).small()).wrap());
    ui.add_space(8.0);
    let all = s.ai_traces(None);
    let replies = listed(&all, chat);
    if replies.is_empty() {
        ui.label(RichText::new(tl!("No replies yet")).color(t.faint));
    }
    egui::ScrollArea::vertical().max_height(LIST_HEIGHT).show(ui, |ui| {
        for r in replies.into_iter().take(SHOWN_MOST) {
            with_helpers(ui, r, &all, s, t);
            ui.add_space(8.0);
        }
    });
    let mut open = true;
    ui.add_space(10.0);
    button_row(ui, |ui| {
        if ui.button(tl!("Close")).clicked() {
            open = false;
        }
    });
    open
}

/// The replies of `all` (newest first) listed on their own: those of chat `chat` (none: of every
/// chat but the helpers' whose reply that started them is there, which are under it).
pub(crate) fn listed<'a>(all: &'a [ReplyTrace], chat: Option<&str>) -> Vec<&'a ReplyTrace> {
    let under = |r: &ReplyTrace| r.parent.as_ref().is_some_and(|p| all.iter().any(|x| &x.chat == p && x.helpers.contains(&r.chat)));
    all.iter().filter(|r| chat.map_or_else(|| !under(r), |c| r.chat == c)).collect()
}

/// Reply `r`, and under it the replies of the helpers it started, of `all`.
pub(crate) fn with_helpers(ui: &mut Ui, r: &ReplyTrace, all: &[ReplyTrace], s: &Session, t: &Tokens) {
    reply(ui, r, s, t);
    let helpers = all.iter().filter(|h| r.helpers.contains(&h.chat) && h.parent.as_ref() == Some(&r.chat));
    for h in helpers {
        ui.add_space(4.0);
        ui.indent(("reply-helper", &h.chat, h.began), |ui| {
            ui.label(RichText::new(tl!("A helper's reply")).color(t.dim).small().strong());
            reply(ui, h, s, t);
        });
    }
}

/// One reply: when and how it ended, its model, its counts and its tools, then its steps.
pub(crate) fn reply(ui: &mut Ui, r: &ReplyTrace, s: &Session, t: &Tokens) {
    let when = crate::i18n::date(&dates::list_time(r.began, &s.clock));
    let short = matches!(r.end, TraceEnd::Failed | TraceEnd::ContextFull | TraceEnd::ProviderContextFull | TraceEnd::Limit);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(when).color(t.text));
        ui.label(RichText::new(ended(r)).color(if short { t.danger } else { t.dim }));
    });
    if !r.profile.is_empty() {
        ui.add(egui::Label::new(RichText::new(format!("{} · {}", r.profile, r.model)).color(t.dim).small()).wrap());
    }
    let seconds = r.ended.unwrap_or(s.clock.now).saturating_sub(r.began).max(0);
    let mut counts = vec![
        tf!("Questions: {n}", n = r.asks),
        tf!("Steps: {n}", n = r.steps),
        tf!("Tokens read: {n}", n = number(r.read)),
        tf!("Tokens written: {n}", n = number(r.written)),
        tf!("Seconds: {n}", n = seconds),
    ];
    if let Some(c) = r.cost {
        counts.push(tf!("Cost: {cost}", cost = mailcraft_engine::money_said(c)));
    }
    ui.add(egui::Label::new(RichText::new(counts.join(" · ")).color(t.faint).small()).wrap());
    // Where its model is, the helpers its counts include, its limit, how long it waited on the
    // person, and each model asked in place of another (fork issue 193).
    for line in crate::panes::assistant::usage_more(s, r) {
        ui.add(egui::Label::new(RichText::new(line).color(t.faint).small()).wrap());
    }
    for (index, context) in r.previous_requests.iter().chain(r.context.iter()).enumerate() {
        ui.label(RichText::new(format!("{} · {}", index + 1, context.model)).color(t.dim).small());
        let used = context.reported_input.map_or_else(|| format!("≈{}", number(context.estimated_input)), number);
        let line = tf!(
            "{used} input tokens · {reserved} reserved for output · {window} context window",
            used = used,
            reserved = number(context.output_reserve.into()),
            window = number(context.window.into())
        );
        ui.label(RichText::new(line).color(t.dim).small());
        if let Some(remaining) = context.remaining {
            ui.label(
                RichText::new(tf!(
                    "Estimated input: {n} · remaining: {remaining}",
                    n = number(context.estimated_input),
                    remaining = number(remaining)
                ))
                .color(t.dim)
                .small(),
            );
        }
        if context.shortened_results > 0 {
            ui.label(tf!("Tool results shortened: {n}", n = context.shortened_results));
        }
        if context.provider_context_full {
            ui.label(tl!("Provider context limit"));
        }
        if context.output_cut {
            ui.label(tl!("Output truncated"));
        }
        if context.turns_omitted > 0 {
            ui.label(RichText::new(tf!("Earlier turns summarized: {n}", n = context.turns_omitted)).color(t.dim).small());
        }
    }
    if !r.tools.is_empty() {
        let mut tools: Vec<String> = r.tools.iter().map(|x| format!("{}: {}", x.tool, state_said(x.state))).collect();
        if r.tools_more > 0 {
            tools.push(tf!("and {n} more", n = r.tools_more));
        }
        ui.add(egui::Label::new(RichText::new(tools.join(" · ")).color(t.faint).small()).wrap());
    }
    if !r.step_records.is_empty() {
        let id = ui.make_persistent_id(("reply-steps", &r.chat, r.began));
        egui::CollapsingHeader::new(RichText::new(tf!("Steps: {n}", n = r.step_records.len())).small()).id_salt(id).show(ui, |ui| {
            for (n, step) in r.step_records.iter().enumerate() {
                step_shown(ui, n + 1, step, t);
            }
            if r.step_records_more > 0 {
                ui.label(RichText::new(tf!("and {n} more", n = r.step_records_more)).color(t.faint).small());
            }
        });
    }
}

/// How a step's question went, in a few words.
fn outcome_said(o: StepOutcome) -> &'static str {
    match o {
        StepOutcome::Asked => tl!("Waiting for the answer"),
        StepOutcome::Called => tl!("Called tools"),
        StepOutcome::Answered => tl!("Answered"),
        StepOutcome::Failed => tl!("Failed"),
    }
}

/// What a tool was given, by its shape: each argument's name, kind and size.
fn shape_said(args: &[ArgShape]) -> String {
    let one = |a: &ArgShape| {
        let size = crate::widgets::human_size(usize::try_from(a.size).unwrap_or(usize::MAX));
        match a.items {
            Some(n) => format!("{}: {} ({n}, {size})", a.name, a.kind),
            None => format!("{}: {} ({size})", a.name, a.kind),
        }
    };
    args.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// Step `n`: its question, then its tools, each on a line.
fn step_shown(ui: &mut Ui, n: usize, step: &TraceStep, t: &Tokens) {
    let mut line = vec![format!("{n} · {} · {}", step.model, outcome_said(step.outcome))];
    if let Some(ms) = step.millis {
        line.push(tf!("Model: {seconds} s", seconds = format!("{:.1}", ms as f64 / 1000.0)));
    }
    line.push(tf!("Tokens read: {n}", n = number(step.read)));
    if step.cached > 0 {
        line.push(tf!("From the server's cache: {n}", n = number(step.cached)));
    }
    line.push(tf!("Tokens written: {n}", n = number(step.written)));
    if let Some(c) = step.cost {
        line.push(tf!("Cost: {cost}", cost = mailcraft_engine::money_said(c)));
    }
    let color = if step.outcome == StepOutcome::Failed { t.danger } else { t.dim };
    ui.add(egui::Label::new(RichText::new(line.join(" · ")).color(color).small()).wrap());
    for tool in &step.tools {
        let mut said = format!("    {}: {}", tool.tool, state_said(tool.state));
        if !tool.args.is_empty() {
            said.push_str(&format!(" · {}", tf!("Given: {shape}", shape = shape_said(&tool.args))));
        }
        if tool.result > 0 {
            let size = crate::widgets::human_size(usize::try_from(tool.result).unwrap_or(usize::MAX));
            said.push_str(&format!(" · {}", tf!("Gave back: {size}", size = size)));
        }
        ui.add(egui::Label::new(RichText::new(said).color(t.faint).small()).wrap());
    }
    if let Some(secs) = step.tools_seconds.filter(|_| !step.tools.is_empty()) {
        ui.label(RichText::new(tf!("Tools and your decisions: {n} s", n = secs)).color(t.faint).small());
    }
}
