//! The pictures of a question, as they're sent: a PDF ([`AI_PDF`]) as pictures of its pages
//! (those it names, else its first [`PDF_PAGES_MOST`]), drawn as the question is sent, on the
//! question's own thread; a picture too big for a model drawn smaller (`fitting.rs`). A question
//! carries at most [`PICTURES_MOST`] pictures, a PDF's pages each counted, and
//! [`PICTURES_BYTES_MOST`] of them in all, whatever it's given (owner decision 10): what's left
//! out is said in its turn, as are a PDF's pages not shown. A PDF none of whose pages can be
//! drawn fails the question, as does a picture that can't be read and is too big to send as it
//! is: each says so.

use std::borrow::Cow;
use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Page;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use mailcraft_model::{AI_PDF, AiChat, AiImage, AiPages, AiTurn, job::PICTURES_MOST};

use super::fitting::{Fitted, fit_picture};
use crate::{NetError, Result};

/// The most pages of a PDF drawn when the question doesn't say which.
pub const PDF_PAGES_MOST: usize = 5;
/// The most bytes of pictures one question sends, once fitted: with [`super::MAX_QUESTION`] of
/// text, within what the providers take in one request.
pub(super) const PICTURES_BYTES_MOST: usize = 16 << 20;
/// The longest side a page or a picture is sent at, in pixels: about what models look at a
/// picture at.
pub(super) const SIDE_PIXELS: u32 = 1568;
const SIDE: f32 = SIDE_PIXELS as f32;
/// The biggest PDF drawn, in bytes (as the window's PDF pictures).
const PDF_MOST: usize = 40 << 20;
/// The biggest picture sent, in bytes: the most a picture may be for Anthropic's models.
pub(super) const PAGE_MOST: usize = 5 << 20;
pub(super) const QUALITY: u8 = 85;

/// What's left of a question's pictures: how many, and how many bytes.
struct Room {
    pictures: usize,
    bytes: usize,
}

impl Room {
    /// `picture` taken, if there's room for it.
    fn take(&mut self, picture: &[u8]) -> bool {
        let fits = self.pictures > 0 && picture.len() <= self.bytes;
        if fits {
            self.pictures -= 1;
            self.bytes -= picture.len();
        }
        fits
    }
}

/// `chat` with its pictures as they're sent: itself when it holds none.
pub(super) fn drawn(chat: &AiChat) -> Result<Cow<'_, AiChat>> {
    if chat.turns.iter().all(|t| t.images.is_empty()) {
        return Ok(Cow::Borrowed(chat));
    }
    let mut chat = chat.clone();
    let mut room = Room { pictures: PICTURES_MOST, bytes: PICTURES_BYTES_MOST };
    for turn in &mut chat.turns {
        turn_drawn(turn, &mut room)?;
    }
    Ok(Cow::Owned(chat))
}

/// `turn`'s pictures as they're sent, within `room`; what's left out said in its text.
fn turn_drawn(turn: &mut AiTurn, room: &mut Room) -> Result<()> {
    let mut images = Vec::with_capacity(turn.images.len());
    let mut left_out = 0usize;
    for image in std::mem::take(&mut turn.images) {
        let data = mailcraft_mime::decode_base64(&image.base64);
        if image.media_type == AI_PDF {
            let data = data.ok_or_else(pdf_unread)?;
            pdf_drawn(&data, image.pages, turn, &mut images, room, &mut left_out)?;
            continue;
        }
        let unread = || NetError::Protocol("a picture couldn't be read to send".into());
        let data = data.ok_or_else(unread)?;
        let (media_type, data) = match fit_picture(&data) {
            Fitted::AsIs => (image.media_type, data),
            Fitted::Smaller(jpeg) => ("image/jpeg".to_string(), jpeg),
            // Sent as it is, the model's server judges it, as before pictures were fitted.
            Fitted::Unread if data.len() <= PAGE_MOST => (image.media_type, data),
            Fitted::Unread => return Err(unread()),
        };
        if room.take(&data) {
            images.push(AiImage::new(&media_type, &data));
        } else {
            left_out += 1;
        }
    }
    if left_out > 0 {
        let what = if left_out == 1 { "1 picture was".to_string() } else { format!("{left_out} pictures were") };
        turn.text.push_str(&format!(
            "\n\n({what} left out: a question carries at most {PICTURES_MOST} pictures, a PDF's pages each counted, and {} MB of them.)",
            PICTURES_BYTES_MOST >> 20
        ));
    }
    turn.images = images;
    Ok(())
}

