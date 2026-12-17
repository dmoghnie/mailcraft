//! MailCraft with no window here (work in the background, design H): what only the window can
//! do is said in a notification, and its click starts the window (`Services::open_window`), which
//! takes the data folder over. A dialog that came up (a password asked for, a certificate to
//! trust, an account to sign in to again, AutoArchive asking first) is told once a kind for as
//! long as this MailCraft works, never round and round; it waits, unanswered, for the window.
//! Calendar reminders are notifications alone (their window is the window's).

use super::*;

impl MailApp {
    /// A dialog only the window can answer, told of once a kind.
    pub(in crate::app) fn needs_the_window(&mut self) {
        let Some(d) = &self.ui.dialog else { return };
        let kind = std::mem::discriminant(d);
        if self.ui.needs_told.contains(&kind) {
            return;
        }
        self.ui.needs_told.push(kind);
        self.services.notify_about(tl!("MailCraft needs you"), tl!("Open MailCraft to go on."), None, false);
    }
}
