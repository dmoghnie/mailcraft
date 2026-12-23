//! The assistant's Agents view (fork issue 143, issue #236): MailCraft's agents in one place,
//! beside the chat's own views. Agents are the blueprints, chats are agents in operation: the
//! view lists each agent once, the Assistant first (every chat begun by hand is its), with its
//! conversations inside it, and after MailCraft's own the outside agents connected over MCP, one
//! for each client's name. Filters over the list pick a state, each with its count, and a box
//! searches them. Nothing here lists a chat as an agent: the Chat tab's Conversations lists chats.
//!
//! A pane with room for two boxes side by side (the expanded assistant's, or one dragged wide)
//! shows them as a board (`board.rs`): a box each, which expands in place to the agent's summary
//! and its conversations, the chat of the one picked beside them (`blueprint.rs`), and collapses
//! back. The narrow pane keeps the list (`list.rs`), an agent picked there shown in its place.
//!
//! Where there's no agents' store (the browser, the phones) it lists MailCraft's own agents
//! alone: the store's sessions come from the desktop app, through the local requests File ›
//! Info's session pages use (`store.rs`).

use std::collections::HashSet;

use egui::{RichText, Ui};
use mailcraft_engine::Session;

use crate::icons::Icon;
use crate::sizes::{CAPTION, GAP_S};
use crate::{Action, UiState, theme, widgets};

mod blueprint;
mod board;
mod detail;
mod list;
mod rows;
pub(crate) mod store;

pub(crate) use blueprint::revoked_said;
#[cfg(test)]
pub(crate) use board::box_id;
pub(crate) use rows::{Key, Row, State, What};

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
    /// The agent picked: it's shown in place of the list (on the board, the box expanded).
    pub picked: Option<Key>,
    /// The session the person is asked to confirm ending (it can't be undone).
    pub ending: Option<i64>,
    /// The conversation of the agent picked that's shown beside its summary.
    pub(crate) conversation: blueprint::Pick,
    /// Without room for two columns: the conversation is shown in place of the agent's summary.
    pub(crate) reading: bool,
    /// The groups of its conversations folded (running, waiting for the person, earlier), and
    /// whether the person folded or unfolded them: earlier ones are folded until they do.
    pub(crate) folded: blueprint::Folded,
    /// The session of the outside client picked whose details are shown (none: its newest).
    pub(crate) session: Option<i64>,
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

    /// Conversation `chat` of the agent picked is the one shown from now on.
    pub(crate) fn show_conversation(&mut self, chat: &str) {
        self.conversation = blueprint::Pick::Chat(chat.to_string());
    }

    /// Agent `key` picked: shown from its start, whatever was shown of the one before.
    pub(crate) fn pick(&mut self, key: &Key) {
        if self.picked.as_ref() != Some(key) {
            self.conversation = blueprint::Pick::default();
            self.reading = false;
            self.folded = blueprint::Folded::default();
            self.session = None;
        }
        self.picked = Some(key.clone());
        self.ending = None;
    }
}

impl super::AssistantUi {
    /// The agent a chat begun now is a conversation of, by id: the one picked on the Agents
    /// tab, where that isn't the Assistant (whose chats name no agent).
    pub(crate) fn new_chat_agent(&self) -> Option<&str> {
        match &self.agents.picked {
            Some(Key::Agent(id)) if self.agents_open && id != mailcraft_engine::blueprints::ASSISTANT_ID => Some(id),
            _ => None,
        }
    }
}

/// What account `id` is called where the others are named beside it (an agent's editor, its
/// grants): its name, or its address where another is called the same.
pub(crate) fn account_said(s: &Session, id: &str) -> String {
    board::facts::account_said(s, id)
}

/// Where model `p` runs, in a word or its provider's server, as an agent's box says it after
/// the model's name.
pub(super) fn model_where_said(p: &mailcraft_engine::AiProfile) -> String {
    board::facts::where_said(p)
}

