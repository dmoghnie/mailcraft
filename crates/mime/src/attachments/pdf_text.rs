//! A PDF's text, read for MailCraft's AI: each page interpreted as for drawing (hayro), with a
//! device that keeps only what each glyph stands for, in the order drawn. A word ends where the
//! next glyph starts well past the last one's end, a line where the next one is on another
//! baseline. Everything here comes from mail: the file, the pages and the text kept are capped,
//! and a panic in the interpreter is caught and comes back as no text.

use std::sync::Arc;

use hayro_interpret::font::Glyph;
use hayro_interpret::font::GlyphRun;
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};

#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
#[cfg(test)]
mod tests;

/// Largest file read, most pages read, and most characters kept.
const MAX_FILE: usize = 64 << 20;
const MAX_PAGES: usize = 300;
const MAX_CHARS: usize = 400_000;
/// A glyph's advance when its font gives none, in thousandths of an em (glyph space).
const ADVANCE_GUESS: f64 = 500.0;
/// A word's gap, and a line's change of baseline, as parts of an em.
const WORD_GAP: f64 = 0.2;
const LINE_GAP: f64 = 0.5;

/// The text of `data`, a PDF: its pages' in order, a blank line between them; none when it
/// isn't one, has no text (a scan), or the interpreter gives up.
pub fn pdf_text(data: &[u8]) -> Option<String> {
    let read = pdf_text_pages(data, 0, MAX_PAGES, MAX_CHARS)?;
    let mut text = String::new();
    for page in &read.pages {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(page);
    }
    // The blank lines between pages count against the cap, as the pages' own text does.
    let text = match text.char_indices().nth(MAX_CHARS) {
        Some((at, _)) => text.get(..at).unwrap_or_default().to_string(),
        None => text,
    };
    Some(text).filter(|t| !t.trim().is_empty())
}

/// A PDF's pages read for their text: from page `first` (0: the first), at most `most_pages`
/// (no more than [`MAX_PAGES`]) and `most_chars` characters in all (no more than [`MAX_CHARS`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdfText {
    /// Each page read's text, in order (empty for a page with none, as a scan's).
    pub pages: Vec<String>,
    /// How many pages the PDF has.
    pub total: usize,
    /// Pages after the last read went unread, or a page's text was cut at `most_chars`.
    pub cut: bool,
}

/// [`PdfText`] of `data`: none when it isn't a PDF, is bigger than [`MAX_FILE`], or the
/// interpreter gives up. A scan's pages are there, each empty.
pub fn pdf_text_pages(data: &[u8], first: usize, most_pages: usize, most_chars: usize) -> Option<PdfText> {
    if data.len() > MAX_FILE {
        return None;
    }
    let (most_pages, most_chars) = (most_pages.min(MAX_PAGES), most_chars.min(MAX_CHARS));
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(data, first, most_pages, most_chars)));
    read.ok().flatten()
}

fn read(data: &[u8], first: usize, most_pages: usize, most_chars: usize) -> Option<PdfText> {
    let pdf = Pdf::new(Arc::new(data.to_vec())).ok()?;
    let settings = InterpreterSettings::default();
    let cache = InterpreterCache::new();
    let pages = pdf.pages();
    let total = pages.len();
    let mut device = Text { most: most_chars, ..Text::default() };
    let mut out = PdfText { pages: Vec::new(), total, cut: false };
    for page in pages.iter().skip(first).take(most_pages) {
        if device.chars >= most_chars {
            out.cut = true;
            break;
        }
        device.text.clear();
        device.last = None;
        let bbox = page.intersected_crop_box();
        let bbox = Rect::new(bbox.x0, bbox.y0, bbox.x1, bbox.y1);
        let mut context = Context::new(Affine::IDENTITY, bbox, &cache, page.xref(), settings.clone());
        interpret_page(page, &mut context, &mut device);
        out.pages.push(std::mem::take(&mut device.text));
    }
    out.cut |= device.chars >= most_chars || first.saturating_add(out.pages.len()) < total;
    Some(out)
}

/// The page's text so far, the characters kept in all and the most kept, and where the last
/// glyph ended: its end on the line, its baseline, its em.
#[derive(Default)]
struct Text {
    text: String,
    chars: usize,
    most: usize,
    last: Option<(Point, f64, f64)>,
}

impl Text {
    fn push(&mut self, s: &str) {
        for c in s.chars() {
            if self.chars >= self.most {
                return;
            }
            // Control characters stand for nothing a reader sees; a line break is kept.
            let c = if c.is_control() && c != '\n' { ' ' } else { c };
            self.text.push(c);
            self.chars += 1;
        }
    }

    /// A glyph standing for `s`, drawn by `t` (glyph space to the page), `advance` wide.
    fn glyph(&mut self, s: &str, t: Affine, advance: f64) {
        let start = t * Point::ORIGIN;
        let end = t * Point::new(advance, 0.0);
        let up = t * Point::new(0.0, 1000.0);
        let em = start.distance(up);
        if !(em.is_finite() && em > 0.0 && start.x.is_finite() && start.y.is_finite()) {
            return;
        }
        if let Some((last_end, last_y, last_em)) = self.last {
            let scale = em.max(last_em);
            let spaced = self.text.ends_with(char::is_whitespace) || s.starts_with(char::is_whitespace);
            if (start.y - last_y).abs() > LINE_GAP * scale {
                self.push("\n");
            } else if !spaced && (start.x - last_end.x).abs() > WORD_GAP * scale {
                self.push(" ");
            }
        }
        self.push(s);
        self.last = Some((end, start.y, em));
    }
}

impl<'a> Device<'a> for Text {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for g in run.glyphs() {
            let Some(s) = g.as_unicode() else { continue };
            let advance = match &**g {
                Glyph::Outline(o) => o.advance_width(),
                Glyph::Type3(t3) => t3.advance_width(),
            };
            let s = match s {
                hayro_interpret::hayro_cmap::BfString::Char(c) => c.to_string(),
                hayro_interpret::hayro_cmap::BfString::String(s) => s,
            };
            self.glyph(&s, props.transform * g.transform(), advance.map_or(ADVANCE_GUESS, f64::from));
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
