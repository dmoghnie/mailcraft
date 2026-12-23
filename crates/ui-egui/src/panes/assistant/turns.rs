//! A chat's turns: what the person said, with what they pointed at; the model's answers,
//! formatted, its thinking folded (`reasoning`); a card for each tool it called (what it read,
//! or the change it proposes, approved or declined here), each reply's under its trail
//! (`trail`); and the answer still coming.

use egui::{Margin, RichText, Stroke, Ui};
use mailcraft_engine::model::AiRole;
use mailcraft_engine::{ASSISTANT_LINK, AiProfile, AiTask, Chat, ChatTurn, ContextItem, ReviewItem, RunState, Session, ToolRun};
use serde_json::json;

use super::{AssistantUi, markdown, reasoning, trail};

pub(super) mod agent_card;
pub(super) mod always;
pub(super) mod helpers;
pub(super) mod made;
mod recover;
pub(super) mod remembered;
pub(super) mod usage;
pub(super) mod who;
pub(super) mod why;
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::widgets::ButtonKind;
use crate::{Action, UiState, sizes, widgets};

/// The chat, scrolled to its end as it grows while its end is in view. Scrolled back to read,
/// it stays where it was as the answer comes (egui's `stick_to_bottom` holds it), and Jump to
/// latest, over the chat's foot, takes it back to the end.
pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, chat: &Chat, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let asking = s.ai.assistant.asking(&chat.id);
    // Summing up the chat's start left out for room, before it asks its model.
    let summing = s.ai.assistant.summarising(&chat.id).is_some();
    // The chat's model, whose settings an answer that is all thinking points to.
    let ai = &s.prefs.ai;
    let model = chat.profile.as_ref().or_else(|| ai.uses.get(&AiTask::Chat)).and_then(|id| ai.profile(id)).or_else(|| ai.profiles.first());
    // The chat's replies' records, newest first: each reply's trail says how long it took.
    let traces = s.ai_traces(Some(&chat.id));
    let mut area = egui::ScrollArea::vertical().id_salt(("assistant-chat", &chat.id)).auto_shrink(false).stick_to_bottom(true);
    if let Some(end) = st.assistant.jump_to_latest.take() {
        area = area.vertical_scroll_offset(end);
    }
    let shown = area.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let stretches = trail::stretches(chat);
        let count = stretches.len();
        for (n, stretch) in stretches.into_iter().enumerate() {
            match stretch {
                trail::Stretch::Said(i) => {
                    if let Some(turn) = chat.turns.get(i) {
                        said(ui, &t, &mut st.assistant, chat, (i, turn), acts);
                        // The reply this began is the first under its agent's newer definition.
                        if let Some(at) = turn.agent_changed {
                            let when = crate::i18n::date(&mailcraft_engine::model::dates::when_text(at, &s.clock));
                            let line = tf!("This agent's instructions changed {when}", when = when);
                            ui.label(RichText::new(line).font(crate::theme::regular(sizes::CAPTION)).color(t.dim));
                        }
                    }
                }
                trail::Stretch::Reply(reply) => {
                    trail::show(ui, s, &t, &mut st.assistant, chat, (&reply, n + 1 == count), (model, &traces), acts);
                }
            }
        }
        if let Some(pane) = s.assistant_browser_pane(&chat.id)
            && let Some(name) = &pane.script_name
        {
            ui.horizontal_wrapped(|ui| {
                ui.label(name);
                if ui.button(tl!("View browser")).clicked() {
                    st.assistant.browser.open(s, &chat.id, acts);
                }
            });
            if pane.can_retry_navigation() && ui.button(tl!("Retry navigation")).clicked() {
                acts.push(Action::Run("assistant.browserPane", json!({"chat":chat.id,"action":"retryNavigation"})));
            }
            if let Some((title, url)) = &pane.recovered_page {
                ui.label(title);
                ui.label(url);
            }
            if let Some(error) = &pane.error {
                ui.label(error);
            }
        }
        if let Some(q) = asking {
            coming(ui, &t, &mut st.assistant, chat, s.ai.part(q), acts);
            // The answer comes in a few times a second.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
        }
        if let Some(e) = &chat.error {
            trouble(ui, &t, e);
        }
        // A helper's chat answers the chat that started it alone: nothing asked again here.
        let helper = chat.helper.is_some();
        // What stopped it, what it did before, and what can be done, by what failed (`recover`).
        if asking.is_none() && !summing && !helper {
            recover::show(ui, s, &t, chat, acts);
        }
        // An answer that ended, asked for again: the one there kept as a version.
        let ended = chat.turns.last().is_some_and(|t| t.turn.role == AiRole::Assistant && t.turn.calls.is_empty());
        if asking.is_none() && ended && chat.error.is_none() && !helper {
            ui.add_space(sizes::GAP_S / 2.0);
            if ui.small_button(tl!("Regenerate")).clicked() {
                acts.push(Action::Run("assistant.regenerate", json!({"chat": chat.id})));
            }
        }
        decide_all(ui, s, &t, st, chat, acts);
        ui.add_space(sizes::GAP_S);
    });
    let end = (shown.content_size.y - shown.inner_rect.height()).max(0.0);
    let below = end - shown.state.clamped_offset().y;
    if below > LATEST_HIDDEN {
        let at = egui::Rect::from_center_size(
            egui::pos2(shown.inner_rect.center().x, shown.inner_rect.bottom() - sizes::GAP_S - sizes::PANE_CONTROL_H / 2.0),
            egui::vec2(shown.inner_rect.width(), sizes::PANE_CONTROL_H),
        );
        let jump = ui.scope_builder(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
            widgets::pane_button(ui, ButtonKind::Secondary, tl!("Jump to latest"), &t, true)
        });
        if jump.inner.clicked() {
            st.assistant.jump_to_latest = Some(end);
            ui.ctx().request_repaint();
        }
    }
}

