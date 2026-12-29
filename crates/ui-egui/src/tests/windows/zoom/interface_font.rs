//! The interface's font (File › Options › General): the system's unless another installed one
//! is chosen; one that isn't installed (an organisation's, say) is drawn in the system's, and in
//! its own once the computer's fonts have been looked for and it's among them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::accesskit::Role;

use super::*;
use crate::mail_fonts::FontSource;

const TALL: egui::Vec2 = egui::vec2(1280.0, 2400.0);

/// One of egui's own fonts, by its name there.
fn egui_font(name: &str) -> (Vec<u8>, u32) {
    let defs = egui::FontDefinitions::default();
    let data = defs.font_data.get(name).expect("one of egui's fonts");
    (data.font.as_ref().as_ref().to_vec(), data.index)
}

/// egui's own monospaced face, told apart from the window's own fonts by it.
fn hack() -> (Vec<u8>, u32) {
    egui_font("Hack")
}

/// A computer with "Testmono" (egui's Hack, its one face), "Testsans" (a Regular, a Semibold and a
/// Bold of its own: three of egui's fonts) and "Unreadable", listed but with no face egui reads
/// (a damaged file); its fonts looked for once `ready`.
struct Computer {
    ready: Arc<AtomicBool>,
}

/// "Testsans"'s faces: Regular, Semibold, Bold.
const TESTSANS: [&str; 3] = ["Hack", "Ubuntu-Light", "NotoEmoji-Regular"];

impl FontSource for Computer {
    fn families(&self) -> Arc<[String]> {
        let all = ["Testmono", "Testsans", "Unreadable"].map(String::from);
        if self.ready.load(Ordering::Relaxed) { Arc::from(all) } else { Arc::from([]) }
    }

    fn face(&self, family: &str, bold: bool) -> Option<(Arc<[u8]>, u32)> {
        let name = match family {
            "Testmono" => "Hack",
            "Testsans" => TESTSANS[if bold { 2 } else { 0 }],
            _ => return None,
        };
        let (bytes, index) = egui_font(name);
        Some((Arc::from(bytes), index))
    }

    fn semibold(&self, family: &str) -> Option<(Arc<[u8]>, u32)> {
        let (bytes, index) = egui_font(TESTSANS[1]);
        (family == "Testsans").then(|| (Arc::from(bytes), index))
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

/// A family's own Semibold is the interface's emphasis, as the system's font has it; one without
/// has none (its Bold, else its Regular, is drawn). Without it, every Semibold text in the window
/// was drawn in the family's Bold.
#[test]
fn a_font_s_own_semibold_is_drawn() {
    let (mut a, ctx, _) = window("interface-font-semibold", true);
    frame(&ctx, &mut a, vec![]);
    a.run("options.interfaceFont", json!({"font": "Testsans"}));
    frame(&ctx, &mut a, vec![]);
    let font = &a.ui.ui_font;
    let face = |name: &str| Some(egui_font(name).0);
    assert_eq!((&font.regular, &font.semibold, &font.bold), (&face(TESTSANS[0]), &face(TESTSANS[1]), &face(TESTSANS[2])));
    assert_eq!(font.index, [egui_font(TESTSANS[0]).1, egui_font(TESTSANS[1]).1, egui_font(TESTSANS[2]).1]);
    a.run("options.interfaceFont", json!({"font": "Testmono"}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.ui_font.semibold, None, "none of its own");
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
