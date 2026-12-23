//! What waits for the person, from every chat, automation, open loop and AI agent: the review
//! inbox. Each change MailCraft's AI proposes (Allow or Deny, as Approve and Decline on its card),
//! as the engine lists it (`listed.rs`); and each command an agent asks to run, with what it's
//! about as the asking window says it (Allow, Always allow where that window offers it, or Deny,
//! answered as there; a script, or anything that window shows in full before it's answered, is
//! brought to it instead). Grouped by chat or automation, newest first, shown by kind (All,
//! Automations, Chats, Agents); the changes that may go with others ticked and approved or
//! declined together, and what was approved here undone from here (`selection.rs`). A loop's
//! message, its first too, is opened on its card, never approved from here. The expanded
//! assistant lists it in a rail beside the chat, with the chat's model, the mail it may read, its
//! browser and how its changes are asked; the narrow pane, in a banner over the chat. Both leave
//! out the chat shown: its cards are in view, and a change is answered in one place.

use std::collections::BTreeSet;

use egui::{Margin, RichText, Ui};
use mailcraft_engine::allowing::AllowSource;
use mailcraft_engine::{AiProfile, Chat, ReviewItem, ReviewOrigin, Session};
use serde_json::json;

use super::{pickers, turns};
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, UiState};

mod listed;
mod selection;

pub(crate) use listed::Review;
pub(crate) use selection::{Picked, Segment};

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
    /// A change a chat proposes, by its call; `bulk`: it may be approved with others.
    Call { call: String, bulk: bool },
    /// A chat waiting on the person, not read yet, or a loop's message: opened, it says what.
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
/// it is, what it's about in words (where it came from; an agent's, what it touches), and which
/// kind it is.
struct Item {
    chat: Option<(String, String)>,
    what: String,
    about: Vec<String>,
    by: By,
    kind: Segment,
}

/// Where a proposal came from, said under it: the automation or open loop that made it, and the
/// mail that started its run.
fn came_from(item: &ReviewItem) -> Vec<String> {
    let mut about = Vec::new();
    match (&item.automation, item.origin) {
        (_, ReviewOrigin::Loop) => about.push(tl!("Open loop").to_string()),
        (Some(name), _) => about.push(tf!("Automation “{name}”", name = name)),
        (None, _) => {}
    }
    if let Some(from) = item.from_mail.as_deref().filter(|f| !f.is_empty()) {
        about.push(tf!("Started by mail from {sender}", sender = from));
    }
    if item.to_outsiders == Some(true) {
        about.push(tl!("To people not on the arriving message").to_string());
    }
    about
}

/// What waits, every chat's but `shown`'s, then the agents'.
fn waiting(s: &Session, st: &UiState, shown: Option<&str>) -> Vec<Item> {
    let mut out = Vec::new();
    let review = &st.assistant.review;
    for i in review.items.iter().filter(|i| Some(i.chat.as_str()) != shown) {
        // An agent proposed is said by its name here: its card says the rest.
        let agent = s.ai.assistant.chat(&i.chat).and_then(|c| c.proposed_agent(&i.call)).map(|p| turns::agent_card::title(&p));
        let line = || if i.what.is_empty() { turns::tool_title(&i.tool).to_string() } else { crate::i18n::line(i.line.as_ref(), &i.what) };
        let what = agent.unwrap_or_else(line);
        // A loop's message is approved on its card, read in full with whom it goes to and what
        // may follow it: opened there, never allowed from here. A delete (a command's too) goes
        // on its own.
        let by = if listed::sends(i) { By::Open } else { By::Call { call: i.call.clone(), bulk: i.bulk && !i.deletes } };
        let kind = if i.origin == ReviewOrigin::Chat { Segment::Chats } else { Segment::Automations };
        out.push(Item { chat: Some((i.chat.clone(), i.title.clone())), what, about: came_from(i), by, kind });
    }
    // A chat that waits and couldn't be listed (not read yet): opened, it says what.
    let listed: BTreeSet<&str> = review.items.iter().map(|i| i.chat.as_str()).collect();
    for head in s.ai.assistant.heads().filter(|h| Some(h.id.as_str()) != shown && h.waits_on_you == Some(true) && !h.locked) {
        if listed.contains(head.id.as_str()) || s.ai.assistant.chat(&head.id).is_some() {
            continue;
        }
        let kind = if head.automation_origin.is_some() { Segment::Automations } else { Segment::Chats };
        let chat = Some((head.id.clone(), head.title.clone()));
        out.push(Item { chat, what: tl!("Needs your approval").to_string(), about: Vec::new(), by: By::Open, kind });
    }
    // An outside agent's proposal waits in the asking window and File › Options › AI agents
    // alone, never here (design G's default).
    for ask in st.agents.asks.iter().filter(|a| a.origin.proposal.is_none()) {
        let what = tf!("An AI agent wants to: {command}", command = tl!(ask.label));
        let by = By::Ticket(Ticket { ticket: ask.ticket, always: ask.offers_always(), there: ask.read_there() });
        out.push(Item { chat: None, what, about: ask.about.clone(), by, kind: Segment::Agents });
    }
    out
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
            (Some((chat, _)), By::Call { call, bulk: true }) => Some((chat.clone(), call.clone())),
            _ => None,
        })
        .collect();
    st.assistant.picked.keep_shown(&tickable);
    (items, kinds)
}