/// How far below the view the chat's end may be before Jump to latest shows, in points: a
/// line or so is the end in view.
const LATEST_HIDDEN: f32 = 2.0 * sizes::PANE_CONTROL_H;

/// What the person said, and what they pointed at: at the pane's end, as wide as it needs up
/// to [`SAID_SHARE`] of the pane, on a quiet fill (the accent's tint is the selection's and a
/// proposal's), with its versions and Edit under it; nothing for a turn that only takes back
/// what the tools gave.
fn said(ui: &mut Ui, t: &Tokens, a: &mut AssistantUi, chat: &Chat, (i, turn): (usize, &ChatTurn), acts: &mut Vec<Action>) {
    if turn.turn.text.trim().is_empty() && turn.context.is_empty() {
        return;
    }
    ui.add_space(sizes::GAP_M);
    let widest = ui.available_width() * SAID_SHARE;
    ui.with_layout(crate::bidi::column_from_end(), |ui| {
        egui::Frame::new().fill(t.hover).corner_radius(sizes::SURFACE_RADIUS).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.set_max_width(widest);
            if !turn.context.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for item in &turn.context {
                        chip(ui, t, a, item);
                    }
                });
            }
            if !turn.turn.text.trim().is_empty() {
                ui.add(egui::Label::new(RichText::new(&turn.turn.text).color(t.text)).wrap().selectable(true));
            }
        });
        let editable = !turn.turn.text.trim().is_empty() && chat.helper.is_none();
        let forked = chat.forks.iter().any(|f| f.at == i);
        if editable || forked {
            ui.allocate_ui_with_layout(egui::vec2(widest, sizes::PANE_CONTROL_H), crate::bidi::row_from_end(egui::Align::Center), |ui| {
                if editable && ui.small_button(tl!("Edit")).clicked() {
                    a.editing = Some((chat.id.clone(), i));
                    a.draft.clone_from(&turn.turn.text);
                    a.focus = true;
                }
                version_buttons(ui, t, chat, i, acts);
            });
        }
    });
}

/// The most of the pane's width what the person said takes: the model's answers, under it, take
/// all of it, so the two read apart at a glance.
const SAID_SHARE: f32 = 0.85;

