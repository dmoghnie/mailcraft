//! A reply's work trail: from what the person said to the model's answer, the steps it took (a
//! card for each tool it called) under one line saying how long it worked, how many steps and
//! which model. Open while it works, folded once it stops (it answered, waits on the person,
//! was stopped or failed). What it proposes stays out of the fold, to be decided on, and a
//! message it wrote shows as a draft card, and a loop's message to approve as the loop's approval
//! card. The model's plan, where the reply wrote it, is over it all (`plan`).

use egui::{RichText, Ui};
use mailcraft_engine::loops::{SEND_IN_LOOP, START_LOOP};
use mailcraft_engine::model::{AiRole, AiToolCall};
use mailcraft_engine::{AiProfile, Chat, ReplyTrace, RunState, Session, ToolRun};

use super::{AssistantUi, draft_card, plan, reasoning, turns};
use crate::theme::Tokens;
use crate::{Action, sizes};

/// The tool that proposes a message to write: its card is a draft's.
pub(super) const WRITE: &str = "write_message";

/// A stretch of a chat: something the person said (its turn), or the model's reply to it.
pub(super) enum Stretch {
    Said(usize),
    Reply(Reply),
}

/// The model's turns answering what the person said, by index, and when that was said and when
/// the person next said something (Unix seconds; 0: not known); `said`, the person's turn it
/// answers (none: the chat's start, before anything was said).
#[derive(Default)]
pub(super) struct Reply {
    pub(super) turns: Vec<usize>,
    asked_at: i64,
    next_at: Option<i64>,
    said: Option<usize>,
}

/// Whether a turn of the person's shows: one that only takes back what the tools gave doesn't.
pub(super) fn shows(chat: &Chat, i: usize) -> bool {
    chat.turns.get(i).is_some_and(|t| t.turn.role == AiRole::User && (!t.turn.text.trim().is_empty() || !t.context.is_empty()))
}

/// The chat in stretches, in order: each thing the person said, then the model's reply to it.
pub(super) fn stretches(chat: &Chat) -> Vec<Stretch> {
    let mut out = Vec::new();
    let mut reply = Reply::default();
    for (i, turn) in chat.turns.iter().enumerate() {
        match turn.turn.role {
            AiRole::User if shows(chat, i) => {
                if !reply.turns.is_empty() {
                    reply.next_at = Some(turn.at);
                    out.push(Stretch::Reply(std::mem::take(&mut reply)));
                }
                out.push(Stretch::Said(i));
                reply.asked_at = turn.at;
                reply.said = Some(i);
            }
            AiRole::User => {}
            AiRole::Assistant => reply.turns.push(i),
        }
    }
    if !reply.turns.is_empty() {
        out.push(Stretch::Reply(reply));
    }
    out
}

impl Reply {
    /// The tools it called, as they went (a change put off for later isn't one), with the calls.
    fn runs<'a>(&self, chat: &'a Chat) -> Vec<(&'a AiToolCall, &'a ToolRun)> {
        let calls = self.turns.iter().filter_map(|i| chat.turns.get(*i)).flat_map(|t| &t.turn.calls);
        calls.filter_map(|call| chat.run(&call.id).filter(|r| r.state != RunState::PutOff).map(|r| (call, r))).collect()
    }

    /// The record of it: the last begun between what the person said and what they said next.
    fn trace<'a>(&self, traces: &'a [ReplyTrace]) -> Option<&'a ReplyTrace> {
        if self.asked_at <= 0 {
            return None;
        }
        traces.iter().find(|r| r.began >= self.asked_at && self.next_at.is_none_or(|next| r.began < next))
    }
}

/// The latest step of the chat's latest reply: what it's doing now, as far as the window knows.
pub(super) fn latest_step(chat: &Chat) -> Option<&ToolRun> {
    match stretches(chat).pop()? {
        Stretch::Reply(reply) => reply.runs(chat).last().map(|(_, run)| *run),
        Stretch::Said(_) => None,
    }
}

