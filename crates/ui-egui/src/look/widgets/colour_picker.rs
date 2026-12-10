//! Any colour picked: a square of the hue's shades, a bar of hues, and its colour code typed.
//! MailCraft's own, as egui's picker draws English words and an emoji button of its own (a
//! "U8" toggle, a 📋 copy button, tooltips) that no catalog translates.

use egui::ecolor::{Hsva, HsvaGamma};
use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, vec2};

use crate::theme::Tokens;

/// How tall the square of shades is.
const SQUARE_H: f32 = 160.0;
/// How tall the bar of hues is.
const BAR_H: f32 = 16.0;
/// How many steps the square and the bar are painted in, across and down.
const STEPS: usize = 24;
/// How far an arrow key moves the hue, or the shade, of the whole.
const KEY_STEP: f32 = 1.0 / 60.0;

/// What the picker keeps between frames: the colour it shows, as picked (a grey or black has no
/// hue of its own to come back from), and its colour code as typed.
#[derive(Clone, Debug)]
struct Kept {
    rgb: [u8; 3],
    hsv: HsvaGamma,
    typed: String,
}

/// The picker for `rgb`, as wide as `ui` gives: `true` when the colour changed.
pub(crate) fn colour_picker(ui: &mut Ui, t: &Tokens, rgb: &mut [u8; 3]) -> bool {
    let id = ui.make_persistent_id("colour-picker");
    let mut kept = ui.ctx().data(|d| d.get_temp::<Kept>(id)).filter(|k| k.rgb == *rgb).unwrap_or_else(|| Kept {
        rgb: *rgb,
        hsv: HsvaGamma::from(Hsva::from_srgb(*rgb)),
        typed: mailcraft_engine::model::pim::hex(*rgb),
    });
    let before = kept.hsv;
    let width = ui.available_width();
    shades(ui, t, vec2(width, SQUARE_H), &mut kept.hsv);
    ui.add_space(crate::sizes::GAP_S);
    hues(ui, t, vec2(width, BAR_H), &mut kept.hsv);
    ui.add_space(crate::sizes::GAP_S);
    let mut picked = (kept.hsv != before).then(|| Hsva::from(kept.hsv).to_srgb());
    if let Some(c) = picked {
        kept.typed = mailcraft_engine::model::pim::hex(c);
    }
    if let Some(c) = code(ui, t, &mut kept.typed, picked.unwrap_or(*rgb)) {
        kept.hsv = HsvaGamma::from(Hsva::from_srgb(c));
        picked = Some(c);
    }
    let changed = picked.is_some_and(|c| c != *rgb);
    if let Some(c) = picked {
        *rgb = c;
    }
    kept.rgb = *rgb;
    ui.ctx().data_mut(|d| d.insert_temp(id, kept));
    changed
}

/// The square of the hue's shades: across, from grey to the full colour; down, from light to
/// dark. A click or drag picks the one under the pointer; the arrow keys step through them.
fn shades(ui: &mut Ui, t: &Tokens, size: egui::Vec2, hsv: &mut HsvaGamma) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let label = tl!("Saturation and brightness");
    resp.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(hsv.s), label));
    if let Some(p) = resp.interact_pointer_pos() {
        hsv.s = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        hsv.v = 1.0 - ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
    }
    if resp.has_focus() {
        let (dx, dy) = arrows(ui);
        hsv.s = (hsv.s + dx * KEY_STEP).clamp(0.0, 1.0);
        hsv.v = (hsv.v - dy * KEY_STEP).clamp(0.0, 1.0);
    }
    let base = *hsv;
    paint_grid(ui, rect, |x, y| HsvaGamma { s: x, v: 1.0 - y, a: 1.0, ..base }.into());
    let at = Pos2::new(rect.left() + hsv.s * rect.width(), rect.top() + (1.0 - hsv.v) * rect.height());
    ring(ui, at, &resp, t);
    frame(ui, rect, &resp, t);
}

/// The bar of hues, round the colour wheel: a click or drag picks the one under the pointer; the
/// arrow keys step along it.
fn hues(ui: &mut Ui, t: &Tokens, size: egui::Vec2, hsv: &mut HsvaGamma) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let label = tl!("Hue");
    resp.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(hsv.h), label));
    if let Some(p) = resp.interact_pointer_pos() {
        hsv.h = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    }
    if resp.has_focus() {
        hsv.h = (hsv.h + arrows(ui).0 * KEY_STEP).clamp(0.0, 1.0);
    }
    paint_grid(ui, rect, |x, _| HsvaGamma { h: x, s: 1.0, v: 1.0, a: 1.0 }.into());
    ring(ui, Pos2::new(rect.left() + hsv.h * rect.width(), rect.center().y), &resp, t);
    frame(ui, rect, &resp, t);
}

