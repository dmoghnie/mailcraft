//! Starting at sign-in as the system has it (issue #87), followed frame by frame: a Mac takes
//! seconds to say whether its Login Items allow MailCraft, so the switch is read again until it
//! has said, and asked again when Options opens or the window comes back to them from elsewhere
//! (the person may have gone to change it there).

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
        let in_options = self.in_options();
        let opened = in_options && !self.ui.sign_in_in_options;
        self.ui.sign_in_in_options = in_options;
        // Work in the background is in the same settings of the system's, asked again with it.
        self.follow_background_work(ctx, in_options && (opened || back));
        let Some(shown) = self.ui.at_sign_in else { return };
        let asking = shown == AtSignIn::Checking || self.ui.sign_in_asked;
        // Options opened, or the window back to them from elsewhere: the person may have
        // changed the system's settings meanwhile. Only there, where the switch shows: asking
        // takes a Mac seconds. Back while it's being asked, the answer coming may be from
        // before: asked again once it's come.
        if in_options && (opened || back) {
            if asking {
                self.ui.sign_in_again = true;
            } else {
                self.ask_about_sign_in_again(ctx);
            }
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
                if std::mem::take(&mut self.ui.sign_in_again) {
                    self.ask_about_sign_in_again(ctx);
                }
            }
        }
    }

    /// The system's settings asked about again; what they said stays shown meanwhile.
    fn ask_about_sign_in_again(&mut self, ctx: &egui::Context) {
        self.services.look_at_sign_in_again();
        self.ui.sign_in_asked = true;
        ctx.request_repaint_after(CHECK_EVERY);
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
                // Asked after the change: what was asked before, or was to be, is moot.
                (self.ui.sign_in_asked, self.ui.sign_in_again) = (false, false);
            }
            Err(e) => self.session.notice(tf!("Starting MailCraft at sign-in couldn't be changed: {error}", error = e), true),
        }
    }

    /// The system's settings where only the person can allow MailCraft to start (a Mac's Login Items).
    pub(in crate::app) fn open_sign_in_settings(&mut self) {
        if let Err(e) = self.services.open_sign_in_settings() {
            self.session.notice(tf!("System Settings couldn't be opened: {error}", error = e), true);
        }
    }
}
