//! The settings: what a sideways swipe over a message-list row does.

use serde::{Deserialize, Serialize};

/// What a sideways swipe over a message-list row does on that message (File › Options › Mail).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SwipeAction {
    #[default]
    Archive,
    Delete,
    /// Mark it read, or unread when it's read.
    Read,
    /// Flag it, or take the flag off.
    Flag,
    /// Nothing: the row doesn't slide.
    Off,
}

impl SwipeAction {
    pub const ALL: [SwipeAction; 5] = [SwipeAction::Archive, SwipeAction::Delete, SwipeAction::Read, SwipeAction::Flag, SwipeAction::Off];

    /// Its name in commands: `view.swipe`'s values, and `list.rowAction`'s action.
    pub fn code(self) -> &'static str {
        match self {
            SwipeAction::Archive => "archive",
            SwipeAction::Delete => "delete",
            SwipeAction::Read => "read",
            SwipeAction::Flag => "flag",
            SwipeAction::Off => "off",
        }
    }

    pub fn from_code(code: &str) -> Option<SwipeAction> {
        SwipeAction::ALL.into_iter().find(|a| a.code() == code)
    }
}
