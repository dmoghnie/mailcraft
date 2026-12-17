//! Open loops as the session keeps them: in their sealed file, and through their commands.

use super::*;

mod approving;
mod commands;
mod keeping;
mod sending;

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 86_400;

/// A loop the assistant made in chat `c1`, writing from the studio account.
fn agent_loop() -> LoopItem {
    LoopItem::new("l0123456789".into(), "Get the contract signed", "studio", "Sam@Studio.example", CreatedBy::Chat { id: "c1".into() }, NOW)
}
