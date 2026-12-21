//! A box expanded, filling the board: Collapse and the agent's name over it, then a chat's own
//! view (its turns, its cards, where a waiting decision is answered as in the Chat tab, and its
//! box to write in), or the details of an automation, a session of the agents' store or a chat
//! that can't be read here, with what can be done to it.

use egui::{RichText, Ui};
use mailcraft_engine::Session;

use super::super::{Key, Row, detail};
use crate::icons::Icon;
use crate::sizes::{BODY, CAPTION, GAP_S};
use crate::{Action, UiState, theme, widgets};

pub(super) fn show(s: &mut Session, st: &mut UiState, ui: &mut Ui, r: &Row, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let chat = matches!(r.key, Key::Chat(_)) && !r.locked;
    let collapse = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP_S;
            let back = widgets::tool_button(ui, Icon::Back, "Collapse", &t, true);
            if std::mem::take(&mut st.assistant.agents.board.focus_collapse) {
                back.request_focus();
            }
            // A chat's view has no title of its own; the details have theirs.
            if chat {
                ui.add(egui::Label::new(RichText::new(&r.name).font(theme::semibold(BODY)).color(t.text)).truncate());
                ui.label(RichText::new(format!("{} · {}", r.kind.one(), r.state.label())).font(theme::regular(CAPTION)).color(t.dim));
            }
            back.clicked()
        })
        .inner;
    if collapse {
        st.assistant.agents.collapse();
        return;
    }
    ui.add_space(GAP_S);
    match &r.key {
        Key::Chat(id) if !r.locked => {
            // The chat the box is: shown, whatever else was picked since.
            if st.assistant.chat.as_deref() != Some(id.as_str()) {
                st.assistant.select_chat(Some(id.clone()));
            }
            crate::panes::assistant::conversation(s, st, ui, acts, None);
        }
        _ => detail::show(s, st, ui, r, acts),
    }
    st.assistant.agents.board.typing = ui.ctx().text_edit_focused();
}
