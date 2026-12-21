//! The Agents tab as a board (issue #217), where the pane has room for two boxes side by side:
//! a box for each agent, in a grid as wide as the pane allows (`grid.rs`), saying what it is,
//! where it stands, what it's doing, what waits for the person, its model and what it cost today
//! (`facts.rs`). A helper is in the box of the chat that started it, not one of its own. The
//! list's search and filters are over it, counting its boxes.
//!
//! A box expands in place to its chat (the chat's own view: its turns, cards and box to write
//! in), or to its details for an automation, a session of the agents' store or a locked chat
//! (`open.rs`); Collapse, or Esc, puts the board back as it was, scrolled where it was, the
//! keyboard on that box. Arrow keys go from box to box. Nothing on the board takes the keyboard
//! by itself: a box keeps it by its agent, wherever a new agent or a change of state moves it.

use mailcraft_engine::Session;

use super::store::Part;
use super::{Key, Row};
use crate::sizes::GAP_M;
use crate::{Action, UiState};

mod facts;
mod grid;
mod open;

/// A box's least width: a name, a model and a line of what it's doing read in it.
const BOX_LEAST: f32 = 280.0;
/// The least room for the board, two boxes side by side: with less, the list.
pub(super) const LEAST: f32 = 2.0 * BOX_LEAST + GAP_M;

/// The board as the person left it.
#[derive(Default)]
pub(crate) struct Board {
    /// The box expanded to its chat or details (none: the board).
    pub(crate) open: Option<Key>,
    /// The box the keyboard goes back to as the board is next drawn: the one collapsed.
    focus: Option<Key>,
    /// The Collapse button takes the keyboard as a box is expanded.
    focus_collapse: bool,
    /// How far the board is scrolled; put back as a box collapses.
    scroll: f32,
    restore: bool,
    /// A text box in the box expanded had the keyboard as the last frame ended: Esc leaves it
    /// before it collapses the box.
    pub(super) typing: bool,
    /// The frame (egui's pass) the board was last drawn in.
    pub(super) drawn: Option<u64>,
    /// The channels each session of the agents' store was in when its details were last read:
    /// its box says them after it collapses.
    channels: std::collections::HashMap<i64, Vec<String>>,
}

impl Board {
    /// How far the board is scrolled.
    #[cfg(test)]
    pub(crate) fn scroll_offset(&self) -> f32 {
        self.scroll
    }

    pub(super) fn collapse(&mut self) {
        self.focus = self.open.take();
        self.restore = true;
        self.focus_collapse = false;
        self.typing = false;
    }
}

/// The id a box is known by from frame to frame: its agent's, wherever it is on the board.
pub(crate) fn box_id(key: &Key) -> egui::Id {
    egui::Id::unique(("assistant-agents-box", key))
}

pub(super) fn show(s: &mut Session, st: &mut UiState, ui: &mut egui::Ui, rows: &[Row], acts: &mut Vec<Action>) {
    let view = &mut st.assistant.agents;
    view.board.drawn = Some(ui.ctx().cumulative_pass_nr());
    if let Some(d) = &view.store.detail
        && let Part::Ready(names) = &d.channels
    {
        view.board.channels.insert(d.session, names.clone());
    }
    let open = st.assistant.agents.board.open.as_ref().and_then(|k| rows.iter().find(|r| &r.key == k)).cloned();
    match open {
        Some(r) => open::show(s, st, ui, &r, acts),
        None => {
            // One expanded that's gone (a chat deleted): the board again.
            if st.assistant.agents.board.open.is_some() {
                st.assistant.agents.collapse();
            }
            st.assistant.agents.board.typing = false;
            grid::show(s, st, ui, rows);
        }
    }
}

/// Box `r` expanded: a chat shown in it (one that can be read), and the details of the rest.
fn expand(st: &mut UiState, r: &Row) {
    let a = &mut st.assistant;
    a.agents.board.open = Some(r.key.clone());
    a.agents.board.focus_collapse = true;
    a.agents.picked = Some(r.key.clone());
    a.agents.ending = None;
    if let Key::Chat(id) = &r.key
        && !r.locked
    {
        a.select_chat(Some(id.clone()));
    }
}
