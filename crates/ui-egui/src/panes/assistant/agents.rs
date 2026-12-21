//! The assistant's Agents view (fork issue 143): everything working in the background in one
//! place, beside the chat's own views. The expanded assistant has it as a tab after Chat and
//! Browser; the narrow pane reaches it from the conversations' switcher. It lists the chats with
//! MailCraft's AI (each as the switcher says it stands), its automations and, on a desktop
//! computer, the kept scripts and connected agents acting in the agents' store; filters over the
//! list pick a state, each with its count, and a box searches them. Picked, an agent's details are
//! in place of the list, with what can be done to it and the way back (`detail.rs`).
//!
//! A pane with room for two boxes side by side (the expanded assistant's, or one dragged wide)
//! shows them as a board instead (`board.rs`): a box each, which expands in place to its chat
//! or details and collapses back. The narrow pane keeps the list.
//!
//! Where there's no agents' store (the browser, the phones) it lists the chats and automations
//! alone: the store's sessions come from the desktop app, through the local requests File ›
//! Info's session pages use (`store.rs`).

use std::collections::HashSet;

use egui::{RichText, Ui};
use mailcraft_engine::Session;

use crate::icons::Icon;
use crate::{Action, UiState, widgets};

mod board;
mod detail;
mod list;
mod rows;
pub(crate) mod store;

#[cfg(test)]
pub(crate) use board::box_id;
pub(crate) use rows::{Key, Row, State};

/// How often the agents' store's list is read again while the view is shown, in seconds: a
/// session's state follows its last activity.
const READ_EVERY: f64 = 10.0;
/// How soon the window looks again for the store's answers while one is on its way, or to read
/// more failed chats.
const ANSWER_LOOK_MS: u64 = 100;
/// The most failed chats read from this computer in one frame, for their rows to say why.
const FAILED_READ_EACH: usize = 8;

/// The Agents view as the person left it.
#[derive(Default)]
pub(crate) struct AgentsView {
    /// The state the filters over the list picked (none: every state).
    pub state: Option<State>,
    /// The search, as typed.
    pub query: String,
    /// The agent picked: its details are in place of the list (on the board, the box expanded).
    pub picked: Option<Key>,
    /// The session the person is asked to confirm ending (it can't be undone).
    pub ending: Option<i64>,
    /// The chat whose transcript was read for its details, once each time it's picked.
    peeked: Option<String>,
    /// The failed chats read for their reason (left unread), each once: one that can't be read
    /// isn't tried every frame.
    failed_read: HashSet<String>,
    /// When the store's list was last asked for (the window's time).
    read_at: Option<f64>,
    pub(crate) store: store::Store,
    /// The board as the person left it: the box expanded, where the keyboard goes back to, and
    /// its scroll.
    pub(crate) board: board::Board,
}

impl AgentsView {
    /// Esc on the board: the box expanded collapses, unless a text box in it had the keyboard
    /// (Esc leaves that first) or the board wasn't drawn last frame (`pass`: this frame's).
    /// Whether it did.
    pub(crate) fn collapse_on_escape(&mut self, pass: u64) -> bool {
        let b = &self.board;
        if b.open.is_none() || b.typing || b.drawn.is_none_or(|at| at.saturating_add(1) < pass) {
            return false;
        }
        self.collapse();
        true
    }

    /// The box expanded collapses back to the board: the keyboard goes back to it, and the
    /// board scrolls back to where it was.
    pub(crate) fn collapse(&mut self) {
        self.board.collapse();
        self.picked = None;
        self.ending = None;
    }
}

/// The Agents tab, after the chat's own: lit while the view is shown.
pub(super) fn tab(ui: &mut Ui, shown: &mut bool) {
    let label = tl!("Agents");
    let tab = ui.selectable_label(*shown, label);
    ui.ctx().accesskit_node_builder(tab.id, |node| {
        node.set_role(egui::accesskit::Role::Tab);
        node.set_label(label);
        node.set_selected(*shown);
    });
    if tab.clicked() {
        *shown = true;
    }
}

/// The expanded assistant's views where the chat has no browser: Chat and Agents.
pub(super) fn tabs(ui: &mut Ui, shown: &mut bool) {
    let strip = ui.horizontal(|ui| {
        let label = tl!("Chat");
        let chat = ui.selectable_label(!*shown, label);
        ui.ctx().accesskit_node_builder(chat.id, |node| {
            node.set_role(egui::accesskit::Role::Tab);
            node.set_label(label);
            node.set_selected(!*shown);
        });
        if chat.clicked() {
            *shown = false;
        }
        tab(ui, shown);
    });
    ui.ctx().accesskit_node_builder(strip.response.id, |node| node.set_role(egui::accesskit::Role::TabList));
    ui.separator();
}

