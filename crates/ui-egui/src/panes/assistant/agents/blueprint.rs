//! One of MailCraft's own agents, shown (design 6.3): the blueprint and its instances at the
//! start, the live chat of the instance picked beside them.
//!
//! Over both, one row: the agent's name and state, and what can be done to it today (run its
//! trigger now, pause it or resume it), then what it's for with its model and cost. The start
//! column lists what needs the person, its conversations by how each stands (running, waiting
//! for the person, and the earlier ones folded with their count), its triggers and what it's
//! granted. The other column is the chat's own view: its turns, its cards, where a waiting
//! decision is answered as in the Chat tab, and its box to write in. The conversation
//! shown is the one that needs the person, else the one at work, else the newest, until the
//! person picks another; it never changes by itself after that.
//!
//! Without room for two columns the start column is shown alone, and a conversation picked is
//! shown in its place, with the way back over it.

use std::collections::HashSet;

use egui::{RichText, Sense, Stroke, Ui, vec2};
use mailcraft_engine::model::dates;
use mailcraft_engine::{AgentBox, AgentInstance, AutomationOrigin, InstanceStanding, Session};
use serde_json::json;

use super::board::facts;
use super::list::{INSET, TIGHT};
use super::{Row, State};
use crate::icons::{self, Icon};
use crate::panes::assistant::switcher;
use crate::sizes::{BODY, CAPTION, CONTROL_RADIUS, GAP_M, GAP_S, PANE_CONTROL_H};
use crate::theme::{self, Tokens};
use crate::{Action, UiState, widgets};

/// The start column's width: a conversation's name and when it last changed read in it.
const SUMMARY_W: f32 = 320.0;
/// The least room the chat beside it needs: its cards' buttons side by side.
const CHAT_LEAST: f32 = 400.0;
/// A conversation's row: its name over what started it, when and what it cost.
const ROW_H: f32 = 44.0;
/// The room either side of the line between the two columns: [`GAP_S`], as a margin takes it.
const GAP_S_I8: i8 = 8;

/// The conversation of the agent picked that's shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Pick {
    /// Not chosen yet: the one that needs the person, else the one at work, else the newest.
    #[default]
    Unset,
    /// A new one, begun by what's said next (the Assistant's alone).
    New,
    Chat(String),
}

/// The groups of an agent's conversations folded: the earlier ones until the person unfolds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Folded {
    running: bool,
    waiting: bool,
    earlier: bool,
}

impl Default for Folded {
    fn default() -> Self {
        Folded { running: false, waiting: false, earlier: true }
    }
}

/// A group of conversations, as the start column lists them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Running,
    Waiting,
    Earlier,
}

impl Group {
    fn heading(self) -> &'static str {
        match self {
            Group::Running => tl!("Running"),
            Group::Waiting => tl!("Waiting for you"),
            Group::Earlier => tl!("Earlier"),
        }
    }

    fn of(standing: InstanceStanding) -> Group {
        match standing {
            InstanceStanding::Running => Group::Running,
            InstanceStanding::Waiting => Group::Waiting,
            InstanceStanding::Failed | InstanceStanding::Done => Group::Earlier,
        }
    }

    fn folded(self, f: &mut Folded) -> &mut bool {
        match self {
            Group::Running => &mut f.running,
            Group::Waiting => &mut f.waiting,
            Group::Earlier => &mut f.earlier,
        }
    }
}

/// Whether there's room for the summary and the chat side by side.
fn two_columns(ui: &Ui) -> bool {
    ui.available_width() >= SUMMARY_W + CHAT_LEAST
}