/// The list: its segments, Approve and Decline selected where any change may be ticked, a row
/// for each item, and what was approved here lately.
fn list(ui: &mut Ui, s: &Session, t: &Tokens, st: &mut UiState, items: Vec<Item>, acts: &mut Vec<Action>) {
    let (items, kinds) = shown_of(st, items);
    selection::segments(ui, t, &mut st.assistant.picked, &kinds);
    // Ticks only where there are two or more to decide together.
    if items.iter().filter(|i| matches!(i.by, By::Call { bulk: true, .. })).count() > 1 {
        let what =
            |chat: &str, call: &str| st.assistant.review.item(chat, call).map(|i| crate::i18n::line(i.line.as_ref(), &i.what)).unwrap_or_default();
        selection::decide_ticked(ui, t, &mut st.assistant.picked, &what, acts);
    }
    rows(ui, t, st, &items, acts);
    selection::approved_lately(ui, s, t, &mut st.assistant.picked, acts);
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
            list(ui, s, &t, st, items, acts);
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
                // What was approved from here is still undone from here once nothing waits.
                selection::approved_lately(ui, s, &t, &mut st.assistant.picked, acts);
            } else {
                list(ui, s, &t, st, items, acts);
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

/// A row for each thing waiting, under where it's from once for each chat or automation (a chat
/// opens with a click on its title, or, not read yet, with its button): a tick where it may go
/// with others, what it is and is about, and its buttons.
fn rows(ui: &mut Ui, t: &Tokens, st: &mut UiState, items: &[Item], acts: &mut Vec<Action>) {
    let ticks = items.iter().filter(|i| matches!(i.by, By::Call { bulk: true, .. })).count() > 1;
    let mut last: Option<&str> = None;
    for (n, item) in items.iter().enumerate() {
        ui.push_id(("assistant-waiting", n), |ui| {
            let from = item.chat.as_ref().map(|(id, _)| id.as_str());
            if from.is_none() || from != last {
                match (&item.chat, &item.by) {
                    // Its button opens it: one control for it, not two.
                    (Some((_, title)), By::Open) => {
                        ui.label(RichText::new(title).small().color(t.dim));
                    }
                    (Some((id, title)), By::Call { .. } | By::Ticket(_)) => {
                        if ui.link(RichText::new(title).small()).on_hover_text(tl!("Open the chat")).clicked() {
                            acts.push(Action::OpenChat(id.clone()));
                        }
                    }
                    (None, _) => {
                        ui.label(RichText::new(tl!("An AI agent asks")).small().color(t.dim));
                    }
                }
            }
            last = from;
            ui.horizontal_top(|ui| {
                if let (Some((chat, _)), By::Call { call, bulk: true }, true) = (&item.chat, &item.by, ticks) {
                    selection::tick(ui, &mut st.assistant.picked, (chat, call), &item.what);
                }
                ui.add(egui::Label::new(RichText::new(&item.what).color(t.text)).wrap());
            });
            for line in &item.about {
                ui.add(egui::Label::new(RichText::new(line).small().color(t.dim)).wrap());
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
        (By::Call { .. } | By::Open, None) => {}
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
            let mail = mail_it_reads(s, &p);
            let mail = if mail.is_empty() { tl!("None").to_string() } else { mail.join(", ") };
            fact(ui, tl!("Mail it may read"), &mail);
        }
        Err(e) => fact(ui, tl!("Model"), &e.to_string()),
    }
    let browser = pickers::chat_route(s, &st.assistant, Some(chat).filter(|c| !c.id.is_empty()))
        .map_or_else(|| tl!("Off").to_string(), |r| pickers::route_label(&r));
    fact(ui, tl!("Browser"), &browser);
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
