//! Closing: closed though there's something to say first, and what becomes of an update on
//! the way out.

use crate::*;

impl MailApp {
    /// Close though there's something to say first: a data file being imported, then what
    /// becomes of an update, are still said before MailCraft goes; the answer closes (and
    /// Cancel there leaves the next close asking everything again).
    pub(super) fn close_anyway(&mut self) {
        if crate::app::importing::ask_on_close(&self.session) {
            self.ask_import_on_close();
        } else if self.ask_backup_on_close() {
            // A backup started by hand: stopped, or MailCraft kept open.
        } else if self.ask_compact_on_close() {
            // Data files compacted first, when chosen; closing goes on once they're done.
        } else if self.ask_about_update() {
            self.ask_update_on_close();
        } else {
            self.ui.closing_anyway = true;
            self.ui.close_now = true;
        }
    }

    /// Committed only once nothing stops the close (`frame.rs`): a message being written can
    /// still be kept, and Cancel there leaves MailCraft as it was.
    pub(super) fn restart_to_update(&mut self) {
        if self.ui.update.ready().is_some() {
            self.ui.restart_wanted = true;
            self.ui.update_answered = true;
            self.ui.close_now = true;
        }
    }

    pub(super) fn update_on_close(&mut self, install: bool) {
        if !install {
            self.services.keep_update_for_later();
        }
        self.ui.update_answered = true;
        self.ui.closing_anyway = true;
        self.ui.close_now = true;
    }
}
