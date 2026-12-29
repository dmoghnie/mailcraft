//! The message editor's right-click menu.

use super::*;

/// The right-click menu on the text, as Outlook's: Undo and Redo; a misspelled word's
/// suggestions, Ignore all and Add to dictionary; Cut, Copy, Paste and Select all; the link
/// (insert, edit, open, remove); and clearing the formatting.
/// `more` adds to its end (a table's cell: its rows and columns, gap 21).
pub(super) fn text_menu(resp: &egui::Response, ed: &mut Editor, c: &mut Compose, acts: &mut Vec<Action>, mut more: Option<&mut dyn FnMut(&mut Ui)>) {
    let n = c.body.chars().count();
    let sel = ed.sel.start.min(n)..ed.sel.end.min(n);
    // What's selected, copied out only when it's cut or copied (not every frame).
    let chosen = |text: &str| -> String { chars_in(text, sel.clone()).collect() };
    let link = c.styles.style(sel.start).link.filter(|_| n > 0);
    let shown = crate::menus::right_click(resp, |ui| {
        ui.set_min_width(190.0);
        let item = |ui: &mut Ui, label: &str, keys: &str, enabled: bool| -> bool {
            // The keys in the interface's language too (Strg+X in German), as PdfCraft writes them.
            let b = egui::Button::new(tl!(label)).shortcut_text(tl!(keys));
            let clicked = ui.add_enabled(enabled, b).clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        let some = !sel.is_empty();
        let [can_undo, can_redo] = ed.can_step.map(|can| can && !c.sending);
        if item(ui, "Undo", "Ctrl+Z", can_undo) {
            ed.asked = Some(false);
        }
        if item(ui, "Redo", "Ctrl+Y", can_redo) {
            ed.asked = Some(true);
        }
        ui.separator();
        if let Some(offer) = ed.spelling.offer.clone() {
            spelling::menu_items(ui, ed, c, &offer, acts);
        }
        if item(ui, "Cut", "Ctrl+X", some && !c.sending) {
            ui.ctx().copy_text(chosen(&c.body));
            let style = typing_style(&c.body, &c.styles, sel.start);
            replace(ed, c, sel.clone(), "", style);
            ed.refocus = Some(ed.sel.clone());
        }
        if item(ui, "Copy", "Ctrl+C", some) {
            ui.ctx().copy_text(chosen(&c.body));
            ed.refocus = Some(sel.clone());
        }
        if item(ui, "Paste", "Ctrl+V", !c.sending) {
            ed.paste = true;
            ed.refocus = Some(sel.clone());
            // Files copied in a file manager are attached instead (Explorer's: egui sends no
            // paste for them on Ctrl+V).
            if a_message(c) {
                acts.push(Action::PasteFiles);
            }
        }
        // Not in the browser, which gives a page the clipboard only with a paste of its own
        // (Ctrl+Shift+V there is the browser's paste of the text alone).
        if !c.plain && !cfg!(target_arch = "wasm32") && item(ui, "Paste as plain text", "Ctrl+Shift+V", !c.sending) {
            ed.paste_plain = true;
            ed.refocus = Some(sel.clone());
        }
        ui.separator();
        if item(ui, "Select all", "Ctrl+A", n > 0) {
            ed.refocus = Some(0..n);
        }
        if !c.plain {
            ui.separator();
            if item(ui, if link.is_some() { "Edit link…" } else { "Link…" }, "Ctrl+K", !c.sending) {
                ed.link = Some(LinkForm::open(c, sel.clone()));
            }
            if let Some(url) = &link {
                if item(ui, "Open link", "", true) {
                    acts.push(Action::OpenUrl(url.clone()));
                }
                if item(ui, "Remove link", "", !c.sending) {
                    apply(ed, c, Op::Unlink);
                    ed.refocus = Some(sel.clone());
                }
            }
            ui.separator();
            if item(ui, "Clear formatting", "Ctrl+Space", some && !c.sending) {
                apply(ed, c, Op::Clear);
                ed.refocus = Some(sel.clone());
            }
        }
        if let Some(more) = &mut more {
            ui.separator();
            more(ui);
        }
    });
    // Closed without a choice (Escape, a click elsewhere in the window): the text gets the
    // keyboard back, with what was selected.
    let open = shown.is_some();
    if ed.menu_open && !open && ed.refocus.is_none() && ed.link.is_none() && !resp.ctx.input(|i| i.pointer.any_pressed() && !resp.hovered()) {
        ed.refocus = Some(sel.clone());
    }
    ed.menu_open = open;
}
