//! Starting at sign-in as the system has it (issue #87), followed frame by frame: a Mac takes
//! seconds to say whether its Login Items allow MailCraft, so the switch is read again until it
//! has said, and again when the window comes back from elsewhere while they don't, or while
//! Options shows it (the person may have gone to change it there).

use super::*;
use crate::AtSignIn;

/// How often the system is asked how its answer is coming along.
const CHECK_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

impl MailApp {
    /// This frame's look at starting at sign-in.
    pub(in crate::app) fn follow_sign_in(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.viewport().focused);
        let back = focused == Some(true) && self.ui.sign_in_away;
        if let Some(focused) = focused {
            self.ui.sign_in_away = !focused;
        }
        let Some(shown) = self.ui.at_sign_in else { return };
        // Back from elsewhere: the person may have allowed it there, or (looking at it in
        // Options) turned it off. Not at every return: asking takes a Mac seconds.
        if back && (shown == AtSignIn::NotAllowed || (shown == AtSignIn::On && self.in_options())) {
            self.services.look_at_sign_in_again();
            self.ui.sign_in_asked = true;
        }
        if shown != AtSignIn::Checking && !self.ui.sign_in_asked {
            return;
        }
        match self.services.starts_at_sign_in() {
            // Asked again, what it said before stays till it says again: that the switch is on
            // while it's asked holds only before it has ever said (#87, gap 19).
            Some(AtSignIn::Checking) => ctx.request_repaint_after(CHECK_EVERY),
            read => {
                self.ui.at_sign_in = read;
                self.ui.sign_in_asked = false;
            }
        }
    }

    /// Whether File › Options shows, where the switch is.
    fn in_options(&self) -> bool {
        self.ui.backstage.as_ref().is_some_and(|b| b.page == crate::backstage::Page::Options)
    }

    /// The switch turned on or off: the system's entry written or taken away, then read back.
    pub(in crate::app) fn start_at_sign_in(&mut self, on: bool) {
        match self.services.set_start_at_sign_in(on) {
            Ok(()) => {
                self.ui.at_sign_in = self.services.starts_at_sign_in();
                self.ui.sign_in_asked = false;
            }
            Err(e) => self.session.notice(tf!("Starting MailCraft at sign-in couldn't be changed: {error}", error = e), true),
        }
    }

    /// The system's settings where only the person can allow MailCraft to start (a Mac's Login Items).
    pub(in crate::app) fn open_sign_in_settings(&mut self) {
        if let Err(e) = self.services.open_sign_in_settings() {
            self.session.notice(tf!("Login Items couldn't be opened: {error}", error = e), true);
        }
    }
}
