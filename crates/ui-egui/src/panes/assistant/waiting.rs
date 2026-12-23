//! What waits for the person, from every chat, automation, open loop and AI agent: the review
//! inbox. Every decision is gathered once (`rows.rs`) and counted once, the chat shown's too:
//! each change MailCraft's AI proposes (Allow or Deny, as Approve and Decline on its card), as
//! the engine lists it (`listed.rs`); each open loop handed to the person; and each command or
//! proposal an agent asks, with what it's about as the asking window says it (Allow, Always
//! allow where that window offers it, or Deny, answered as there; a script, a proposal, or
//! anything that window shows in full before it's answered, is brought to it instead; a proposal
//! put off with Later stays listed, and one that ended unanswered is said so). Grouped by chat
//! or automation, newest first, shown by kind (All, Automations, Chats, Agents); the changes
//! that may go with others, as the engine says (`together.rs`), ticked and approved or declined
//! together, what came of that said, and what was approved here undone from here
//! (`selection.rs`). A loop's message, its first too, is opened on its card, never approved
//! from here. The expanded assistant lists it in a rail beside the chat, with the chat's model,
//! the mail it may read, its browser and how its changes are asked; the narrow pane, in a banner
//! over the chat. A decision has its buttons in one place in view: the chat shown's are on its
//! cards, which its row here leads to, and an ask in front in its window is answered there.
//! Each row is a stop for the keyboard that says what its decision needs next (`route.rs`).

use std::collections::BTreeSet;

use egui::{Margin, RichText, Ui};
use mailcraft_engine::allowing::AllowSource;
use mailcraft_engine::{AiProfile, Chat, Session};
use serde_json::json;

use super::pickers;
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, UiState, widgets};

mod listed;
mod route;
mod rows;
mod selection;
pub(super) mod together;

pub(crate) use listed::Review;
pub(crate) use route::Route;
use rows::{By, Item, Ticket};
pub(crate) use rows::{DecisionId, count};
pub(crate) use selection::{Picked, Segment};
pub(crate) use together::Batch;

/// What a row of Waiting for you, or a set decided together, asks the window for.
pub enum ToDecision {
    /// The card of chat `chat`'s proposal `call` shown: the chat, scrolled to it.
    Card { chat: String, call: String },
    /// An open loop shown in Open loops.
    Loop(String),
    /// A set of what MailCraft's AI proposed decided together, exactly as it was shown: by chat
    /// and call (`review.decide`), from chat `chat`'s Approve all or Decline all, or (none) the
    /// review inbox's ticks. A proposal that came after the set was shown isn't in it.
    Together { chat: Option<String>, items: Vec<(String, String)>, approve: bool },
}

/// The rail's width: the narrowest the assistant's pane is.
pub(super) fn rail_width() -> f32 {
    f32::from(*mailcraft_engine::ASSISTANT_WIDTH.start())
}

/// The least room the expanded assistant needs for its rail beside a chat that reads well.
pub(super) fn rail_room() -> f32 {
    3.0 * rail_width()
}

/// Whether an outside AI agent asks or proposed anything that's listed: what waits is shown
/// though no model is set up (people who use outside agents only).
pub(super) fn agents_listed(st: &UiState) -> bool {
    !st.agents.asks.is_empty() || st.agents.proposals.ended().next().is_some()
}

/// The decisions listed now, in the order the list shows them: what Next decision steps
/// through while the list isn't drawn. The rail lists the chat shown's first; the banner
/// leaves them to their cards, right under it.
pub(crate) fn listed_now(s: &Session, st: &UiState) -> Vec<DecisionId> {
    let (here, elsewhere): (Vec<Item>, Vec<Item>) = rows::waiting(s, st, st.assistant.chat.as_deref()).into_iter().partition(Item::here);
    let here = if st.assistant.rail { here } else { Vec::new() };
    here.into_iter().chain(elsewhere).map(|i| i.id).collect()
}