/// Agent `b` shown in `ui`. `lead` draws what goes first in its head's row (the board's
/// Collapse).
pub(super) fn show(s: &mut Session, st: &mut UiState, ui: &mut Ui, r: &Row, b: &AgentBox, acts: &mut Vec<Action>, lead: &mut dyn FnMut(&mut Ui)) {
    head(s, st, ui, r, b, acts, lead);
    ui.separator();
    let chat = chat_shown(st, b);
    if two_columns(ui) {
        st.assistant.agents.reading = false;
        let (t, rtl) = (st.tokens, crate::i18n::current().rtl());
        let side = if rtl { egui::Panel::right("assistant-agent-summary") } else { egui::Panel::left("assistant-agent-summary") };
        // One line between the two columns, and room either side of it.
        let gap = egui::Margin { left: if rtl { GAP_S_I8 } else { 0 }, right: if rtl { 0 } else { GAP_S_I8 }, top: 0, bottom: 0 };
        let column = side
            .resizable(false)
            .show_separator_line(false)
            .exact_size(SUMMARY_W)
            .frame(egui::Frame::new().inner_margin(gap))
            .show(ui, |ui| summary(s, st, ui, b, chat.as_deref(), acts));
        let edge = column.response.rect;
        ui.painter().vline(if rtl { edge.left() } else { edge.right() }, edge.y_range(), Stroke::new(1.0, t.border));
        let gap = egui::Margin { left: if rtl { 0 } else { GAP_S_I8 }, right: if rtl { GAP_S_I8 } else { 0 }, top: 0, bottom: 0 };
        egui::Frame::new().inner_margin(gap).show(ui, |ui| conversation_of(s, st, ui, b, chat.as_deref(), acts));
    } else if st.assistant.agents.reading {
        let t = st.tokens;
        crate::bidi::horizontal(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
            icons::paint(ui.painter(), rect, Icon::Back, t.dim);
            if ui.link(RichText::new(tf!("Back to {chat}", chat = widgets::shorten(&r.name, 60))).small()).clicked() {
                st.assistant.agents.reading = false;
            }
        });
        conversation_of(s, st, ui, b, chat.as_deref(), acts);
    } else {
        summary(s, st, ui, b, chat.as_deref(), acts);
    }
}

/// The head: the agent's name and state, then, at the row's end, what can be done to it today;
/// under them, what it's for with its model and what it cost today.
fn head(s: &Session, st: &mut UiState, ui: &mut Ui, r: &Row, b: &AgentBox, acts: &mut Vec<Action>, lead: &mut dyn FnMut(&mut Ui)) {
    let t = st.tokens;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP_S;
        lead(ui);
        let buttons = buttons_width(ui, b);
        let room = (ui.available_width() - buttons).max(0.0);
        ui.allocate_ui_with_layout(vec2(room, PANE_CONTROL_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let ink = if r.state == State::Failed { t.danger } else { t.dim };
            let state = ui.painter().layout_no_wrap(r.state.label().to_string(), theme::regular(CAPTION), ink);
            let name_w = (ui.available_width() - state.size().x - GAP_S).max(0.0);
            let name = widgets::one_line(ui, &r.name, theme::semibold(BODY), t.text, name_w);
            let (rect, said) = ui.allocate_exact_size(name.size(), Sense::hover());
            said.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, &r.name));
            ui.painter().galley(rect.min, name, t.text);
            ui.label(RichText::new(r.state.label()).font(theme::regular(CAPTION)).color(ink));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| buttons_drawn(st, ui, b, acts));
    });
    let about: Vec<String> = [facts::purpose_said(b)].into_iter().filter(|p| !p.is_empty()).chain(facts::model_said(s, b)).collect();
    if !about.is_empty() {
        ui.add(egui::Label::new(RichText::new(about.join(" · ")).font(theme::regular(CAPTION)).color(t.dim)).truncate());
    }
}

/// The triggers of `b` that can be run or turned on and off: none while its plugin is off.
fn triggers_usable(b: &AgentBox) -> bool {
    !b.triggers.is_empty() && !b.plugin_off
}

/// How wide the head's buttons are, to leave them their room.
fn buttons_width(ui: &Ui, b: &AgentBox) -> f32 {
    if !triggers_usable(b) {
        return 0.0;
    }
    let w =
        |label: &str| ui.painter().layout_no_wrap(tl!(label).to_string(), theme::regular(BODY), egui::Color32::PLACEHOLDER).size().x + 24.0 + GAP_S;
    let turn = if b.triggers.iter().all(|x| x.off) { w("Resume") } else { w("Pause") };
    if b.triggers.len() == 1 { turn + w("Run now") } else { turn }
}

/// What can be done to agent `b` from its head today: its trigger run now (one that has
/// several runs each from its own row), and all of them paused or resumed.
fn buttons_drawn(st: &mut UiState, ui: &mut Ui, b: &AgentBox, acts: &mut Vec<Action>) {
    if !triggers_usable(b) {
        return;
    }
    let t = st.tokens;
    let off = b.triggers.iter().all(|x| x.off);
    if widgets::pane_button(ui, widgets::ButtonKind::Secondary, if off { "Resume" } else { "Pause" }, &t, true).clicked() {
        for x in b.triggers.iter().filter(|x| x.off == off) {
            acts.push(Action::Run("automation.turn", json!({"name": x.name, "on": off})));
        }
    }
    if let [one] = b.triggers.as_slice()
        && widgets::pane_button(ui, widgets::ButtonKind::Secondary, "Run now", &t, true).clicked()
    {
        run_now(st, &one.name, acts);
    }
}

