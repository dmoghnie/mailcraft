//! Work in the background as the system has it (design H), followed as starting at sign-in is
//! (`sign_in.rs`): a Mac takes seconds to say whether its Login Items allow it, so the switch is
//! read again until it has said, and asked again when Options opens or the window comes back to
//! them from elsewhere. What it said it's doing is read with it.

use super::*;
use crate::AtSignIn;

/// How often the system is asked how its answer is coming along.
const CHECK_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

impl MailApp {
    /// This frame's look at work in the background; `again`: the system's settings are asked
    /// about again (Options opened, or the window back to them).
    pub(in crate::app) fn follow_background_work(&mut self, ctx: &egui::Context, again: bool) {
        let Some(shown) = self.ui.background_work else { return };
        if again && !self.ui.background_asked {
            self.services.look_at_background_again();
            self.ui.background_asked = true;
        }
        if shown != AtSignIn::Checking && !self.ui.background_asked {
            return;
        }
        match self.services.background_work() {
            // What it said before stays till it says again.
            Some(AtSignIn::Checking) => ctx.request_repaint_after(CHECK_EVERY),
            read => {
                self.ui.background_work = read;
                self.ui.background_shown = self.services.background_shown();
                self.ui.background_asked = false;
            }
        }
    }

    /// The switch turned on or off: the system's entry written or taken away, then read back.
    pub(in crate::app) fn set_background_work(&mut self, on: bool) {
        match self.services.set_background_work(on) {
            Ok(()) => {
                self.ui.background_work = self.services.background_work();
                self.ui.background_shown = self.services.background_shown();
                self.ui.background_asked = false;
            }
            Err(e) => self.session.notice(tf!("Work in the background couldn't be changed: {error}", error = e), true),
        }
    }
}
