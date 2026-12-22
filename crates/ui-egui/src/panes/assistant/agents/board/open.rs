//! A box expanded, filling the board: Collapse first, then one of MailCraft's own agents as its
//! summary and its conversations with the chat of the one picked beside them (`blueprint.rs`),
//! or an outside client's sessions and the details of one, with what can be done to it
//! (`detail.rs`).

use egui::Ui;
use mailcraft_engine::Session;

use super::super::{Row, What, blueprint, detail};
use crate::icons::Icon;
use crate::sizes::GAP_S;
use crate::{Action, UiState, widgets};

pub(super) fn show(s: &mut Session, st: &mut UiState, ui: &mut Ui, r: &Row, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let mut collapse = false;
    // Collapse takes the keyboard as the box is expanded.
    let mut focus = std::mem::take(&mut st.assistant.agents.board.focus_collapse);
    let mut lead = |ui: &mut Ui| {
        let back = widgets::tool_button(ui, Icon::Back, "Collapse", &t, true);
        if std::mem::take(&mut focus) {
            back.request_focus();
        }
        collapse |= back.clicked();
    };
    match &r.what {
        What::Agent(b) => blueprint::show(s, st, ui, r, b, acts, &mut lead),
        What::Client(_) => {
            ui.horizontal(|ui| lead(ui));
            ui.add_space(GAP_S);
            detail::show(s, st, ui, r, acts);
        }
    }
    if collapse {
        st.assistant.agents.collapse();
        return;
    }
    st.assistant.agents.board.typing = ui.ctx().text_edit_focused();
}