/// The items of the kind shown, and the kinds there are; what's ticked and no longer shown is
/// let go.
fn shown_of(st: &mut UiState, items: Vec<Item>) -> (Vec<Item>, BTreeSet<Segment>) {
    let kinds: BTreeSet<Segment> = items.iter().map(|i| i.kind).collect();
    let segment = st.assistant.picked.segment;
    let items: Vec<Item> = items.into_iter().filter(|i| segment == Segment::All || i.kind == segment).collect();
    let tickable: BTreeSet<(String, String)> = items
        .iter()
        .filter_map(|i| match (&i.chat, &i.by) {
            (Some((chat, _)), By::Call { call, alone: None }) => Some((chat.clone(), call.clone())),
            _ => None,
        })
        .collect();
    st.assistant.picked.keep_shown(&tickable);
    (items, kinds)
}

/// The list: its segments, Approve and Decline selected where any change may be ticked, what
/// came of the last set decided here, the chat shown's decisions (each leading to its card;
/// `compact`, the banner's: one line leading to the first, its card being right under it),
/// a row for each of the others, and what was approved here lately.
fn list(ui: &mut Ui, s: &Session, t: &Tokens, st: &mut UiState, items: Vec<Item>, compact: bool, acts: &mut Vec<Action>) {
    let (items, kinds) = shown_of(st, items);
    selection::segments(ui, t, &mut st.assistant.picked, &kinds);
    // Ticks only where there are two or more to decide together.
    let ticks = items.iter().filter(|i| matches!(i.by, By::Call { alone: None, .. })).count() > 1;
    if ticks {
        selection::decide_ticked(ui, t, &mut st.assistant.picked, acts);
    }
    together::summary(ui, s, t, &mut st.assistant.picked, None, acts);
    let (here, elsewhere): (Vec<Item>, Vec<Item>) = items.into_iter().partition(Item::here);
    let order: Vec<DecisionId> = here.iter().chain(&elsewhere).map(|i| i.id.clone()).collect();
    st.assistant.route.restore(&order);
    if compact {
        st.assistant.route.unlisted(here.iter().map(|i| &i.id));
        in_this_chat(ui, t, &here, acts);
    } else if !here.is_empty() {
        ui.label(RichText::new(tl!("In this chat")).small().color(t.dim));
        rows(ui, t, st, &here, false, acts);
    }
    if !elsewhere.is_empty() {
        rows(ui, t, st, &elsewhere, ticks, acts);
    } else if !compact {
        ui.label(RichText::new(tl!("No other requests")).color(t.dim));
    }
    selection::approved_lately(ui, s, t, &mut st.assistant.picked, acts);
}

/// The banner's line for what the chat shown itself proposes (`here`), counted over it: its
/// cards are right under the banner, and Show in chat brings the first into view.
fn in_this_chat(ui: &mut Ui, t: &Tokens, here: &[Item], acts: &mut Vec<Action>) {
    let Some((Some((chat, _)), By::Card { call })) = here.first().map(|i| (&i.chat, &i.by)) else { return };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tl!("In this chat")).small().color(t.dim));
        if ui.small_button(tl!("Show in chat")).clicked() {
            acts.push(Action::Decision(ToDecision::Card { chat: chat.clone(), call: call.clone() }));
        }
    });
    ui.add_space(crate::sizes::GAP_S);
}

/// The heading over what waits: how many decisions, each counted once.
fn counted(items: &[Item]) -> String {
    match rows::live(items) {
        0 => tl!("Waiting for you").to_string(),
        n => tf!("Waiting for you: {n}", n = n),
    }
}

/// The narrow pane's banner: what waits elsewhere than the chat shown, when anything does,
/// under how many decisions wait in all, the chat shown's counted with them (its cards are
/// right under the banner, which leads to them in one line). With only the chat shown's
/// waiting there's no banner: its cards say so themselves, and Activity counts them.
pub(super) fn banner(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let items = rows::waiting(s, st, st.assistant.chat.as_deref());
    if items.iter().all(Item::here) {
        st.assistant.route.restore(&[]);
        return;
    }
    let t = st.tokens;
    ui.add_space(4.0);
    egui::Frame::new().fill(t.accent_soft).corner_radius(crate::sizes::SURFACE_RADIUS).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // Its count, and the way into the whole list beside the chat (the head's Dock
        // assistant, which takes the keyboard, is the way back).
        ui.horizontal(|ui| {
            heading_words(ui, &t, &counted(&items));
            if !st.assistant.expanded {
                ui.with_layout(crate::bidi::row_from_end(egui::Align::Center), |ui| {
                    if ui.small_button(tl!("Review all")).clicked() {
                        acts.push(Action::Review);
                        st.assistant.focus_workspace_button = true;
                    }
                });
            }
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("assistant-waiting-banner").max_height(BANNER_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
            list(ui, s, &t, st, items, true, acts);
        });
    });
    ui.add_space(4.0);
}

