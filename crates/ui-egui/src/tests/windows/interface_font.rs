//! The interface's font (File › Options › General): the system's unless another installed one
//! is chosen; one that isn't installed (an organisation's, say) is drawn in the system's, and in
//! its own once the computer's fonts have been looked for and it's among them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::accesskit::Role;

use super::*;
use crate::mail_fonts::FontSource;

const TALL: egui::Vec2 = egui::vec2(1280.0, 2400.0);

/// egui's own monospaced face, told apart from the window's own fonts by it.
fn hack() -> (Vec<u8>, u32) {
    let defs = egui::FontDefinitions::default();
    let data = defs.font_data.get("Hack").expect("egui's monospaced font");
    (data.font.as_ref().as_ref().to_vec(), data.index)
}

/// A computer with one font, "Testmono" (egui's Hack), and "Unreadable", listed but with no face
/// egui reads (a damaged file); its fonts looked for once `ready`.
struct Computer {
    ready: Arc<AtomicBool>,
}

impl FontSource for Computer {
    fn families(&self) -> Arc<[String]> {
        if self.ready.load(Ordering::Relaxed) { Arc::from(vec!["Testmono".to_string(), "Unreadable".to_string()]) } else { Arc::from([]) }
    }

    fn face(&self, family: &str, _bold: bool) -> Option<(Arc<[u8]>, u32)> {
        let (bytes, index) = hack();
        family.eq_ignore_ascii_case("Testmono").then(|| (Arc::from(bytes), index))
    }
}

/// The window with the computer's fonts offered, looked for already when `ready`.
fn window(name: &str, ready: bool) -> (MailApp, egui::Context, Arc<AtomicBool>) {
    let (a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let flag = Arc::new(AtomicBool::new(ready));
    crate::mail_fonts::install(&ctx, Arc::new(Computer { ready: Arc::clone(&flag) }));
    (a, ctx, flag)
}

/// The font drawn in is the one chosen, else the system's; one chosen that isn't installed is
/// drawn in the system's.
#[test]
fn the_window_is_drawn_in_the_font_chosen() {
    let (mut a, ctx, _) = window("interface-font", true);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.ui_font, crate::theme::UiFont::default(), "the system's (none in tests)");
    a.run("options.interfaceFont", json!({"font": "Testmono"}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.ui_font.regular, Some(hack().0), "drawn in the font chosen");
    assert_eq!(a.ui.ui_font.bold, None, "it has no Bold of its own");
    assert_eq!(a.ui.fonts, (None, None), "pictures of PDF pages keep the system's");
    a.run("options.interfaceFont", json!({"font": "Not Installed"}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.ui_font, crate::theme::UiFont::default(), "missing: the system's");
    a.run("options.interfaceFont", json!({"font": null}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.ui_font, crate::theme::UiFont::default());
}

/// A font chosen before the computer's fonts are looked for (as MailCraft starts) is drawn in
/// once they have been.
#[test]
fn a_font_chosen_is_drawn_once_the_fonts_are_found() {
    let (mut a, ctx, ready) = window("interface-font-late", false);
    a.session.prefs.interface_font = Some("Testmono".into());
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.ui_font, crate::theme::UiFont::default(), "not looked for yet: the system's");
    ready.store(true, Ordering::Relaxed);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.ui_font.regular, Some(hack().0));
}

/// A font listed but not read (a damaged file, the PingFang of macOS 26, #411) is drawn in the
/// system's, and tried once: tried again, the window's fonts were installed on every frame.
#[test]
fn a_font_listed_but_not_read_is_tried_once() {
    let (mut a, ctx, _) = window("interface-font-unreadable", true);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    a.run("options.interfaceFont", json!({"font": "Unreadable"}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.ui_font, crate::theme::UiFont::default(), "the system's");
    assert!(!a.interface_font_changed(), "not installed again on the next frame");
    a.run("options.interfaceFont", json!({"font": "Testmono"}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.ui_font.regular, Some(hack().0), "another chosen is installed");
}

/// The combo box named `name` in File › Options › General: what it shows, and the row's text.
fn general_row(ctx: &egui::Context, a: &mut MailApp, name: &str) -> Option<(egui::accesskit::NodeId, String)> {
    let out = sized_frame(ctx, a, TALL, vec![]);
    let nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
    nodes
        .into_iter()
        .find(|(_, n)| n.role() == Role::ComboBox && n.label() == Some(name))
        .map(|(id, n)| (id, n.value().unwrap_or_default().to_string()))
}

/// The row offers the computer's fonts; one picked is the setting; one set that isn't
/// installed is said.
#[test]
fn the_font_is_picked_in_options() {
    let (mut a, ctx, _) = window("interface-font-options", true);
    a.act(crate::Action::Backstage(crate::backstage::Page::Options));
    options_part(&mut a, crate::backstage::Section::General);
    for _ in 0..3 {
        sized_frame(&ctx, &mut a, TALL, vec![]);
    }
    let (row, shown) = general_row(&ctx, &mut a, "Interface font").expect("the row, with the computer's fonts offered");
    assert_eq!(shown, "System font");
    sized_frame(&ctx, &mut a, TALL, vec![focus(row)]);
    sized_frame(&ctx, &mut a, TALL, vec![]);
    sized_frame(&ctx, &mut a, TALL, vec![key(Key::ArrowDown, Modifiers::NONE)]);
    sized_frame(&ctx, &mut a, TALL, vec![]);
    assert_eq!(a.session.prefs.interface_font.as_deref(), Some("Testmono"));
    a.session.prefs.interface_font = Some("Not Installed".into());
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Not Installed isn't installed on this computer, so the system font is used"), "{texts:?}");
}

/// A screen reader's "focus this" for `id`.
fn focus(id: egui::accesskit::NodeId) -> Event {
    Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Focus,
        target_node: id,
        target_tree: egui::accesskit::TreeId::ROOT,
        data: None,
    })
}