fn pdf_unread() -> NetError {
    NetError::Protocol("the PDF's pages couldn't be drawn to send".into())
}

/// PDF `data`'s pages `asked` (none: its first few) drawn into `images`, within `room`; which
/// were shown said in `turn`, and the pages left out for want of room counted in `left_out`.
fn pdf_drawn(data: &[u8], asked: Option<AiPages>, turn: &mut AiTurn, images: &mut Vec<AiImage>, room: &mut Room, left_out: &mut usize) -> Result<()> {
    let asked = asked.or_else(|| AiPages::new(1, u32::try_from(PDF_PAGES_MOST).unwrap_or(u32::MAX))).ok_or_else(pdf_unread)?;
    let Some(pages) = asked.first_of(room.pictures) else {
        *left_out = left_out.saturating_add(1);
        return Ok(());
    };
    let first = usize::try_from(pages.first).unwrap_or(usize::MAX).saturating_sub(1);
    let (drawn, count) = pdf_pages_from(data, first, pages.count()).ok_or_else(pdf_unread)?;
    if drawn.is_empty() {
        turn.text.push_str(&format!("\n\n(The PDF has {count} pages: there's no page {}.)", pages.first));
        return Ok(());
    }
    let mut shown = 0usize;
    for jpeg in &drawn {
        if !room.take(jpeg) {
            *left_out = left_out.saturating_add(drawn.len() - shown);
            break;
        }
        images.push(AiImage::new("image/jpeg", jpeg));
        shown += 1;
    }
    if shown == 0 {
        return Ok(());
    }
    let last = first.saturating_add(shown);
    if first == 0 && last < count {
        turn.text.push_str(&format!("\n\n(Only the PDF's first {shown} pages of {count} are shown.)"));
    } else if first > 0 || last < count {
        turn.text.push_str(&format!("\n\n(Pages {} to {last} of the PDF's {count} are shown.)", first + 1));
    }
    Ok(())
}

/// The first `most` pages of PDF `data` drawn as JPEG pictures, and how many pages it has; none
/// when it isn't a PDF, is too big, or none of those pages could be drawn. A page the
/// rasterizer gives up on is left out, never a crash (`fuzz/fuzz_targets/attachments/pdf_pages.rs`).
#[doc(hidden)]
pub fn pdf_pages(data: &[u8], most: usize) -> Option<(Vec<Vec<u8>>, usize)> {
    pdf_pages_from(data, 0, most).filter(|(drawn, _)| !drawn.is_empty())
}

/// At most `most` pages of PDF `data` from page `skip` on (counted from 0) drawn as JPEG
/// pictures, and how many pages it has: none drawn when it has no page `skip`; none at all
/// when it isn't a PDF, is too big, or none of the pages asked for could be drawn.
#[doc(hidden)]
pub fn pdf_pages_from(data: &[u8], skip: usize, most: usize) -> Option<(Vec<Vec<u8>>, usize)> {
    if data.len() > PDF_MOST || !data.windows(5).take(1024).any(|w| w == b"%PDF-") {
        return None;
    }
    let data = Arc::new(data.to_vec());
    let drawn = std::panic::catch_unwind(move || {
        let pdf = Pdf::new(data).ok()?;
        let pages = pdf.pages();
        if skip >= pages.len() {
            return Some((Vec::new(), pages.len()));
        }
        let (cache, interpreter) = (RenderCache::new(), InterpreterSettings::default());
        let drawn: Vec<Vec<u8>> = pages.iter().skip(skip).take(most).filter_map(|page| jpeg_of(page, &cache, &interpreter)).collect();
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