/// The tallest the banner's list grows before it scrolls, in points: a few rows, the chat below
/// kept in view.
const BANNER_HEIGHT: f32 = 160.0;

/// The expanded assistant's rail: what waits, then the chat shown's facts (where a model is
/// set up).
pub(super) fn rail(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    egui::Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("assistant-rail").auto_shrink([false, false]).show(ui, |ui| {
            let items = rows::waiting(s, st, st.assistant.chat.as_deref());
            heading(ui, &t, &counted(&items));
            if items.is_empty() {
                st.assistant.route.restore(&[]);
                ui.label(RichText::new(tl!("Nothing waits for you")).color(t.dim));
                // What was decided from here is still said, and undone, from here once nothing
                // waits.
                together::summary(ui, s, &t, &mut st.assistant.picked, None, acts);
                selection::approved_lately(ui, s, &t, &mut st.assistant.picked, acts);
            } else {
                list(ui, s, &t, st, items, false, acts);
            }
            if s.prefs.ai.profiles.is_empty() {
                return;
            }
            ui.add_space(crate::sizes::GAP_M);
            ui.separator();
            heading(ui, &t, tl!("This chat"));
            facts(s, st, ui);
        });
    });
}

/// A heading, said to a screen reader as one, and again when it changes.
fn heading(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.horizontal(|ui| heading_words(ui, t, text));
    ui.add_space(4.0);
}

/// A heading's mark and words, in the row `ui` is: said to a screen reader as a heading, and
/// again, once, when the words change (how many wait, as a reply comes to wait or is decided).
fn heading_words(ui: &mut Ui, t: &Tokens, text: &str) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
    icons::paint(ui.painter(), r, Icon::Sparkle, t.accent);
    let words = ui.label(RichText::new(text).font(crate::theme::semibold(crate::sizes::BODY)).color(t.text));
    ui.ctx().accesskit_node_builder(words.id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        node.set_live(egui::accesskit::Live::Polite);
        node.set_label(text);
    });
}

/// A row for each thing waiting, under where it's from once for each chat or automation (a chat
/// opens at the change's card with a click on its title, or, not read yet, with its button).
/// Each row's controls are named by which decision it is, not by where it's listed: listed in
/// another order, or with a row gone from above it, the keyboard stays on the decision it was
/// on, never on whichever took its place.
fn rows(ui: &mut Ui, t: &Tokens, st: &mut UiState, items: &[Item], ticks: bool, acts: &mut Vec<Action>) {
    let mut last: Option<&str> = None;
    for item in items {
        let from = item.chat.as_ref().map(|(id, _)| id.as_str());
        if from.is_none() || from != last {
            where_from(ui, t, item, acts);
        }
        last = from;
        let own = egui::UiBuilder::new().scope_id(egui::Id::unique(("assistant-waiting", &item.id)));
        ui.scope_builder(own, |ui| row(ui, t, st, item, ticks, acts));
        ui.add_space(crate::sizes::GAP_S);
    }
}

