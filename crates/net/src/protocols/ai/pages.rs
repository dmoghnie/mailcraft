//! A PDF sent to a model as pictures of its pages ([`AI_PDF`]): a scan has no text to read, so
//! its first pages are drawn as the question is sent, on the question's own thread, and go as
//! JPEG pictures to the model that sees them. A turn whose PDF has more pages says how many were
//! left out; a PDF none of whose pages can be drawn fails the question, and says so.

use std::borrow::Cow;
use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Page;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use mailcraft_model::{AI_PDF, AiChat, AiImage};

use crate::{NetError, Result};

/// The most pages of a PDF drawn.
pub const PDF_PAGES_MOST: usize = 5;
/// The longest side a page is drawn at, in pixels: about what models look at a picture at.
const SIDE: f32 = 1568.0;
/// The biggest PDF drawn, in bytes (as the window's PDF pictures).
const PDF_MOST: usize = 40 << 20;
/// The biggest picture of a page sent, in bytes: the most a picture may be for Anthropic's models.
const PAGE_MOST: usize = 5 << 20;
const QUALITY: u8 = 85;

/// `chat` with each PDF in it as pictures of its first pages: itself when it holds none.
pub(super) fn drawn(chat: &AiChat) -> Result<Cow<'_, AiChat>> {
    if !chat.turns.iter().any(|t| t.images.iter().any(|i| i.media_type == AI_PDF)) {
        return Ok(Cow::Borrowed(chat));
    }
    let mut chat = chat.clone();
    for turn in &mut chat.turns {
        let mut images = Vec::with_capacity(turn.images.len());
        for image in std::mem::take(&mut turn.images) {
            if image.media_type != AI_PDF {
                images.push(image);
                continue;
            }
            let unread = || NetError::Protocol("the PDF's pages couldn't be drawn to send".into());
            let data = mailcraft_mime::decode_base64(&image.base64).ok_or_else(unread)?;
            let (pages, count) = pdf_pages(&data, PDF_PAGES_MOST).ok_or_else(unread)?;
            if count > pages.len() {
                turn.text.push_str(&format!("\n\n(Only the PDF's first {} pages of {count} are shown.)", pages.len()));
            }
            let base64 = |jpeg: &[u8]| mailcraft_model::encoding::base64::encode(jpeg);
            images.extend(pages.iter().map(|jpeg| AiImage { media_type: "image/jpeg".into(), base64: base64(jpeg) }));
        }
        turn.images = images;
    }
    Ok(Cow::Owned(chat))
}

/// The first `most` pages of PDF `data` drawn as JPEG pictures, and how many pages it has; none
/// when it isn't a PDF, is too big, or none of those pages could be drawn. A page the
/// rasterizer gives up on is left out, never a crash (`fuzz/fuzz_targets/attachments/pdf_pages.rs`).
#[doc(hidden)]
pub fn pdf_pages(data: &[u8], most: usize) -> Option<(Vec<Vec<u8>>, usize)> {
    if data.len() > PDF_MOST || !data.windows(5).take(1024).any(|w| w == b"%PDF-") {
        return None;
    }
    let data = Arc::new(data.to_vec());
    let drawn = std::panic::catch_unwind(move || {
        let pdf = Pdf::new(data).ok()?;
        let pages = pdf.pages();
        let (cache, interpreter) = (RenderCache::new(), InterpreterSettings::default());
        let drawn: Vec<Vec<u8>> = pages.iter().take(most).filter_map(|page| jpeg_of(page, &cache, &interpreter)).collect();
        (!drawn.is_empty()).then(|| (drawn, pages.len()))
    });
    drawn.ok().flatten()
}

/// `page` drawn on white, its longer side [`SIDE`] pixels (at most 4 times its size), as a JPEG.
fn jpeg_of<'a>(page: &'a Page<'a>, cache: &RenderCache<'a>, interpreter: &InterpreterSettings) -> Option<Vec<u8>> {
    let (w, h) = page.render_dimensions();
    if !(w.is_finite() && h.is_finite()) || w < 1.0 || h < 1.0 {
        return None;
    }
    let scale = (SIDE / w.max(h)).min(4.0);
    let settings = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
    let pixmap = hayro::render(page, cache, interpreter, &RenderSettings::default(), &settings);
    let (width, height) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
    let rgba = pixmap.data_as_u8_slice();
    let pixels = usize::from(pixmap.width()).checked_mul(usize::from(pixmap.height()))?;
    if pixels == 0 || rgba.len() != pixels.checked_mul(4)? {
        return None;
    }
    // Drawn on white, every pixel is opaque: its colour is all there is to keep.
    let rgb: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, _]| [r, g, b]).collect();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, QUALITY).encode(&rgb, width, height, image::ExtendedColorType::Rgb8).ok()?;
    (jpeg.len() <= PAGE_MOST).then_some(jpeg)
}