/// A thing pointed at, as a small label: what it is, and its name.
pub(super) fn chip(ui: &mut Ui, t: &Tokens, a: &AssistantUi, item: &ContextItem) -> egui::Response {
    let (icon, name) = match item {
        ContextItem::Message { .. } => (Icon::Inbox, a.name(item).map_or_else(|| tl!("A message no longer here").to_string(), name_of)),
        ContextItem::Quote { text, .. } => (Icon::Conversation, format!("“{}”", widgets::shorten(text.trim(), 40))),
        ContextItem::Folder { folder, .. } => (Icon::Folder, a.name(item).unwrap_or(folder).to_string()),
    };
    egui::Frame::new()
        .fill(t.surface)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                icons::paint(ui.painter(), r, icon, t.dim);
                ui.label(RichText::new(widgets::shorten(&name, 40)).small().color(t.text));
            });
        })
        .response
}

/// A message's subject as a chip names it.
fn name_of(subject: &str) -> String {
    if subject.trim().is_empty() { tl!("(no subject)").to_string() } else { subject.to_string() }
}

/// The model's answer `i`: its versions, its thinking folded, its text formatted and its
/// sources; `model`, the chat's. The tools it called are its reply's trail's (`trail`).
pub(super) fn answer(
    ui: &mut Ui,
    t: &Tokens,
    a: &mut AssistantUi,
    chat: &Chat,
    (i, turn): (usize, &ChatTurn),
    model: Option<&AiProfile>,
    acts: &mut Vec<Action>,
) {
    let forked = chat.forks.iter().any(|f| f.at == i);
    let says = !turn.turn.text.trim().is_empty() || !turn.thinking.trim().is_empty() || !turn.sources.is_empty();
    if !forked && !says && !turn.cut && !turn.stopped {
        return;
    }
    ui.add_space(sizes::GAP_S);
    versions(ui, t, chat, i, acts);
    reasoning::finished(ui, t, chat, i, turn, model, acts);
    if !turn.turn.text.trim().is_empty() {
        markdown::show(ui, &mut a.markdown, ui.make_persistent_id(("assistant-answer", &chat.id, i)), &chat.id, &turn.turn.text, acts);
    }
    sources(ui, t, chat, turn, acts);
    // An answer that is all thinking says so above, with what fixes it.
    if turn.cut && !reasoning::all_thinking(turn) {
        ui.label(RichText::new(tl!("The answer was cut short at the longest answer set for this model.")).small().color(t.faint));
    }
    if turn.stopped {
        ui.label(RichText::new(tl!("Stopped")).small().color(t.faint));
    }
}

/// ‹ k/n › where the chat has versions from turn `at` on, switching between them, in a row of
/// its own.
fn versions(ui: &mut Ui, t: &Tokens, chat: &Chat, at: usize, acts: &mut Vec<Action>) {
    ui.horizontal(|ui| version_buttons(ui, t, chat, at, acts));
}

/// ‹ k/n ›, in the row `ui` is: ‹ first in the direction the row is filled (a row filled from
/// its end, the person's turn's, takes › first).
fn version_buttons(ui: &mut Ui, t: &Tokens, chat: &Chat, at: usize, acts: &mut Vec<Action>) {
    let Some(f) = chat.forks.iter().find(|f| f.at == at) else { return };
    let n = f.versions.len();
    let to = |version: usize| Action::Run("assistant.branch", json!({"chat": chat.id, "at": at, "version": version}));
    let order = if ui.layout().prefer_right_to_left() { [2, 1, 0] } else { [0, 1, 2] };
    for part in order {
        match part {
            0 => {
                if widgets::tiny_icon_button(ui, Icon::ChevronLeft, "Previous version", t).clicked() && f.shown > 0 {
                    acts.push(to(f.shown.saturating_sub(1)));
                }
            }
            1 => {
                ui.label(RichText::new(format!("{}/{n}", f.shown.saturating_add(1))).small().color(t.faint));
            }
            _ => {
                if widgets::tiny_icon_button(ui, Icon::ChevronRight, "Next version", t).clicked() && f.shown.saturating_add(1) < n {
                    acts.push(to(f.shown.saturating_add(1)));
                }
            }
        }
    }
}