/// A row: a tick where it may go with others (`ticks`), what it is (a stop for the keyboard,
/// said with what it needs next) and is about, and its buttons. The row selected is lit; the
/// one the keyboard is in becomes the one selected.
fn row(ui: &mut Ui, t: &Tokens, st: &mut UiState, item: &Item, ticks: bool, acts: &mut Vec<Action>) {
    let selected = st.assistant.route.selected.as_ref() == Some(&item.id);
    let lit = ui.painter().add(egui::Shape::Noop);
    let drawn = ui.vertical(|ui| {
        let stop = ui
            .horizontal_top(|ui| {
                match (&item.chat, &item.by, ticks) {
                    (Some((chat, _)), By::Call { call, alone: None }, true) => {
                        ui.push_id("tick", |ui| selection::tick(ui, &mut st.assistant.picked, (chat, call), &item.what));
                    }
                    // The tick's place among the row's controls is kept, so the others are the
                    // same ones whether there are ticks or not.
                    _ => ui.skip_ahead_auto_ids(1),
                }
                ui.add(egui::Label::new(RichText::new(&item.what).color(t.text)).wrap().sense(egui::Sense::click()))
            })
            .inner;
        widgets::named(ui, &stop, &item.what, true, Some(selected));
        let next = route::next_step(item);
        ui.ctx().accesskit_node_builder(stop.id, |node| node.set_description(next.as_str()));
        if selected && st.assistant.route.takes_keyboard() {
            stop.request_focus();
            stop.scroll_to_me(Some(egui::Align::Center));
        }
        if stop.has_focus() {
            let ring = egui::Stroke::new(2.0, t.accent);
            ui.painter().rect_stroke(stop.rect.expand(2.0), f32::from(crate::sizes::CONTROL_RADIUS), ring, egui::StrokeKind::Outside);
        }
        if stop.clicked() && !route::held(ui) {
            lead(st, item, acts);
        }
        for line in said_under(item, ticks) {
            ui.add(egui::Label::new(RichText::new(line).small().color(t.dim)).wrap());
        }
        let answering = ui.horizontal_wrapped(|ui| answer(ui, st, item, acts)).inner;
        stop.has_focus() || answering
    });
    if selected {
        let fill = egui::Shape::rect_filled(drawn.response.rect.expand(2.0), f32::from(crate::sizes::CONTROL_RADIUS), t.hover_row);
        ui.painter().set(lit, fill);
    }
    // The keyboard in a row selects it (but while it's on its way to the row just selected: the
    // row it's leaving doesn't take the selection back); the selected row knows whether it's
    // still there.
    let within = drawn.inner;
    if within {
        st.assistant.route.keyboard_in(&item.id);
    }
    if st.assistant.route.selected.as_ref() == Some(&item.id) {
        st.assistant.route.within = within;
    }
}

/// Where an item is from, over it: another chat's title, which opens it at the change's card;
/// a chat opened by its button, named; an agent's, or a loop's, said.
fn where_from(ui: &mut Ui, t: &Tokens, item: &Item, acts: &mut Vec<Action>) {
    match (&item.chat, &item.by) {
        // Under "In this chat" already.
        (_, By::Card { .. }) => {}
        (Some((id, title)), By::Call { call, .. }) => {
            if ui.link(RichText::new(title).small()).on_hover_text(tl!("Open the chat")).clicked() {
                acts.push(Action::Decision(ToDecision::Card { chat: id.clone(), call: call.clone() }));
            }
        }
        // Its button opens it: one control for it, not two.
        (Some((_, title)), _) => {
            ui.label(RichText::new(title).small().color(t.dim));
        }
        (None, By::Loop(_)) => {
            ui.label(RichText::new(tl!("Open loop")).small().color(t.dim));
        }
        (None, _) => {
            ui.label(RichText::new(tl!("An AI agent asks")).small().color(t.dim));
        }
    }
}

/// What's said under an item: why it's left out of the ticks beside it (`ticks`), what it's
/// about, and where it's answered or how it ended when that isn't here.
fn said_under(item: &Item, ticks: bool) -> Vec<String> {
    let mut lines = Vec::new();
    if let (By::Call { alone: Some(why), .. }, true) = (&item.by, ticks) {
        lines.push(together::alone_said(*why).to_string());
    }
    lines.extend(item.about.iter().cloned());
    match &item.by {
        By::Ticket(Ticket { front: true, .. }) => lines.push(tl!("Answer it in the window that asks").to_string()),
        By::Ticket(Ticket { later: true, .. }) => lines.push(tl!("Put off").to_string()),
        By::Ended { .. } => lines.push(route::next_step(item)),
        _ => {}
    }
    lines
}

