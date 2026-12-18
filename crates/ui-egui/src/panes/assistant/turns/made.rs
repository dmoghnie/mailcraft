//! The files MailCraft's AI made in a chat (`make_file`), each a chip under the reply that made
//! it, out of its fold: its name and size, with Open (in the app that opens it) and Save as. A
//! message it writes lists the files it carries the same way (`draft_card.rs`).

use egui::{Margin, RichText, Stroke, Ui};
use mailcraft_engine::{Chat, MadeFile, RunState, ToolRun};

use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, widgets};

/// The tool that makes them.
pub(in crate::panes::assistant) const MAKE_FILE: &str = "make_file";

/// The files `run` made, each a chip; nothing for any other run.
pub(in crate::panes::assistant) fn chips(ui: &mut Ui, t: &Tokens, chat: &Chat, run: &ToolRun, acts: &mut Vec<Action>) {
    if run.tool != MAKE_FILE || run.state != RunState::Ran {
        return;
    }
    for f in chat.files.iter().filter(|f| f.call == run.call) {
        ui.add_space(4.0);
        chip(ui, t, chat, f, acts);
    }
}

/// One file: its name and size, Open and Save as.
pub(in crate::panes::assistant) fn chip(ui: &mut Ui, t: &Tokens, chat: &Chat, f: &MadeFile, acts: &mut Vec<Action>) {
    let file = |open: bool| Action::AssistantFile { chat: chat.id.clone(), file: f.id.clone(), open };
    egui::Frame::new()
        .fill(t.surface)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(crate::sizes::SURFACE_RADIUS)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                icons::paint(ui.painter(), r, Icon::Attach, t.text);
                ui.label(RichText::new(widgets::shorten(&f.name, 60)).color(t.text)).on_hover_text(&f.name);
                ui.label(RichText::new(widgets::human_size(f.data.len())).small().color(t.dim));
                if ui.button(tl!("Open")).clicked() {
                    acts.push(file(true));
                }
                if ui.button(tl!("Save as…")).clicked() {
                    acts.push(file(false));
                }
            });
        });
}