/// Trigger `name` run now: its run's conversation is the one shown once it begins.
fn run_now(st: &mut UiState, name: &str, acts: &mut Vec<Action>) {
    acts.push(Action::Run("automation.run", json!({"name": name})));
    st.assistant.agents.conversation = Pick::Unset;
}

/// The conversation of `b` shown: the one picked while it's still its own, a new one, else the
/// one that needs the person, the one at work, its standing one, or its newest.
fn chat_shown(st: &mut UiState, b: &AgentBox) -> Option<String> {
    let its = |id: &str| b.instances.iter().any(|i| i.chat == id);
    let a = &mut st.assistant;
    let current = a.chat.clone().filter(|id| its(id));
    // A new one begun by what was said: it's the one shown from now on.
    if let (Pick::New, Some(id)) = (&a.agents.conversation, current) {
        a.agents.conversation = Pick::Chat(id);
    }
    if let Pick::Chat(id) = &a.agents.conversation
        && !its(id)
    {
        a.agents.conversation = Pick::Unset;
    }
    if a.agents.conversation == Pick::Unset {
        let first = |standing: InstanceStanding| b.counted().find(|i| i.standing == standing && !i.locked).map(|i| i.chat.clone());
        let standing = b.agent.standing_chat.clone().filter(|id| its(id));
        let newest = b.counted().find(|i| !i.locked).map(|i| i.chat.clone());
        if let Some(id) = first(InstanceStanding::Waiting).or_else(|| first(InstanceStanding::Running)).or(standing).or(newest) {
            a.agents.conversation = Pick::Chat(id);
        }
    }
    match &a.agents.conversation {
        Pick::Chat(id) => Some(id.clone()),
        Pick::Unset | Pick::New => None,
    }
}

/// The chat column: conversation `chat` in the chat's own view; with none, a new chat of the
/// Assistant's, or that another agent has none yet.
fn conversation_of(s: &mut Session, st: &mut UiState, ui: &mut Ui, b: &AgentBox, chat: Option<&str>, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let locked = chat.is_some_and(|id| b.instances.iter().any(|i| i.chat == id && i.locked));
    if locked {
        ui.add_space(GAP_M);
        ui.add(egui::Label::new(RichText::new(switcher::locked_why()).color(t.dim)).wrap());
        return;
    }
    match chat {
        Some(id) => {
            // The conversation picked: shown, whatever the Chat tab showed last.
            if st.assistant.chat.as_deref() != Some(id) {
                st.assistant.select_chat(Some(id.to_string()));
            }
        }
        // A new one is the Assistant's to begin: another agent's begin with its triggers.
        None if b.agent.built_in() => {
            if st.assistant.chat.is_some() {
                st.assistant.select_chat(None);
            }
        }
        None => {
            widgets::empty_state(ui, &t, Icon::Conversation, tl!("No conversations yet"));
            return;
        }
    }
    crate::panes::assistant::conversation(s, st, ui, acts, None);
}

/// The start column: what needs the person, the agent's conversations, its triggers and what
/// it's granted.
fn summary(s: &Session, st: &mut UiState, ui: &mut Ui, b: &AgentBox, shown: Option<&str>, acts: &mut Vec<Action>) {
    egui::ScrollArea::vertical().id_salt("assistant-agent-summary-scroll").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = TIGHT;
        needs_you(st, ui, b);
        conversations(s, st, ui, b, shown);
        triggers(s, st, ui, b, acts);
        grants(s, st, ui, b);
    });
}

/// A heading of the start column.
fn heading(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.add_space(GAP_S);
    let said = ui.label(RichText::new(text).font(theme::semibold(CAPTION)).color(t.dim));
    ui.ctx().accesskit_node_builder(said.id, |node| node.set_role(egui::accesskit::Role::Heading));
}

/// `text` with how many, as a heading says it.
fn counted(text: &str, n: usize) -> String {
    format!("{text} ({})", crate::i18n::number(u64::try_from(n).unwrap_or(u64::MAX)))
}