/// Where a row leads when it's pressed itself (a click, or Enter on it): to where its decision
/// is made, never to an answer. An agent's plain ask is answered by its buttons.
fn lead(st: &mut UiState, item: &Item, acts: &mut Vec<Action>) {
    match (&item.by, &item.chat) {
        (By::Call { call, .. } | By::Card { call }, Some((chat, _))) => {
            acts.push(Action::Decision(ToDecision::Card { chat: chat.clone(), call: call.clone() }))
        }
        (By::Open, Some((chat, _))) => acts.push(Action::OpenChat(chat.clone())),
        (By::Loop(id), _) => acts.push(Action::Decision(ToDecision::Loop(id.clone()))),
        (By::Ticket(Ticket { ticket, front: false, proposal, there, .. }), _) if *proposal || *there => st.agents.show_ask(*ticket),
        _ => {}
    }
}

/// An item's buttons, each telling a screen reader what it answers; whether the keyboard is on
/// one of them. None for what's answered elsewhere in view (the chat shown's card leads there;
/// the ask in front is answered in its window). A key held down presses none (`route::held`).
fn answer(ui: &mut Ui, st: &mut UiState, item: &Item, acts: &mut Vec<Action>) -> bool {
    let held = route::held(ui);
    let mut focused = false;
    let mut button = |ui: &mut Ui, label: &str| {
        let r = ui.button(label);
        ui.ctx().accesskit_node_builder(r.id, |node| node.set_description(item.what.as_str()));
        focused |= r.has_focus();
        r.clicked() && !held
    };
    match (&item.by, &item.chat) {
        (By::Call { call, .. }, Some((chat, _))) => {
            let decide = |approve: bool| Action::Run("assistant.decide", json!({"chat": chat, "call": call, "approve": approve}));
            if button(ui, tl!("Allow")) {
                acts.push(decide(true));
                st.assistant.picked.approved(chat, call, &item.what);
            }
            if button(ui, tl!("Deny")) {
                acts.push(decide(false));
            }
        }
        (By::Card { call }, Some((chat, _))) => {
            if button(ui, tl!("Show in chat")) {
                acts.push(Action::Decision(ToDecision::Card { chat: chat.clone(), call: call.clone() }));
            }
        }
        (By::Open, Some((chat, _))) => {
            if button(ui, tl!("Open the chat")) {
                acts.push(Action::OpenChat(chat.clone()));
            }
        }
        (By::Loop(id), _) => {
            if button(ui, tl!("Show")) {
                acts.push(Action::Decision(ToDecision::Loop(id.clone())));
            }
        }
        (By::Ticket(Ticket { front: true, .. }), _) => {}
        // A proposal is answered in the asking window, read there first: a row never allows it.
        (By::Ticket(Ticket { ticket, proposal: true, .. }), _) => {
            if button(ui, tl!("Show")) {
                st.agents.show_ask(*ticket);
            }
        }
        (By::Ticket(Ticket { ticket, there: true, .. }), _) => {
            if button(ui, tl!("Show in full")) {
                st.agents.show_ask(*ticket);
            }
        }
        (By::Ticket(Ticket { ticket, always, .. }), _) => {
            if button(ui, tl!("Allow")) {
                st.agents.answered.push((*ticket, true, false));
            }
            // What it would allow from now on is said in the asking window before it's made.
            if *always && button(ui, tl!("Always allow")) {
                st.agents.show_granting(*ticket);
            }
            if button(ui, tl!("Deny")) {
                st.agents.answered.push((*ticket, false, false));
            }
        }
        (By::Ended { id, .. }, _) => {
            if button(ui, tl!("Dismiss")) {
                st.agents.proposals.put_away(id);
            }
        }
        (By::Call { .. } | By::Card { .. } | By::Open, None) => {}
    }
    focused
}

