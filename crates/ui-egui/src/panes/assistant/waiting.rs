//! What waits for the person, from every chat and every AI agent: each change a chat proposes
//! (Allow or Deny, as Approve and Decline on its card), and each command an agent asks to run,
//! with what it's about as the asking window says it (Allow, Always allow where that window
//! offers it, or Deny, answered as there; a script, or anything that window shows in full before
//! it's answered, is brought to it instead). The expanded assistant lists it in a rail beside the
//! chat, with the chat's model, the mail it may read, its browser and how its changes are asked;
//! the narrow pane, in a banner over the chat. Both leave out the chat shown: its cards are in
//! view, and a change is answered in one place.

use egui::{Margin, RichText, Ui};
use mailcraft_engine::loops::APPROVED_ALONE;
use mailcraft_engine::{Chat, RunState, Session};
use serde_json::json;

use super::{pickers, turns};
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, UiState};

/// The rail's width: the narrowest the assistant's pane is.
pub(super) fn rail_width() -> f32 {
    f32::from(*mailcraft_engine::ASSISTANT_WIDTH.start())
}

/// The least room the expanded assistant needs for its rail beside a chat that reads well.
pub(super) fn rail_room() -> f32 {
    3.0 * rail_width()
}

/// How what waits is answered.
enum By {
    /// A change a chat proposes, by its call.
    Call(String),
    /// A chat waiting on the person, not read yet: opened, it says what.
    Open,
    /// A command an agent asks to run, by its ticket.
    Ticket(Ticket),
}

/// An agent's ask as Waiting for you answers it.
#[derive(Clone, Copy)]
struct Ticket {
    ticket: u64,
    /// It may be allowed always.
    always: bool,
    /// It's read in full in the asking window before it's answered: brought there, not
    /// answered here.
    there: bool,
}

/// Something waiting for the person: the chat it's in (by id and title; none, an agent's), what
/// it is, and (an agent's) what it's about, in words.
struct Item {
    chat: Option<(String, String)>,
    what: String,
    about: Vec<String>,
    by: By,
}

/// What waits, every chat's but `shown`'s, then the agents'.
fn waiting(s: &Session, st: &UiState, shown: Option<&str>) -> Vec<Item> {
    let mut out = Vec::new();
    for head in s.ai.assistant.heads().filter(|h| Some(h.id.as_str()) != shown) {
        let chat = Some((head.id.clone(), head.title.clone()));
        match s.ai.assistant.chat(&head.id) {
            Some(c) => {
                for run in c.runs.iter().filter(|r| r.state == RunState::Proposed) {
                    let what = if run.what.is_empty() { turns::tool_title(&run.tool).to_string() } else { run.what.clone() };
                    // A loop's message, or a proposed loop, is approved on its card, read in
                    // full with whom it goes to and what may follow it: opened there, never
                    // allowed from here.
                    let by = if APPROVED_ALONE.contains(&run.tool.as_str()) { By::Open } else { By::Call(run.call.clone()) };
                    out.push(Item { chat: chat.clone(), what, about: Vec::new(), by });
                }
            }
            None if head.waits_on_you == Some(true) => {
                out.push(Item { chat, what: tl!("Needs your approval").to_string(), about: Vec::new(), by: By::Open });
            }
            None => {}
        }
    }
    for ask in &st.agents.asks {
        let what = tf!("An AI agent wants to: {command}", command = tl!(ask.label));
        let by = By::Ticket(Ticket { ticket: ask.ticket, always: ask.offers_always(), there: ask.read_there() });
        out.push(Item { chat: None, what, about: ask.about.clone(), by });
    }
    out
}

/// The narrow pane's banner: what waits in other chats and from agents, when anything does.
pub(super) fn banner(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let items = waiting(s, st, st.assistant.chat.as_deref());
    if items.is_empty() {
        return;
    }
    let t = st.tokens;
    ui.add_space(4.0);
    egui::Frame::new().fill(t.accent_soft).corner_radius(crate::sizes::SURFACE_RADIUS).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        heading(ui, &t, &tf!("Waiting for you: {n}", n = items.len()));
        egui::ScrollArea::vertical().id_salt("assistant-waiting-banner").max_height(BANNER_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
            rows(ui, &t, st, &items, acts);
        });
    });
    ui.add_space(4.0);
}

/// The tallest the banner's list grows before it scrolls, in points: a few rows, the chat below
/// kept in view.
const BANNER_HEIGHT: f32 = 160.0;