/// A reply as the chat shows it: its trail, what the model said in it, then what it proposes and
/// the messages it wrote. `last`: it's the chat's latest; `model`, the chat's; `traces`, its
/// replies' records, newest first.
#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    a: &mut AssistantUi,
    chat: &Chat,
    (reply, last): (&Reply, bool),
    (model, traces): (Option<&AiProfile>, &[ReplyTrace]),
    acts: &mut Vec<Action>,
) {
    let runs = reply.runs(chat);
    // The model's plan, where this reply wrote it last: above it, as it changes.
    if let Some(p) = reply.turns.iter().find_map(|i| chat.plan_of(*i)) {
        plan::show(ui, t, p, chat.plan_confirmed());
    }
    // Working as the engine counts it: not once it waits on the person, stopped or failed.
    let live = last && s.assistant_busy(&chat.id);
    let steps: Vec<_> = runs.iter().filter(|(_, r)| r.state != RunState::Proposed).collect();
    if !steps.is_empty() {
        let head = heading(s, reply, (steps.len(), live), (model, traces), chat);
        trail(ui, s, t, a, chat, (reply, live), (&head, reply.trace(traces)), &steps, acts);
    }
    for i in &reply.turns {
        if let Some(turn) = chat.turns.get(*i) {
            turns::answer(ui, t, a, chat, (*i, turn), model, acts);
            // Beside its sources: what memory gave its model for it.
            turns::remembered::show(ui, s, t, chat, (*i, turn), acts);
        }
    }
    decided(ui, s, t, a, chat, &runs, acts);
    turns::always::undo_all(ui, t, chat, reply.said, acts);
}

/// The trail's line: how long it worked, its `n` steps, and its model. While `live` the status
/// over the box says how long it has been working (`status`): the line doesn't say it again.
fn heading(s: &Session, reply: &Reply, (n, live): (usize, bool), (model, traces): (Option<&AiProfile>, &[ReplyTrace]), chat: &Chat) -> String {
    let trace = reply.trace(traces);
    let now = s.clock.now;
    let last_at = reply.turns.last().and_then(|i| chat.turns.get(*i)).map_or(0, |t| t.at);
    let (began, ended) = match trace {
        Some(r) => (r.began, if live { now } else { r.ended.unwrap_or(last_at) }),
        None => (reply.asked_at, if live { now } else { last_at }),
    };
    let mut parts = Vec::new();
    if !live && began > 0 && ended >= began {
        parts.push(tf!("Worked for {time}", time = reasoning::said(ended.saturating_sub(began))));
    }
    parts.push(if n == 1 { tl!("1 step").to_string() } else { tf!("{n} steps", n = n) });
    let named = trace.map(|r| if r.profile.is_empty() { r.model.clone() } else { r.profile.clone() }).filter(|m| !m.is_empty());
    if let Some(name) = named.or_else(|| model.map(|p| p.name.clone())) {
        parts.push(name);
    }
    parts.join(" · ")
}

/// The steps, folded under `head`: open while `live`, folded as it answers, as the person left
/// it otherwise. Under them, what the reply used (`used`: its record), folded too.
#[allow(clippy::too_many_arguments)]
fn trail(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    a: &mut AssistantUi,
    chat: &Chat,
    (reply, live): (&Reply, bool),
    (head, used): (&str, Option<&ReplyTrace>),
    steps: &[&(&AiToolCall, &ToolRun)],
    acts: &mut Vec<Action>,
) {
    let first = reply.turns.first().copied().unwrap_or_default();
    let key = (chat.id.clone(), first);
    let mut header =
        egui::CollapsingHeader::new(RichText::new(head).small().color(t.dim)).id_salt(("assistant-trail", &chat.id, first)).default_open(live);
    // Opened as it begins, folded as it ends: in between, the person's to open or fold.
    if live && a.trails_live.insert(key.clone()) {
        header = header.open(Some(true));
    } else if !live && a.trails_live.remove(&key) {
        header = header.open(Some(false));
    }
    ui.add_space(sizes::GAP_S);
    header.show(ui, |ui| {
        for (call, run) in steps {
            // A helper's card, with what it proposed that was decided under it.
            if run.tool == turns::helpers::DELEGATE {
                turns::helpers::card(ui, s, t, a, chat, (call, run), acts);
                continue;
            }
            turns::card(ui, s, t, chat, (run, None), acts);
            let parts = chat.runs.iter().any(|r| r.part_of.as_deref() == Some(call.id.as_str()));
            if run.tool == turns::SCRIPT || run.tool == turns::KEEP || parts {
                turns::script_parts(ui, s, t, chat, &call.id, call.input.get("script").and_then(|v| v.as_str()).unwrap_or_default(), acts);
            }
        }
        if let Some(r) = used {
            turns::usage::fold(ui, s, t, r);
        }
    });
}