/// Where the answer's facts came from, as it was kept: what it links that the chat had seen,
/// and the web pages it links, each opened by a click as its link in the answer is.
fn sources(ui: &mut Ui, t: &Tokens, chat: &Chat, turn: &ChatTurn, acts: &mut Vec<Action>) {
    if turn.sources.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tl!("Sources:")).small().color(t.dim));
        for (i, source) in turn.sources.iter().enumerate() {
            let label = if source.label.is_empty() { source.link.as_str() } else { source.label.as_str() };
            let shown = if i + 1 < turn.sources.len() { format!("{label};") } else { label.to_string() };
            let r = ui.link(RichText::new(shown).small());
            let web = !source.link.starts_with(ASSISTANT_LINK);
            let r = if web { r.on_hover_text(&source.link) } else { r };
            if r.clicked() {
                acts.push(if web {
                    Action::OpenUrl(source.link.clone())
                } else {
                    Action::Run("assistant.open", json!({"chat": chat.id, "link": source.link}))
                });
            }
        }
    });
}

/// The tool that runs a script the model wrote.
pub(super) const SCRIPT: &str = "run_script";
/// The search of the MCP servers' tools, a script's call to one, and the chat's own.
const FIND_TOOLS: &str = "find_tools";
const MCP: &str = "mcp";
const CALL_MCP: &str = "call_mcp_tool";
/// What Chrome's tools' names begin with (`chrome_snapshot`, `chrome_click`…).
const CHROME: &str = "chrome_";
/// A script's question to the model.
const ASK: &str = "ask";
/// The tool that proposes keeping a script.
pub(super) const KEEP: &str = "keep_script";

/// A script's own, under its card: a card for each change it proposed and that was decided (one
/// still to decide is out of its reply's fold, `trail`); and, folded, its code and a card for
/// each read it made.
pub(super) fn script_parts(ui: &mut Ui, s: &Session, t: &Tokens, chat: &Chat, call: &str, code: &str, acts: &mut Vec<Action>) {
    let parts: Vec<&ToolRun> = chat.runs.iter().filter(|r| r.part_of.as_deref() == Some(call)).collect();
    ui.indent(("assistant-script", &chat.id, call), |ui| {
        for change in parts.iter().filter(|r| !r.input.is_null() && r.state != RunState::Proposed) {
            card(ui, s, t, chat, (change, None), acts);
        }
        egui::CollapsingHeader::new(RichText::new(tl!("The script")).small().color(t.dim)).id_salt(("assistant-script-code", &chat.id, call)).show(
            ui,
            |ui| {
                if !code.is_empty() {
                    ui.add(egui::Label::new(RichText::new(code).monospace().small().color(t.dim)).wrap().selectable(true));
                }
                for read in parts.iter().filter(|r| r.input.is_null()) {
                    card(ui, s, t, chat, (read, None), acts);
                }
            },
        );
    });
}

