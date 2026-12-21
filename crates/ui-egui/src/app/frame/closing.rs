//! Closing the window: kept running in the notification area, or asked first about what
//! closing would lose (messages being written, online-only accounts' unsent mail or changes, an
//! import, a backup, data files to compact, an update), or closed, what's held kept first.

use super::*;

impl MailApp {
    /// Closing with messages being written, online-only accounts' unsent mail or changes held in
    /// memory, a data file being imported or to be compacted, or an update waiting: ask first.
    pub(super) fn decide_close(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.ui.exit_wanted) {
            self.exit(ctx);
        }
        self.forget_cancelled_close();
        // Decided already (Close anyway, an update's restart or its question answered, the
        // graphics lost): closed now, nothing asked.
        if self.ui.close_now {
            self.ui.close_now = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if ctx.input(|i| i.viewport().close_requested()) {
            // Kept running (issue #67): the window is hidden, or minimized where it couldn't be
            // brought back from hiding; nothing ends and nothing is asked. Exit, an update's restart and a close already being
            // answered go on to close it.
            let ending = self.ui.quit_wanted || self.ui.closing_anyway || self.ui.restart_wanted || self.ui.graphics_lost;
            if self.session.prefs.close_to_tray
                && !ending
                && let Some(kept) = self.services.kept_on_close()
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                match kept {
                    KeptOnClose::Hidden => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                        self.ui.in_tray = true;
                    }
                    KeptOnClose::Minimized => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        self.ui.minimized_away = Some(false);
                    }
                }
                return;
            }
            // Messages being written: kept as drafts if wanted, as Outlook asks; never lost.
            let written = self.session.all_composes().filter(|c| self.session.written(c) && !c.sending).count();
            let (unsent, changes) = self.session.lost_on_close();
            let kept = self.session.pim_lost_on_close();
            // Messages still on their way: not in the Outbox yet, so closing now would lose them.
            let sending = self.session.all_composes().filter(|c| c.sending).count();
            let asked = if self.ui.closing_anyway {
                false
            } else if written > 0 {
                self.ui.dialog = Some(Dialog::SaveOnClose(written));
                self.ui.dialog_for = None;
                true
            } else if unsent + changes + sending + kept > 0 {
                self.ui.dialog = Some(Dialog::LostOnClose { unsent, changes, sending, kept });
                true
            } else if super::super::importing::ask_on_close(&self.session) {
                // It pauses, and goes on as MailCraft opens again: said, not asked to be undone.
                self.ask_import_on_close();
                true
            } else if self.ask_backup_on_close() {
                // A backup started by hand: asked whether to stop it (one on the schedule stops quietly).
                true
            } else if self.ask_compact_on_close() {
                // Data files compacted first, when that was chosen and is short (or offered by
                // hand, when it isn't); the part that has a file to itself is waited for.
                true
            } else if self.ask_about_update() {
                // An update about to be installed, or still downloading: said first.
                self.ask_update_on_close();
                true
            } else {
                false
            };
            if asked {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.ui.close_asked = true;
                // Exit from the notification area's icon: the question needs the window.
                if self.ui.in_tray {
                    self.show_window(ctx);
                }
                // Closed from the taskbar or the Dock while minimized: the window comes back to ask.
                if ctx.input(|i| i.viewport().minimized == Some(true)) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            } else {
                // Closing, however it was decided (nothing to ask, Don't save, Close anyway, the
                // graphics lost): the messages held while their drafts were on the way to the
                // server were chosen to be kept, and the save may never finish (#53). On this
                // computer now, with the pool, as a minimized window draws no frame to send them.
                // Messages waiting to be undone go now, rather than at the next start.
                let released = self.session.release_undo_holds();
                let kept = self.session.keep_held();
                // Messages to be encrypted this computer couldn't keep: still held, or open
                // again, and the window stays open to say so, shown (Exit from the notification
                // area's icon) and no update restarted (found in review: they were lost).
                let unkept = match &kept {
                    Ok(_) => self.flush_jobs_closing(),
                    Err(e) => {
                        self.session.notice(e.to_string(), true);
                        if released {
                            self.flush_jobs();
                        }
                        true
                    }
                };
                // With the graphics lost it can say nothing, nor be answered: it closes all the
                // same (found in review: it was kept running, its window dead).
                if unkept && self.ui.graphics_lost {
                    log::error!("graphics: a message to be encrypted couldn't be kept on this computer");
                } else if unkept {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    (self.ui.closing_anyway, self.ui.quit_wanted, self.ui.restart_wanted) = (false, false, false);
                    self.show_window(ctx);
                    return;
                }
                if self.ui.restart_wanted {
                    // Restart now, and nothing stopped the close: the new version opens once
                    // installed.
                    self.services.restart_to_update();
                }
            }
        }
    }
}