/// A loop's message waiting for approval, `run`: the loop's approval card, as Open loops shows
/// it (how many follow-ups may go after it, for how long). Whether it was shown.
fn loop_card(ui: &mut Ui, s: &Session, t: &Tokens, chat: &Chat, run: &ToolRun, acts: &mut Vec<Action>) -> bool {
    if run.tool != SEND_IN_LOOP || run.state != RunState::Proposed {
        return false;
    }
    let Some(l) = s.loop_awaiting(&chat.id, &run.call) else { return false };
    let Some(asked) = &l.asked else { return false };
    ui.add_space(sizes::GAP_S / 2.0);
    crate::panes::loops::approval::card(s, t, ui, l, &run.call, asked, acts);
    turns::why::show(ui, s, t, chat, run, acts);
    true
}

/// An open loop the model proposes starting, `run` with `input`: its own card, which says what
/// approving it does (`a` has what the engine resolved of it), and where the follow-ups and the
/// days it allows can be changed first. Whether it was shown.
#[allow(clippy::too_many_arguments)]
fn start_card(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    a: &AssistantUi,
    chat: &Chat,
    run: &ToolRun,
    input: &serde_json::Value,
    acts: &mut Vec<Action>,
) -> bool {
    if run.tool != START_LOOP || run.state != RunState::Proposed {
        return false;
    }
    let audience = a.loop_starts.of(&chat.id, &run.call);
    crate::panes::loops::start::card(ui, s, t, audience, chat, run, input, acts);
    turns::why::show(ui, s, t, chat, run, acts);
    true
}

/// What waits for the person's decision (the model's own changes and its scripts'), the
/// messages it wrote and the files it made: out of the fold.
fn decided(ui: &mut Ui, s: &Session, t: &Tokens, a: &mut AssistantUi, chat: &Chat, runs: &[(&AiToolCall, &ToolRun)], acts: &mut Vec<Action>) {
    for (call, run) in runs {
        turns::made::chips(ui, t, chat, run, acts);
        for part in chat.runs.iter().filter(|r| r.part_of.as_deref() == Some(call.id.as_str())) {
            turns::made::chips(ui, t, chat, part, acts);
        }
        let from = ui.cursor().top();
        own_card(ui, s, t, a, chat, (*call, *run), acts);
        brought_into_view(ui, a, chat, &run.call, from);
        for part in chat.runs.iter().filter(|r| r.part_of.as_deref() == Some(call.id.as_str()) && !r.input.is_null()) {
            let from = ui.cursor().top();
            if loop_card(ui, s, t, chat, part, acts) || start_card(ui, s, t, a, chat, part, &part.input, acts) {
                brought_into_view(ui, a, chat, &part.call, from);
                continue;
            }
            if part.tool == WRITE && matches!(part.state, RunState::Proposed | RunState::Done) {
                draft_card::show(ui, s, t, a, chat, part, &part.input, acts);
            } else if part.state == RunState::Proposed {
                turns::card(ui, s, t, chat, (part, a.review.item(&chat.id, &part.call)), acts);
            }
            brought_into_view(ui, a, chat, &part.call, from);
        }
    }
}

/// The model's own call `run`'s card, where it has one out of the fold: a loop's, a message
/// it wrote, or a change waiting.
fn own_card(ui: &mut Ui, s: &Session, t: &Tokens, a: &mut AssistantUi, chat: &Chat, (call, run): (&AiToolCall, &ToolRun), acts: &mut Vec<Action>) {
    let input = if run.input.is_null() { &call.input } else { &run.input };
    if loop_card(ui, s, t, chat, run, acts) || start_card(ui, s, t, a, chat, run, input, acts) {
        return;
    }
    if run.tool == WRITE && matches!(run.state, RunState::Proposed | RunState::Done) {
        draft_card::show(ui, s, t, a, chat, run, &call.input, acts);
    } else if run.state == RunState::Proposed {
        turns::card(ui, s, t, chat, (run, a.review.item(&chat.id, &run.call)), acts);
        if run.tool == turns::KEEP {
            turns::script_parts(ui, s, t, chat, &call.id, call.input.get("script").and_then(|v| v.as_str()).unwrap_or_default(), acts);
        }
    }
}

/// The card just drawn from `from` down is the one Waiting for you led to (`call` of `chat`):
/// the chat scrolls to it, once.
fn brought_into_view(ui: &Ui, a: &mut AssistantUi, chat: &Chat, call: &str, from: f32) {
    if !a.card_shown.as_ref().is_some_and(|(c, k)| *c == chat.id && k == call) {
        return;
    }
    a.card_shown = None;
    let drawn = ui.min_rect();
    let card = egui::Rect::from_min_max(egui::pos2(drawn.left(), from), egui::pos2(drawn.right(), ui.cursor().top().max(from)));
    ui.scroll_to_rect(card, Some(egui::Align::Center));
}
