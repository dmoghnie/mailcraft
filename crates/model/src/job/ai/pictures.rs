//! Pictures for a model that sees them (owner decisions 10 and 14): how many one question
//! carries, the pages of a PDF drawn for it, and what a picture from mail may take to read.
//! Pictures are hostile input: the window's (`ui-egui`'s reading pane) and those sent to a model
//! (`net`, which scales a big one down) are read within the same limits, said once here.

use serde::{Deserialize, Serialize};

/// The most pictures one question carries, a PDF's pages each counted as one: the engine asks
/// for no more, and `net` sends no more across the whole question, whatever it's given.
pub const PICTURES_MOST: usize = 20;

/// The biggest picture file read, in bytes.
pub const PICTURE_FILE_MOST: usize = 30 << 20;
/// The longest side of a picture read, in pixels.
pub const PICTURE_SIDE_MOST: u32 = 12_000;
/// The most memory reading one picture may take, in bytes.
pub const PICTURE_DECODE_MOST: u64 = 256 << 20;

/// The pages of a PDF to draw, the first to the last, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiPages {
    pub first: u32,
    pub last: u32,
}

impl AiPages {
    /// Pages `first` to `last`, counted from 1, in order: none when they aren't pages.
    pub fn new(first: u32, last: u32) -> Option<AiPages> {
        (first >= 1 && last >= first).then_some(AiPages { first, last })
    }

    /// How many pages they are.
    pub fn count(self) -> usize {
        usize::try_from(self.last.saturating_sub(self.first)).unwrap_or(usize::MAX).saturating_add(1)
    }

    /// The first `most` of them (at least one): none when `most` is 0.
    pub fn first_of(self, most: usize) -> Option<AiPages> {
        let more = u32::try_from(most.checked_sub(1)?).unwrap_or(u32::MAX);
        Some(AiPages { first: self.first, last: self.last.min(self.first.saturating_add(more)) })
    }
}