/// The chat shown's model and the mail it may read, then where else a reply of it may reach
/// (the web, a browser, the model its helpers ask, the MCP servers turned on: fork issue 188),
/// and how its changes are asked. The rail's, and a new chat's in the narrow pane.
pub(super) fn facts(s: &Session, st: &UiState, ui: &mut Ui) {
    let t = st.tokens;
    let mut new = Chat::default();
    new.profile.clone_from(&st.assistant.profile);
    let chat = st.assistant.chat.as_deref().and_then(|id| s.ai.assistant.chat(id)).unwrap_or(&new);
    let fact = |ui: &mut Ui, name: &str, value: &str| {
        ui.label(RichText::new(name).small().color(t.dim));
        ui.add(egui::Label::new(RichText::new(value).color(t.text)).wrap());
        ui.add_space(crate::sizes::GAP_S);
    };
    match s.assistant_model(chat) {
        Ok(p) => {
            fact(ui, tl!("Model"), &format!("{} · {}", p.name, pickers::where_it_is(&p)));
            let mail = mail_it_reads(s, &p);
            let mail = if mail.is_empty() { tl!("None").to_string() } else { mail.join(", ") };
            fact(ui, tl!("Mail it may read"), &mail);
        }
        Err(e) => fact(ui, tl!("Model"), &e.to_string()),
    }
    let browser = pickers::chat_route(s, &st.assistant, Some(chat).filter(|c| !c.id.is_empty()))
        .map_or_else(|| tl!("Off").to_string(), |r| pickers::route_label(&r));
    fact(ui, tl!("Browser"), &browser);
    let ai = &s.prefs.ai;
    let web: Vec<String> = [
        ai.web_search.map(|provider| tf!("Search through {provider}", provider = provider.label())),
        ai.web_fetch.then(|| tl!("Pages by their links").to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();
    fact(ui, tl!("Web"), &if web.is_empty() { tl!("Off").to_string() } else { web.join(" · ") });
    // A helper asks the model for quick decisions, where one is chosen: else the chat's own.
    let decides = ai.uses.get(&mailcraft_engine::AiTask::Decision).and_then(|id| ai.profile(id));
    let own = s.assistant_model(chat).ok();
    let helpers = match (ai.helpers_off, decides.or(own.as_ref())) {
        (false, Some(p)) => format!("{} · {}", p.name, pickers::where_it_is(p)),
        _ => tl!("Off").to_string(),
    };
    fact(ui, tl!("Helpers"), &helpers);
    let servers: Vec<&str> = ai.mcp.iter().filter(|m| m.on).map(|m| m.name.as_str()).collect();
    fact(ui, tl!("MCP servers"), &if servers.is_empty() { tl!("None").to_string() } else { servers.join(", ") });
    fact(ui, tl!("Changes"), changes_asked(s, chat));
}

/// The accounts whose mail profile `p` may read, each named so it's told from the others: by
/// its own name, or by its address where it has no name or another account has the same one.
/// An account's name starts as its address's first part, so two of one person's both read
/// "danny" (issue #235).
fn mail_it_reads(s: &Session, p: &AiProfile) -> Vec<String> {
    let name = |a: &mailcraft_engine::AccountState| a.config.name.trim().to_lowercase();
    let reads = s.accounts.iter().filter(|a| s.prefs.ai.allows(p, Some(&a.config.id)));
    reads
        .map(|a| {
            let shared = s.accounts.iter().filter(|b| name(b) == name(a)).count() > 1;
            let by_address = !a.config.email.trim().is_empty() && (shared || name(a).is_empty());
            if by_address { a.config.email.clone() } else { a.config.name.clone() }
        })
        .collect()
}

/// How a new chat's changes would be asked, as the chat shown would be were it one: said where
/// a chat is begun, beside what it may be asked.
pub(super) fn new_chat_changes(s: &Session, st: &UiState) -> &'static str {
    let mut new = Chat::default();
    new.profile.clone_from(&st.assistant.profile);
    changes_asked(s, &new)
}

/// How `chat`'s changes are asked: each, or (rules covering where it's from, not paused, not
/// started by arriving mail) those always allowed made at once, with Undo.
fn changes_asked(s: &Session, chat: &Chat) -> &'static str {
    let ai = &s.prefs.ai;
    // The automation it runs, and its agent; a chat begun by hand: its agent, or chats.
    let agent = Some(s.agent_of_chat(&chat.id)).filter(|id| id != mailcraft_engine::blueprints::ASSISTANT_ID).map(|id| AllowSource::Agent { id });
    let sources: Vec<AllowSource> = match &chat.automation {
        Some(name) => std::iter::once(AllowSource::Automation { name: name.clone() }).chain(agent).collect(),
        None => vec![agent.unwrap_or(AllowSource::Chats)],
    };
    if chat.started_by_mail || ai.always_paused || !ai.always.iter().any(|r| sources.contains(&r.source)) {
        tl!("Each change waits for your approval")
    } else {
        tl!("What you always allow is done at once, with Undo; the rest waits for your approval")
    }
}