/// The expanded assistant's rail: what waits in other chats and from agents, then the chat
/// shown's facts.
pub(super) fn rail(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    egui::Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("assistant-rail").auto_shrink([false, false]).show(ui, |ui| {
            let items = waiting(s, st, st.assistant.chat.as_deref());
            heading(ui, &t, tl!("Waiting for you"));
            if items.is_empty() {
                ui.label(RichText::new(tl!("Nothing waits for you")).color(t.dim));
            } else {
                rows(ui, &t, st, &items, acts);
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
    let r = ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
        icons::paint(ui.painter(), r, Icon::Sparkle, t.accent);
        ui.label(RichText::new(text).font(crate::theme::semibold(crate::sizes::BODY)).color(t.text))
    });
    ui.ctx().accesskit_node_builder(r.inner.id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        node.set_live(egui::accesskit::Live::Polite);
        node.set_label(text);
    });
    ui.add_space(4.0);
}

/// A row for each thing waiting: where it's from (a chat opens with a click on its title, or,
/// not read yet, with its button), what it is and is about, and its buttons.
fn rows(ui: &mut Ui, t: &Tokens, st: &mut UiState, items: &[Item], acts: &mut Vec<Action>) {
    for (n, item) in items.iter().enumerate() {
        ui.push_id(("assistant-waiting", n), |ui| {
            match (&item.chat, &item.by) {
                // Its button opens it: one control for it, not two.
                (Some((_, title)), By::Open) => {
                    ui.label(RichText::new(title).small().color(t.dim));
                }
                (Some((id, title)), By::Call(_) | By::Ticket(_)) => {
                    if ui.link(RichText::new(title).small()).on_hover_text(tl!("Open the chat")).clicked() {
                        acts.push(Action::OpenChat(id.clone()));
                    }
                }
                (None, _) => {
                    ui.label(RichText::new(tl!("An AI agent asks")).small().color(t.dim));
                }
            }
            ui.add(egui::Label::new(RichText::new(&item.what).color(t.text)).wrap());
            for line in &item.about {
                ui.add(egui::Label::new(RichText::new(line).small().color(t.text)).wrap());
            }
            ui.horizontal_wrapped(|ui| answer(ui, st, item, acts));
        });
        ui.add_space(crate::sizes::GAP_S);
    }
}

/// An item's buttons, each telling a screen reader what it answers.
fn answer(ui: &mut Ui, st: &mut UiState, item: &Item, acts: &mut Vec<Action>) {
    let button = |ui: &mut Ui, label: &str| {
        let r = ui.button(label);
        ui.ctx().accesskit_node_builder(r.id, |node| node.set_description(item.what.as_str()));
        r.clicked()
    };
    match (&item.by, &item.chat) {
        (By::Call(call), Some((chat, _))) => {
            let decide = |approve: bool| Action::Run("assistant.decide", json!({"chat": chat, "call": call, "approve": approve}));
            if button(ui, tl!("Allow")) {
                acts.push(decide(true));
            }
            if button(ui, tl!("Deny")) {
                acts.push(decide(false));
            }
        }
        (By::Open, Some((chat, _))) => {
            if button(ui, tl!("Open the chat")) {
                acts.push(Action::OpenChat(chat.clone()));
            }
        }
        (By::Ticket(Ticket { ticket, there: true, .. }), _) => {
            if button(ui, tl!("Show in full")) {
                st.agents.bring_forward(*ticket);
            }
        }
        (By::Ticket(Ticket { ticket, always, there: false }), _) => {
            if button(ui, tl!("Allow")) {
                st.agents.answered.push((*ticket, true, false));
            }
            if *always && button(ui, tl!("Always allow")) {
                st.agents.answered.push((*ticket, true, true));
            }
            if button(ui, tl!("Deny")) {
                st.agents.answered.push((*ticket, false, false));
            }
        }
        (By::Call(_) | By::Open, None) => {}
    }
}

/// The chat shown's model, the mail it may read, its browser and how its changes are asked.
fn facts(s: &Session, st: &UiState, ui: &mut Ui) {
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
            let mail: Vec<String> = s
                .accounts
                .iter()
                .filter(|a| s.prefs.ai.allows(&p, Some(&a.config.id)))
                .map(|a| if a.config.name.trim().is_empty() { a.config.email.clone() } else { a.config.name.clone() })
                .collect();
            let mail = if mail.is_empty() { tl!("None").to_string() } else { mail.join(", ") };
            fact(ui, tl!("Mail it may read"), &mail);
        }
        Err(e) => fact(ui, tl!("Model"), &e.to_string()),
    }
    let browser = pickers::chat_route(s, &st.assistant, Some(chat).filter(|c| !c.id.is_empty()))
        .map_or_else(|| tl!("Off").to_string(), |r| pickers::route_label(&r));
    fact(ui, tl!("Browser"), &browser);
    fact(ui, tl!("Changes"), tl!("Each change waits for your approval"));
}