/// A tool the model called: what it did, or the change it proposes and whether it's made; `item`,
/// a proposal as the review inbox lists it (what "Always allow this" would allow).
pub(super) fn card(ui: &mut Ui, s: &Session, t: &Tokens, chat: &Chat, (run, item): (&ToolRun, Option<&ReviewItem>), acts: &mut Vec<Action>) {
    // An agent proposed has a card of its own, part by part (`agent_card.rs`).
    let decided = matches!(run.state, RunState::Proposed | RunState::Done | RunState::Declined | RunState::Failed);
    if let Some(agent) = chat.proposed_agent(&run.call).filter(|_| decided) {
        agent_card::card(ui, s, t, chat, (run, item), &agent, acts);
        next_model_said(ui, t, run);
        return;
    }
    let proposed = run.state == RunState::Proposed;
    let memory = MEMORY_WRITES.contains(&run.tool.as_str()) && run.state == RunState::Ran;
    let (icon, color, state) = match run.state {
        RunState::Ran if memory && run.undone => (tool_icon(&run.tool), t.faint, Some(tl!("Undone"))),
        RunState::Done if run.by_always && run.undone => (tool_icon(&run.tool), t.faint, Some(tl!("Undone"))),
        RunState::Done if run.by_always => (Icon::Done, t.ok, Some(tl!("Done by Always allow"))),
        RunState::Ran | RunState::PutOff => (tool_icon(&run.tool), t.dim, None),
        RunState::Failed => (Icon::Warning, t.warn, Some(tl!("Couldn't be done"))),
        RunState::Waiting => (Icon::Clock, t.dim, Some(waiting_for(chat, run))),
        // In the text's colour: the accent is the card's main button's alone.
        RunState::Proposed => (tool_icon(&run.tool), t.text, Some(tl!("Needs your approval"))),
        RunState::Done => (Icon::Done, t.ok, Some(tl!("Done"))),
        RunState::Declined => (Icon::Close, t.faint, Some(tl!("Declined"))),
    };
    ui.add_space(sizes::GAP_S / 2.0);
    let (fill, line) = t.card();
    let frame = egui::Frame::new().fill(fill).stroke(line).corner_radius(6).inner_margin(Margin::symmetric(8, 6));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, icon, color);
            ui.label(RichText::new(tool_title(&run.tool)).small().strong().color(t.text));
            if let Some(state) = state {
                ui.label(RichText::new(state).small().color(color));
            }
        });
        if !run.what.is_empty() {
            ui.add(egui::Label::new(RichText::new(run_line(run)).small().color(t.dim)).wrap());
        }
        if run.state == RunState::Failed && !run.result.is_empty() {
            ui.add(egui::Label::new(RichText::new(widgets::shorten(&run.result, 200)).small().color(t.faint)).wrap());
        }
        // What the model, or an MCP server's tool, answered a script or the chat.
        if [ASK, MCP, CALL_MCP].contains(&run.tool.as_str()) && matches!(run.state, RunState::Ran | RunState::Done) && !run.result.is_empty() {
            ui.add(egui::Label::new(RichText::new(widgets::shorten(&run.result, 200)).small().color(t.dim)).wrap());
        }
        // A memory it wrote, unasked: undone from here while it's still as it left it.
        if memory && !run.undone && memory_undoable(s, chat, run) && ui.button(tl!("Undo")).clicked() {
            acts.push(Action::Run("memory.undoCall", json!({"chat": chat.id, "call": run.call})));
        }
        always::asked_why(ui, t, chat, run, item);
        always::why_asked(ui, t, run, item, acts);
        always::made_under(ui, s, t, chat, run, acts);
        always::made_unasked(ui, chat, run, acts);
        behind(ui, s, t, chat, run, item);
        if proposed {
            // Where each value it holds is found in the chat, before it's decided.
            why::show(ui, s, t, chat, run, acts);
            ui.add_space(sizes::GAP_S / 2.0);
            ui.horizontal_wrapped(|ui| {
                if widgets::pane_button(ui, approve_kind(&run.tool), &approve_label(chat, run), t, true).clicked() {
                    acts.push(Action::Run("assistant.decide", json!({"chat": chat.id, "call": run.call, "approve": true})));
                }
                if widgets::pane_button(ui, ButtonKind::Secondary, tl!("Decline"), t, true).clicked() {
                    acts.push(Action::Run("assistant.decide", json!({"chat": chat.id, "call": run.call, "approve": false})));
                }
                always::offer_asked(ui, s, chat, run, item);
            });
            always::offer_summary(ui, s, t, chat, (run, item), acts);
        }
    });
    next_model_said(ui, t, run);
}

/// Under a card whose step handed the reply on: from it on the reply is another model's, the
/// one for scripts and the browser.
fn next_model_said(ui: &mut Ui, t: &Tokens, run: &ToolRun) {
    if let Some(next) = &run.next_model {
        let said =
            tf!("{model} ({provider}) takes the next steps: the model for scripts and the browser", model = next.name, provider = next.provider);
        ui.add(egui::Label::new(RichText::new(said).small().color(t.dim)).wrap());
    }
}

/// Under a change's card, folded (fork issue 193): who is behind it (who asks, working for
/// whom, and who decides), then what the reply that made it used: its model and where that is,
/// its tokens and cost. On a change that waits or was decided, never on a step that only read.
fn behind(ui: &mut Ui, s: &Session, t: &Tokens, chat: &Chat, run: &ToolRun, item: Option<&ReviewItem>) {
    if !matches!(run.state, RunState::Proposed | RunState::Done | RunState::Declined) {
        return;
    }
    egui::CollapsingHeader::new(RichText::new(tl!("Who and usage")).small().color(t.dim)).id_salt(("assistant-behind", &chat.id, &run.call)).show(
        ui,
        |ui| {
            who::show(ui, t, &who::of_change(s, chat, run, item));
            // A script's own call is its script's step's.
            let owner = run.part_of.as_deref().unwrap_or(&run.call);
            if let Some(r) = s.trace_of_call(&chat.id, owner) {
                usage::listed(ui, t, &usage::lines(s, r));
            }
        },
    );
}