/// Every agent the window knows of: the store's sessions where there's a store (File › Info's
/// requests reach one: the desktop app's).
fn every_row(s: &Session, st: &UiState) -> Vec<Row> {
    let asking: Vec<i64> = st.agents.asks.iter().filter_map(|a| a.params["session"].as_i64()).collect();
    let sessions = match &st.assistant.agents.store.sessions {
        store::Part::Ready(list) if st.agents.directory.available => list.as_slice(),
        _ => &[],
    };
    rows::gather(s, sessions, &asking)
}

/// Whether the search leaves row `r`.
fn found(r: &Row, view: &AgentsView) -> bool {
    let query = view.query.trim().to_lowercase();
    query.is_empty() || r.name.to_lowercase().contains(&query) || r.doing.to_lowercase().contains(&query)
}

/// What the store answered taken in, its list asked for again every [`READ_EVERY`] seconds, and
/// the chat picked read once (left unread).
fn keep_up(s: &mut Session, st: &mut UiState, ui: &Ui) {
    // The chats, read from this computer the first time.
    s.assistant_history();
    let available = st.agents.directory.available;
    let view = &mut st.assistant.agents;
    // A failed chat's reason is in its transcript: one not read since MailCraft opened is read,
    // left unread, so its row says why before it's picked.
    let unread: Vec<String> =
        rows::failed_chats(s).into_iter().filter(|c| s.ai.assistant.chat(c).is_none() && !view.failed_read.contains(c)).collect();
    for id in unread.iter().take(FAILED_READ_EACH) {
        s.assistant_peek(id);
        view.failed_read.insert(id.clone());
    }
    if unread.len() > FAILED_READ_EACH {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(ANSWER_LOOK_MS));
    }
    view.store.poll();
    if available {
        let now = ui.input(|i| i.time);
        if view.read_at.is_none_or(|at| now - at >= READ_EVERY || now < at) {
            view.store.refresh();
            view.read_at = Some(now);
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(READ_EVERY));
    }
    if view.store.busy() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(ANSWER_LOOK_MS));
    }
    // A chat picked (an automation's: its last run's) has its transcript read once, unread.
    let chat = match &view.picked {
        Some(Key::Chat(id)) => Some(id.clone()),
        Some(Key::Automation(name)) => s.ai.assistant.automations().iter().find(|a| &a.name == name).and_then(|a| a.last.as_ref()?.chat.clone()),
        _ => None,
    };
    if chat.is_some() && view.peeked != chat {
        if let Some(id) = &chat {
            s.assistant_peek(id);
        }
        view.peeked = chat;
    }
    view.store.pick(match view.picked {
        Some(Key::Session(id)) => Some(id),
        _ => None,
    });
}

/// The view: a board of boxes where there's room for one, else the list, and in place of it the
/// details of the agent picked.
pub(super) fn show(s: &mut Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    keep_up(s, st, ui);
    let rows = every_row(s, st);
    if ui.available_width() >= board::LEAST {
        board::show(s, st, ui, &rows, acts);
        return;
    }
    let s: &Session = s;
    let picked = st.assistant.agents.picked.as_ref().and_then(|k| rows.iter().find(|r| &r.key == k)).cloned();
    let Some(picked) = picked else {
        list::show(s, st, ui, &rows, acts);
        return;
    };
    // The details, with the way back to the list first.
    if widgets::tiny_icon_button_named(ui, Icon::Back, tl!("All agents"), &st.tokens).clicked() {
        st.assistant.agents.picked = None;
        st.assistant.agents.ending = None;
        return;
    }
    detail::show(s, st, ui, &picked, acts);
}

/// What the store said of its list, under the filters: being read (until its first answer: it's
/// read again every few seconds, quietly), or couldn't be.
fn store_said(st: &UiState, ui: &mut Ui) {
    if !st.agents.directory.available {
        return;
    }
    let (t, store) = (st.tokens, &st.assistant.agents.store);
    if store.reading() && store.sessions == store::Part::Loading {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new(tl!("Reading agent storage…")).color(t.faint).small());
        });
    } else if store.sessions == store::Part::Failed {
        ui.label(RichText::new(tl!("Agent storage couldn't be read")).color(t.warn).small());
    }
}

/// File › Info's agent sessions made ready to show: at `session`'s page (its number, its row's
/// words, and whether it ended); the section opened as File › Info is drawn.
fn session_page(st: &mut UiState, (id, title, ended): (i64, String, bool)) {
    use crate::app::agent_directory::DirectoryView;
    let d = &mut st.agents.directory;
    d.reveal = true;
    d.opened = true;
    d.selected = Some((id, title));
    d.selected_ended = ended;
    d.open(DirectoryView::Events(id));
}