/// What needs the person: the changes the review inbox lists from this agent's conversations,
/// each going to its conversation, where it's decided on its card.
fn needs_you(st: &mut UiState, ui: &mut Ui, b: &AgentBox) {
    let t = st.tokens;
    let items: Vec<(String, String)> = st
        .assistant
        .review
        .items
        .iter()
        .filter(|i| i.agent == b.agent.id)
        .map(|i| {
            let what = if i.what.is_empty() {
                crate::panes::assistant::turns::tool_title(&i.tool).to_string()
            } else {
                crate::i18n::line(i.line.as_ref(), &i.what)
            };
            (i.chat.clone(), what)
        })
        .collect();
    if items.is_empty() {
        return;
    }
    heading(ui, &t, &counted(tl!("Needs you"), items.len()));
    for (n, (chat, what)) in items.into_iter().enumerate() {
        let link = ui.push_id(("assistant-agent-needs", n), |ui| {
            ui.add(egui::Label::new(RichText::new(&what).color(t.accent)).truncate().sense(Sense::click()))
        });
        if link.inner.on_hover_text(&what).clicked() {
            pick(st, Pick::Chat(chat));
        }
    }
}

/// Conversation `pick` is the one shown from now on (in the summary's place, without room for
/// both).
fn pick(st: &mut UiState, to: Pick) {
    st.assistant.agents.conversation = to;
    st.assistant.agents.reading = true;
}

/// The agent's conversations, by how each stands: those running, those waiting for the person,
/// and the earlier ones, folded with their count until the person unfolds them. Helpers aren't
/// among them: each opens from the conversation that started it.
fn conversations(s: &Session, st: &mut UiState, ui: &mut Ui, b: &AgentBox, shown: Option<&str>) {
    let t = st.tokens;
    heading(ui, &t, tl!("Conversations"));
    // A new one is the Assistant's to begin.
    if b.agent.built_in() {
        let new = ui.add(egui::Label::new(RichText::new(tl!("New chat")).color(t.accent)).sense(Sense::click()));
        widgets::named(ui, &new, tl!("New chat"), true, None);
        if new.clicked() {
            st.assistant.select_chat(None);
            st.assistant.focus = true;
            pick(st, Pick::New);
        }
    }
    let handoffs: HashSet<&str> = s.browser_handoff_chats().collect();
    let costs = s.ai_cost_today_by_chat();
    for group in [Group::Running, Group::Waiting, Group::Earlier] {
        let of: Vec<&AgentInstance> = b.counted().filter(|i| Group::of(i.standing) == group).collect();
        let folded = *group.folded(&mut st.assistant.agents.folded);
        if fold(ui, &t, &counted(group.heading(), of.len()), folded).clicked() {
            *group.folded(&mut st.assistant.agents.folded) = !folded;
        }
        if folded {
            continue;
        }
        for i in of {
            let cost = costs.get(i.chat.as_str()).copied();
            if instance(s, ui, &t, i, shown == Some(i.chat.as_str()), cost, &handoffs).clicked() {
                pick(st, Pick::Chat(i.chat.clone()));
            }
        }
    }
}

/// A group's heading, with the arrow at its start that folds it: pointing down while it's open.
fn fold(ui: &mut Ui, t: &Tokens, label: &str, folded: bool) -> egui::Response {
    let words = ui.painter().layout_no_wrap(label.to_string(), theme::regular(BODY), t.text);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), PANE_CONTROL_H), Sense::click());
    widgets::named(ui, &resp, label, true, None);
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(!folded));
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, f32::from(CONTROL_RADIUS), t.hover_row);
    }
    if resp.has_focus() {
        p.rect_stroke(rect.shrink(1.0), f32::from(CONTROL_RADIUS), Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
    }
    let m = crate::bidi::Mirror::new(rect);
    let arrow = egui::Rect::from_center_size(m.pos(egui::pos2(rect.min.x + TIGHT + 6.0, rect.center().y)), vec2(12.0, 12.0));
    icons::paint(p, arrow, if folded { crate::bidi::later() } else { Icon::ChevronDown }, t.dim);
    let x = rect.min.x + TIGHT + 12.0 + TIGHT;
    p.galley(egui::pos2(m.start(x, words.size().x), rect.center().y - words.size().y / 2.0), words, t.text);
    resp
}

/// What started a conversation, in words: nothing for one the person began.
fn started_by(origin: Option<AutomationOrigin>) -> Option<&'static str> {
    Some(match origin? {
        AutomationOrigin::Schedule => tl!("Schedule"),
        AutomationOrigin::MailArrival => tl!("As mail arrives in the Inbox"),
        AutomationOrigin::RunNow => tl!("Run now"),
        AutomationOrigin::Loop => tl!("Open loop"),
    })
}