/// The tools whose change deletes: their Approve is red and says Delete, as every button that
/// deletes does.
const DELETES: [&str; 3] = ["delete_messages", "delete_items", "delete_rule"];

/// What the button approving proposal `run` says: Approve; where the change deletes, what it
/// does, with how many when several ("Delete", "Delete 3": owner decision, 2026-12-21).
pub(super) fn approve_label(chat: &Chat, run: &ToolRun) -> String {
    if !DELETES.contains(&run.tool.as_str()) {
        return tl!("Approve").to_string();
    }
    match deleted(chat, run) {
        n if n > 1 => tf!("Delete {n}", n = n),
        _ => tl!("Delete").to_string(),
    }
}

/// How many things deletion `run` names: its messages, else the ids its call gave (a
/// script's change, its own input), each once.
fn deleted(chat: &Chat, run: &ToolRun) -> usize {
    if !run.messages.is_empty() {
        return run.messages.len();
    }
    let own = || chat.turns.iter().flat_map(|turn| &turn.turn.calls).find(|call| call.id == run.call).map(|call| &call.input);
    let input = if run.input.is_null() { own() } else { Some(&run.input) };
    let ids = input.and_then(|i| i.get("ids")).and_then(serde_json::Value::as_array).map(Vec::as_slice).unwrap_or_default();
    ids.iter().filter_map(serde_json::Value::as_str).collect::<std::collections::BTreeSet<_>>().len()
}

/// What approving a proposal of `tool` is drawn as: red where it deletes, else the card's main
/// button. Neither is pressed by Enter: a card has no default.
pub(super) fn approve_kind(tool: &str) -> ButtonKind {
    if DELETES.contains(&tool) { ButtonKind::Danger } else { ButtonKind::Primary }
}

/// What a run does, in a line, in the window's language (a run kept before its line was
/// MailCraft's words in parts, or the model's own words, as it is).
pub(crate) fn run_line(run: &ToolRun) -> String {
    crate::i18n::line(run.line.as_ref(), &run.what)
}

/// What a step taken with `tool` is called where only its tool is known (a reply's record, a
/// run whose line is its tool's own name): words, never the tool's name (issue #235).
/// Chrome's are their cards' lines ("Press a key in a Chrome tab"); a tool with a title, its
/// title; any other is a kept script or a server's tool, by its name in words ("Ran
/// postscanmail check").
pub(crate) fn step_said(tool: &str) -> String {
    if let Some(line) = mailcraft_engine::chrome_step(tool) {
        return crate::i18n::phrase(&line);
    }
    let title = tool_title(tool);
    if title != tool {
        return title.to_string();
    }
    let words = tool.split(['_', '-']).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    tf!("Ran {name}", name = words)
}

/// What `run` did, in a line, where steps are listed: its own line; or, where it has none, or
/// only its tool's name (a call refused before it began), the step in words ([`step_said`]).
pub(crate) fn step_line(run: &ToolRun) -> String {
    let line = run_line(run);
    if line.trim().is_empty() || line.trim() == run.tool { step_said(&run.tool) } else { line }
}

/// The tools that write memory at once, unasked: each card has its Undo.
const MEMORY_WRITES: [&str; 3] = ["remember", "update_memory", "forget_memory"];

/// Whether what `run` wrote to memory can still be undone: memory is as it left it.
fn memory_undoable(s: &Session, chat: &Chat, run: &ToolRun) -> bool {
    s.memory_shown().is_some_and(|book| book.change_for(&chat.id, &run.call).is_some_and(|c| book.undoable(c)))
}