/// Whose conversation the chat shown is, over it: its agent's name, a link to that agent on the
/// Agents tab, its box expanded with this conversation shown. A chat not begun yet in an
/// agent's box says it's a new conversation of that agent. Nothing for the Assistant's chats.
pub(super) fn of_chat(s: &Session, st: &mut UiState, ui: &mut Ui, chat: Option<&mailcraft_engine::Chat>) {
    let t = st.tokens;
    let id = match chat {
        Some(c) => s.agent_of_chat(&c.id),
        None => st.assistant.new_chat_agent().unwrap_or(mailcraft_engine::blueprints::ASSISTANT_ID).to_string(),
    };
    let Some(agent) = s.agent(&id).filter(|a| !a.built_in()) else { return };
    let Some(chat) = chat else {
        let said = tf!("A new conversation of {agent}", agent = agent.name.as_str());
        ui.label(RichText::new(said).font(theme::regular(CAPTION)).color(t.dim));
        return;
    };
    crate::bidi::horizontal(ui, |ui| {
        ui.spacing_mut().item_spacing.x = GAP_S / 2.0;
        ui.label(RichText::new(tl!("Agent:")).font(theme::regular(CAPTION)).color(t.dim));
        let link = ui.link(RichText::new(&agent.name).font(theme::regular(CAPTION)));
        widgets::named(ui, &link, &tf!("Agent: {name}", name = agent.name.as_str()), true, None);
        if link.clicked() {
            let key = Key::Agent(agent.id.clone());
            let a = &mut st.assistant;
            a.agents_open = true;
            a.agents.pick(&key);
            a.agents.board.open = Some(key);
            a.agents.show_conversation(&chat.id);
        }
    });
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

/// Every agent the window knows of: MailCraft's own as the engine reads them, and the outside
/// clients whose sessions the store lists where there's a store (File › Info's requests reach
/// one: the desktop app's).
fn every_row(s: &mut Session, st: &UiState) -> Vec<Row> {
    let boxes = s.agent_boxes();
    let asking: Vec<i64> = st.agents.asks.iter().filter_map(|a| a.params["session"].as_i64()).collect();
    let sessions = match &st.assistant.agents.store.sessions {
        store::Part::Ready(list) if st.agents.directory.available => list.as_slice(),
        _ => &[],
    };
    rows::gather(s, boxes, sessions, &asking)
}

/// Whether the search leaves row `r`: by its name, what it's for or what it's doing.
fn found(r: &Row, view: &AgentsView) -> bool {
    let query = view.query.trim().to_lowercase();
    let has = |text: &str| text.to_lowercase().contains(&query);
    query.is_empty() || has(&r.name) || has(&r.doing) || r.agent().is_some_and(|b| has(&b.purpose))
}

/// What the store answered taken in, its list asked for again every [`READ_EVERY`] seconds, and
/// the chats that failed read once (left unread), so their agents say why.
fn keep_up(s: &mut Session, st: &mut UiState, ui: &Ui) {
    // The chats, read from this computer the first time.
    s.assistant_history();
    let available = st.agents.directory.available;
    let view = &mut st.assistant.agents;
    // A failed chat's reason is in its transcript: one not read since MailCraft opened is read,
    // left unread, so its agent's box says why before it's picked.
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
}

/// The session of the outside client picked whose details are read: the one the person chose
/// among its sessions, else its newest at work.
fn session_shown(view: &AgentsView, rows: &[Row]) -> Option<i64> {
    let sessions = view.picked.as_ref().and_then(|k| rows.iter().find(|r| &r.key == k))?.sessions();
    let chosen = view.session.filter(|id| sessions.iter().any(|x| x.id == *id));
    chosen.or_else(|| sessions.first().map(|x| x.id))
}

/// The view: a board of boxes where there's room for one, else the list, and in place of it
/// the agent picked.
pub(super) fn show(s: &mut Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    keep_up(s, st, ui);
    let rows = every_row(s, st);
    let session = session_shown(&st.assistant.agents, &rows);
    st.assistant.agents.store.pick(session);
    reset_said(s, st, ui);
    if ui.available_width() >= board::LEAST {
        board::show(s, st, ui, &rows, acts);
        return;
    }
    let picked = st.assistant.agents.picked.as_ref().and_then(|k| rows.iter().find(|r| &r.key == k)).cloned();
    let Some(picked) = picked else {
        list::show(s, st, ui, &rows, acts);
        return;
    };
    // The agent picked, with the way back to the list first.
    if widgets::tiny_icon_button_named(ui, Icon::Back, tl!("All agents"), &st.tokens).clicked() {
        st.assistant.agents.picked = None;
        st.assistant.agents.ending = None;
        return;
    }
    shown(s, st, ui, &picked, acts);
}

/// Agent `r` picked, in the room there is: one of MailCraft's own as its summary and its
/// conversations (`blueprint.rs`), an outside client as its sessions and their details
/// (`detail.rs`).
fn shown(s: &mut Session, st: &mut UiState, ui: &mut Ui, r: &Row, acts: &mut Vec<Action>) {
    match &r.what {
        What::Agent(b) => blueprint::show(s, st, ui, r, b, acts, &mut |_| {}),
        What::Client(_) => detail::show(s, st, ui, r, acts),
    }
}

/// Said over the list while it holds: the agents' file was lost, and they were made again from
/// the automations with nothing granted.
fn reset_said(s: &Session, st: &UiState, ui: &mut Ui) {
    if s.agents_reset() == 0 {
        return;
    }
    let said = tl!("Agents' settings couldn't be read: their grants were reset");
    ui.add(egui::Label::new(RichText::new(said).font(theme::regular(CAPTION)).color(st.tokens.warn)).wrap());
    ui.add_space(GAP_S);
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