/// A conversation's row: its name over what started it, how it ended, when it last changed and
/// what it cost today. Lit while it's the one shown.
fn instance(s: &Session, ui: &mut Ui, t: &Tokens, i: &AgentInstance, on: bool, cost: Option<u64>, handoffs: &HashSet<&str>) -> egui::Response {
    let head = s.ai.assistant.heads().find(|h| h.id == i.chat);
    let title = head.map(switcher::chat_name).unwrap_or_default();
    let ended =
        head.filter(|_| Group::of(i.standing) == Group::Earlier).and_then(|h| switcher::Standing::of(s, h, handoffs.contains(h.id.as_str())).said());
    let when = if i.locked { tl!("Locked").to_string() } else { crate::i18n::date(&dates::when_text(i.updated, &s.clock)) };
    let cost = cost.map(mailcraft_engine::money_said);
    let under: Vec<String> =
        started_by(i.origin).map(str::to_string).into_iter().chain(ended.map(str::to_string)).chain([when]).chain(cost).collect();
    let under = under.join(" · ");
    let (rect, resp) =
        ui.push_id(("assistant-agent-conversation", &i.chat), |ui| ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click())).inner;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &title));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_description(under.as_str()));
    let p = ui.painter();
    if on || resp.hovered() {
        p.rect_filled(rect, f32::from(CONTROL_RADIUS), if on { t.accent_soft } else { t.hover_row });
    }
    if resp.has_focus() {
        p.rect_stroke(rect.shrink(1.0), f32::from(CONTROL_RADIUS), Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
    }
    let m = crate::bidi::Mirror::new(rect);
    let inner = rect.shrink2(vec2(INSET, TIGHT));
    let top = widgets::one_line(ui, &title, theme::regular(BODY), t.text, inner.width());
    let ink = if i.standing == InstanceStanding::Failed { t.danger } else { t.dim };
    let line = widgets::one_line(ui, &under, theme::regular(CAPTION), ink, inner.width());
    p.galley(egui::pos2(m.start(inner.min.x, top.size().x), inner.min.y), top, t.text);
    p.galley(egui::pos2(m.start(inner.min.x, line.size().x), inner.max.y - line.size().y), line, t.dim);
    resp
}

/// The agent's triggers: each one's name and whether it's on, when it runs, and its next run
/// or how its last went. One of several is run from its own row.
fn triggers(s: &Session, st: &mut UiState, ui: &mut Ui, b: &AgentBox, acts: &mut Vec<Action>) {
    if b.triggers.is_empty() {
        return;
    }
    let t = st.tokens;
    heading(ui, &t, tl!("Triggers"));
    let several = b.triggers.len() > 1 && triggers_usable(b);
    for x in &b.triggers {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP_S;
            ui.add(egui::Label::new(RichText::new(&x.name).font(theme::regular(BODY)).color(t.text)).truncate());
            ui.label(RichText::new(if x.off { tl!("Off") } else { tl!("On") }).font(theme::regular(CAPTION)).color(t.dim));
            if several && ui.link(RichText::new(tl!("Run now")).small()).clicked() {
                run_now(st, &x.name, acts);
            }
        });
        let next = x.next.map(|at| tf!("Next run {when}", when = crate::i18n::date(&dates::when_text(at, &s.clock))));
        let said: Vec<String> = [crate::backstage::when_said(s, &x.when)].into_iter().chain(next).collect();
        ui.add(egui::Label::new(RichText::new(said.join(" · ")).font(theme::regular(CAPTION)).color(t.dim)).wrap());
        if let Some(last) = x.last.as_ref().and_then(|run| facts::last_said(s, run)) {
            ui.add(egui::Label::new(RichText::new(last).font(theme::regular(CAPTION)).color(t.dim)).wrap());
        }
        if let Some(why) = x.last.as_ref().map(|run| run.why.as_str()).filter(|why| !why.is_empty()) {
            ui.add(egui::Label::new(RichText::new(why).font(theme::regular(CAPTION)).color(t.danger)).wrap());
        }
    }
}

/// What the agent is granted: the accounts whose mail it may read, and what else it may use.
fn grants(s: &Session, st: &UiState, ui: &mut Ui, b: &AgentBox) {
    let t = st.tokens;
    heading(ui, &t, tl!("Grants"));
    for part in facts::grants_said(s, b) {
        ui.add(egui::Label::new(RichText::new(part).font(theme::regular(BODY)).color(t.text)).wrap());
    }
}