/// What a run waiting waits for: the answer to a question or an MCP server's, its own or its
/// script's, or a message to download.
pub(super) fn waiting_for(chat: &Chat, run: &ToolRun) -> &'static str {
    let waits = |r: &ToolRun, tool: &str| r.tool == tool && r.state == RunState::Waiting;
    let its = |tool: &str| {
        waits(run, tool) || (run.tool == SCRIPT && chat.runs.iter().any(|r| r.part_of.as_deref() == Some(run.call.as_str()) && waits(r, tool)))
    };
    // The model for pictures looking at a message's files (none: their message to download).
    let looking = run.tool == "look_at_files" && run.state == RunState::Waiting && run.messages.is_empty();
    if run.tool == helpers::DELEGATE {
        tl!("Waiting for the helper…")
    } else if run.tool.starts_with(CHROME) {
        tl!("Waiting for Chrome…")
    } else if its(ASK) || looking {
        tl!("Waiting for the answer…")
    } else if its(MCP) || its(CALL_MCP) {
        tl!("Waiting for the server…")
    } else {
        tl!("Downloading the message…")
    }
}

/// What a tool is called on its card.
pub(super) fn tool_title(tool: &str) -> &str {
    match tool {
        "list_folders" => tl!("Looked at the folders"),
        "find_messages" => tl!("Searched the mail"),
        "grep_messages" => tl!("Searched the mail's text"),
        "read_message" => tl!("Read a message"),
        "read_thread" => tl!("Read a conversation"),
        "read_file" => tl!("Read a file"),
        "look_at_files" => tl!("Looked at files"),
        "everything_with" => tl!("Looked at everything with someone"),
        "use_skill" => tl!("Follow a skill"),
        "find_events" => tl!("Searched the calendar"),
        "find_people" => tl!("Searched the contacts"),
        "find_tasks" => tl!("Searched the tasks"),
        "find_notes" => tl!("Searched the notes"),
        "find_deals" => tl!("Searched the deals"),
        "add_deal" => tl!("New deal"),
        "change_deal" => tl!("Edit"),
        "link_deal" => tl!("Link a deal"),
        "selected_messages" => tl!("Looked at what's selected"),
        "move_messages" => tl!("Move"),
        "create_folder" => tl!("New folder"),
        "add_rule" => tl!("New rule"),
        "list_rules" => tl!("Looked at the rules"),
        "change_rule" => tl!("Edit"),
        "delete_rule" => tl!("Delete"),
        "delete_messages" => tl!("Delete"),
        "mark_messages" => tl!("Mark"),
        "categorize_messages" => tl!("Categorize"),
        "follow_up_messages" => tl!("Follow up"),
        "write_message" => tl!("Write a message"),
        "make_file" => tl!("Made a file"),
        "change_instructions" => tl!("Standing instructions"),
        "propose_agent" => tl!("New agent"),
        "add_event" => tl!("New event"),
        "add_person" => tl!("New contact"),
        "add_task" => tl!("New task"),
        "add_note" => tl!("New note"),
        "change_event" | "change_person" | "change_task" | "change_note" => tl!("Edit"),
        "delete_items" => tl!("Delete"),
        "update_plan" => tl!("Updated the plan"),
        "recall" => tl!("Looked in memory"),
        "remember" => tl!("Remembered"),
        "update_memory" => tl!("Changed a memory"),
        "forget_memory" => tl!("Forgot a memory"),
        SCRIPT => tl!("Ran a script"),
        "check_script" => tl!("Checked a script"),
        KEEP => tl!("Keep a script"),
        ASK => tl!("Asked the model"),
        FIND_TOOLS => tl!("Looked for tools"),
        "load_tools" => tl!("Loaded tools"),
        helpers::DELEGATE => tl!("Asked a helper"),
        MCP | CALL_MCP => tl!("MCP tool"),
        // Chrome's own (its card's line says what it did there: "Look at a Chrome tab: …").
        chrome if chrome.starts_with(CHROME) => tl!("Chrome"),
        other => other,
    }
}

