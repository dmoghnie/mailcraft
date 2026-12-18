//! A picture fitted to send to a model: one bigger than models look at ([`SIDE_PIXELS`] on its
//! longer side) or than a model takes ([`PAGE_MOST`] bytes) is drawn smaller, upright as its
//! camera says, on white, as a JPEG, rather than refused. Pictures are hostile: read within the
//! limits the reading pane reads them in ([`mailcraft_model::job::PICTURE_FILE_MOST`] and the
//! rest), never a crash (`fuzz/fuzz_targets/attachments/picture_fit.rs`).

use std::io::Cursor;

use image::{ImageDecoder as _, ImageReader, Limits};
use mailcraft_model::job::{PICTURE_DECODE_MOST, PICTURE_FILE_MOST, PICTURE_SIDE_MOST};

use super::pages::{PAGE_MOST, QUALITY, SIDE_PIXELS};

/// A lower quality, for a picture whose JPEG is still too big at [`QUALITY`].
const QUALITY_LOW: u8 = 60;

/// What a picture is, fitted to send.
#[derive(Debug, PartialEq, Eq)]
pub enum Fitted {
    /// It's small enough: sent as it is.
    AsIs,
    /// Drawn smaller, as a JPEG.
    Smaller(Vec<u8>),
    /// It couldn't be read, or is too big to read.
    Unread,
}

/// Picture `data` fitted to send to a model.
#[doc(hidden)]
pub fn fit_picture(data: &[u8]) -> Fitted {
    if data.len() > PICTURE_FILE_MOST {
        return Fitted::Unread;
    }
    let Some((w, h)) = reader(data).and_then(|r| r.into_dimensions().ok()) else { return Fitted::Unread };
    if w <= SIDE_PIXELS && h <= SIDE_PIXELS && data.len() <= PAGE_MOST {
        return Fitted::AsIs;
    }
    let owned = data.to_vec();
    // `image`'s decoders are hostile input's readers: a panic in one is a picture unread.
    std::panic::catch_unwind(move || smaller(&owned, SIDE_PIXELS)).ok().flatten().map_or(Fitted::Unread, Fitted::Smaller)
}

/// A reader of `data` within the reading pane's limits, its format guessed from its bytes.
fn reader(data: &[u8]) -> Option<ImageReader<Cursor<&[u8]>>> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(PICTURE_SIDE_MOST);
    limits.max_image_height = Some(PICTURE_SIDE_MOST);
    limits.max_alloc = Some(PICTURE_DECODE_MOST);
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format().ok()?;
    reader.limits(limits);
    Some(reader)
}

/// `data` drawn at most `side` pixels on a side, upright, on white, as a JPEG of at most
/// [`PAGE_MOST`] bytes.
fn smaller(data: &[u8], side: u32) -> Option<Vec<u8>> {
    let mut decoder = reader(data)?.into_decoder().ok()?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(orientation);
    let rgba = picture.thumbnail(side, side).to_rgba8();
    let (width, height) = rgba.dimensions();
    // Drawn on white: a JPEG has no transparency, and what's clear would come out black.
    let on_white = |c: u8, a: u8| u8::try_from((u16::from(c) * u16::from(a) + 255 * (255 - u16::from(a))) / 255).unwrap_or(255);
    let rgb: Vec<u8> = rgba.as_raw().as_chunks::<4>().0.iter().flat_map(|&[r, g, b, a]| [on_white(r, a), on_white(g, a), on_white(b, a)]).collect();
    [QUALITY, QUALITY_LOW].into_iter().find_map(|quality| {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality).encode(&rgb, width, height, image::ExtendedColorType::Rgb8).ok()?;
        (jpeg.len() <= PAGE_MOST).then_some(jpeg)
    })
}