/// The arrow keys pressed this frame, as steps across and down, taken from the rest of the
/// window (they'd move the focus on).
fn arrows(ui: &Ui) -> (f32, f32) {
    use egui::{Key, Modifiers};
    let take = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
    let step = |minus, plus| f32::from(u8::from(take(plus))) - f32::from(u8::from(take(minus)));
    (step(Key::ArrowLeft, Key::ArrowRight), step(Key::ArrowUp, Key::ArrowDown))
}

/// `rect` painted as `colour` gives it at each point (`x` and `y` from 0 to 1), in steps.
fn paint_grid(ui: &Ui, rect: Rect, colour: impl Fn(f32, f32) -> Color32) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let mut mesh = egui::Mesh::default();
    let n = STEPS as f32;
    for row in 0..=STEPS {
        for col in 0..=STEPS {
            let (x, y) = (col as f32 / n, row as f32 / n);
            mesh.colored_vertex(Pos2::new(rect.left() + x * rect.width(), rect.top() + y * rect.height()), colour(x, y));
        }
    }
    let across = u32::try_from(STEPS + 1).unwrap_or(u32::MAX);
    for row in 0..across.saturating_sub(1) {
        for col in 0..across.saturating_sub(1) {
            let i = row * across + col;
            mesh.add_triangle(i, i + 1, i + across);
            mesh.add_triangle(i + 1, i + across + 1, i + across);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// A ring round the point picked, in black and white so it shows on any colour.
fn ring(ui: &Ui, at: Pos2, resp: &egui::Response, t: &Tokens) {
    let p = ui.painter();
    p.circle_stroke(at, 6.0, Stroke::new(3.0, Color32::BLACK));
    p.circle_stroke(at, 6.0, Stroke::new(1.5, Color32::WHITE));
    if resp.has_focus() {
        p.circle_stroke(at, 9.0, Stroke::new(2.0, t.accent));
    }
}

/// The square's or the bar's edge: the accent's while it has the keyboard.
fn frame(ui: &Ui, rect: Rect, resp: &egui::Response, t: &Tokens) {
    let stroke = if resp.has_focus() { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.border) };
    ui.painter().rect_stroke(rect, f32::from(crate::sizes::CONTROL_RADIUS), stroke, StrokeKind::Outside);
}

/// The colour's code (`#RRGGBB`) to type, labelled over its box, beside a swatch of the colour
/// `shown`: the colour typed, once it's one (`#RGB` too).
fn code(ui: &mut Ui, t: &Tokens, typed: &mut String, shown: [u8; 3]) -> Option<[u8; 3]> {
    ui.label(egui::RichText::new(tl!("Colour code")).size(crate::sizes::BODY).color(t.text));
    let mut picked = None;
    ui.horizontal(|ui| {
        let h = crate::sizes::CONTROL_H;
        let (swatch, _) = ui.allocate_exact_size(vec2(h, h), Sense::hover());
        let [r, g, b] = shown;
        ui.painter().rect(
            swatch,
            f32::from(crate::sizes::CONTROL_RADIUS),
            Color32::from_rgb(r, g, b),
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );
        let resp = ui.add_sized(vec2(120.0, h), super::line_edit(typed).char_limit(9));
        if resp.changed() {
            picked = mailcraft_engine::model::pim::server_color(typed);
        }
        // Left with what isn't a colour: the colour's own code again.
        if resp.lost_focus() && mailcraft_engine::model::pim::server_color(typed) != Some(shown) {
            *typed = mailcraft_engine::model::pim::hex(shown);
        }
    });
    picked
}

#[cfg(test)]
mod tests {
    /// Every colour is picked here: egui's own pickers draw English words and an emoji button
    /// (a "U8" toggle, a 📋 copy button) that no catalog translates, and that no test of the
    /// catalogs sees, as they're not `tl!` calls.
    #[test]
    fn colours_are_picked_here() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                if p.is_dir() {
                    walk(&p, out);
                } else if name.ends_with(".rs") && name != "colour_picker.rs" {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        assert!(files.len() > 100, "the window's code found: {}", files.len());
        let egui_own = ["color_picker::", "color_edit_button"];
        let mut found = Vec::new();
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap_or_default();
            for (i, line) in text.lines().enumerate() {
                if egui_own.iter().any(|w| line.contains(w)) {
                    found.push(format!("{}:{}: {}", f.display(), i + 1, line.trim()));
                }
            }
        }
        assert!(found.is_empty(), "colours picked with egui's pickers, not widgets::colour_picker:\n{}", found.join("\n"));
    }
}