fn tool_icon(tool: &str) -> Icon {
    match tool {
        "list_folders" | "create_folder" => Icon::Folder,
        "find_messages" | "grep_messages" | FIND_TOOLS => Icon::Search,
        "read_message" | "read_thread" | "read_file" | "selected_messages" => Icon::Read,
        "look_at_files" => Icon::Image,
        "everything_with" => Icon::People,
        "find_events" | "add_event" | "change_event" => Icon::Calendar,
        "find_people" | "add_person" | "change_person" => Icon::People,
        "find_tasks" | "add_task" | "change_task" | "find_deals" | "add_deal" | "change_deal" | "link_deal" => Icon::Task,
        "find_notes" | "add_note" | "change_note" => Icon::Note,
        "move_messages" => Icon::Move,
        "delete_messages" | "delete_items" | "delete_rule" => Icon::Delete,
        "mark_messages" | "follow_up_messages" => Icon::Flag,
        "categorize_messages" => Icon::Tag,
        "add_rule" | "list_rules" | "change_rule" => Icon::Rules,
        "write_message" => Icon::NewMail,
        "make_file" => Icon::Attach,
        "change_instructions" => Icon::Edit,
        helpers::DELEGATE => Icon::Sparkle,
        _ => Icon::Steps,
    }
}

/// The answer as it comes: what it's thought (its end) until it says something, then what it's
/// said so far. That it's working is the status's over the box, once (`status`).
fn coming(ui: &mut Ui, t: &Tokens, a: &mut AssistantUi, chat: &Chat, part: Option<(&str, &str)>, acts: &mut Vec<Action>) {
    ui.add_space(sizes::GAP_S);
    let (text, thinking) = part.unwrap_or_default();
    if text.trim().is_empty() && !thinking.trim().is_empty() {
        reasoning::coming(ui, t, chat, thinking);
        return;
    }
    if !text.trim().is_empty() {
        markdown::show(ui, &mut a.markdown, ui.make_persistent_id(("assistant-coming", &chat.id)), &chat.id, text, acts);
    }
}

/// Why the chat stopped: the model couldn't be asked, or it took too many steps.
fn trouble(ui: &mut Ui, t: &Tokens, error: &str) {
    ui.add_space(sizes::GAP_S);
    ui.horizontal_wrapped(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        icons::paint(ui.painter(), r, Icon::Warning, t.warn);
        ui.label(RichText::new(error).small().color(t.dim));
    });
}

/// Several changes that may go together wait in `chat`, as the engine's list says (`review`,
/// the one the review inbox ticks from): Approve all and Decline all each say how many they
/// take and send exactly that set, by call, so neither reaches what its count leaves out, nor
/// anything proposed after it was shown. Decline all's count includes a loop's message, which
/// is approved on its own card (owner decision 1). What's left out of approving is said, each
/// with why; and what came of the last set decided here.
fn decide_all(ui: &mut Ui, s: &Session, t: &Tokens, st: &mut UiState, chat: &Chat, acts: &mut Vec<Action>) {
    use super::waiting::together;
    let review = &st.assistant.review.items;
    let set = |approve: bool| -> Vec<(String, String)> {
        together::set_of(review, Some(chat.id.as_str()), approve).map(|i| (i.chat.clone(), i.call.clone())).collect()
    };
    let (approving, declining) = (set(true), set(false));
    if approving.len() > 1 || declining.len() > 1 {
        ui.add_space(sizes::GAP_S);
        let mut decided = None;
        ui.horizontal(|ui| {
            let approve = tf!("Approve all {n}", n = approving.len());
            if approving.len() > 1 && widgets::pane_button(ui, ButtonKind::Primary, &approve, t, true).clicked() {
                decided = Some(true);
            }
            let decline = tf!("Decline all {n}", n = declining.len());
            if declining.len() > 1 && widgets::pane_button(ui, ButtonKind::Secondary, &decline, t, true).clicked() {
                decided = Some(false);
            }
        });
        for (i, why) in together::left_out(review, &chat.id) {
            let line = format!("{} · {}", crate::i18n::line(i.line.as_ref(), &i.what), together::alone_said(why));
            ui.add(egui::Label::new(RichText::new(line).small().color(t.dim)).wrap());
        }
        if let Some(approve) = decided {
            let items = if approve { approving } else { declining };
            acts.push(Action::Decision(super::waiting::ToDecision::Together { chat: Some(chat.id.clone()), items, approve }));
        }
    }
    together::summary(ui, s, t, &mut st.assistant.picked, Some(chat.id.as_str()), acts);
}
