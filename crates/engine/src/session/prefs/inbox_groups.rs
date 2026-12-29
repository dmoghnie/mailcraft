//! The settings: the groups the Inbox is sorted into.

use serde::{Deserialize, Serialize};

/// The groups the Inbox is sorted into, with the Focused Inbox and the four groups on
/// (`organize::inbox_groups`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InboxGroup {
    #[default]
    Primary,
    Transactions,
    Updates,
    Promotions,
}

impl InboxGroup {
    pub const ALL: [InboxGroup; 4] = [InboxGroup::Primary, InboxGroup::Transactions, InboxGroup::Updates, InboxGroup::Promotions];

    /// Its name in commands (`list.focusTab`, `mail.moveToGroup`).
    pub fn code(self) -> &'static str {
        match self {
            InboxGroup::Primary => "primary",
            InboxGroup::Transactions => "transactions",
            InboxGroup::Updates => "updates",
            InboxGroup::Promotions => "promotions",
        }
    }

    /// Its name on screen (translated there).
    pub fn label(self) -> &'static str {
        match self {
            InboxGroup::Primary => "Primary",
            InboxGroup::Transactions => "Transactions",
            InboxGroup::Updates => "Updates",
            InboxGroup::Promotions => "Promotions",
        }
    }

    pub fn from_code(code: &str) -> Option<InboxGroup> {
        InboxGroup::ALL.into_iter().find(|g| g.code().eq_ignore_ascii_case(code))
    }
}
