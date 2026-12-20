//! The settings: the simplified ribbon's buttons, Home's and those added.

use super::*;

/// The ribbon's Home buttons, by the command each runs, in their order there.
pub const HOME_BUTTONS: [&str; 19] = [
    "mail.new",
    "mail.delete",
    "mail.archive",
    "mail.junk",
    "mail.move",
    "quickStep.run",
    "rules.list",
    "mail.reply",
    "mail.replyAll",
    "mail.forward",
    "mail.toggleRead",
    "mail.flag",
    "mail.categorize",
    "mail.pin",
    "mail.snooze",
    "list.filter",
    "assistant.pane",
    "ui.aiSettings",
    "mail.digest",
];

/// The simplified ribbon's buttons as it starts: the most used of Home's.
pub const RIBBON_ROW: [&str; 8] =
    ["mail.new", "mail.delete", "mail.archive", "mail.move", "mail.reply", "mail.replyAll", "mail.forward", "mail.flag"];

/// The most commands besides Home's own the simplified ribbon takes: each is reached by a digit
/// after Alt, H, as Outlook numbers what's added to its toolbar.
pub const RIBBON_ADDED_MOST: usize = 9;

/// The most buttons the simplified ribbon takes: Home's, and those added.
pub const RIBBON_MOST: usize = HOME_BUTTONS.len() + RIBBON_ADDED_MOST;

impl Session {
    /// The simplified ribbon's buttons, by command, in order: each once, only commands (a
    /// settings file from another version may name others), and at most [`RIBBON_ADDED_MOST`]
    /// besides Home's. Only the first [`RIBBON_MOST`] named are read: the file may be damaged.
    pub fn ribbon_row(&self) -> Vec<&'static str> {
        let reg = self.registry();
        let named: Vec<&str> =
            if self.prefs.ribbon_buttons.is_empty() { RIBBON_ROW.to_vec() } else { self.prefs.ribbon_buttons.iter().map(String::as_str).collect() };
        let mut row: Vec<&'static str> = Vec::new();
        let mut added = 0usize;
        for name in named.into_iter().take(RIBBON_MOST) {
            let Some(id) = reg.get(name).map(|c| c.id) else { continue };
            if row.contains(&id) {
                continue;
            }
            if !HOME_BUTTONS.contains(&id) {
                if added >= RIBBON_ADDED_MOST {
                    continue;
                }
                added = added.saturating_add(1);
            }
            row.push(id);
        }
        row
    }
}
