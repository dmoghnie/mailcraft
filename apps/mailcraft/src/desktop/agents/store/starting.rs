//! A store that isn't open yet (fork issue 237): what a failed start means for the window, and
//! when it's tried again. A start may take minutes on a busy computer (its database made, its
//! program unpacked again, a backup restored), and may fail for reasons that pass (another
//! MailCraft still closing the store). Neither says anything about the store's files, so
//! neither offers their backup: only the helper's own word does.
use super::{Bridge, Notice};
use std::io;
use std::time::{Duration, Instant};

/// How a store that isn't open is waited for and tried again.
#[derive(Clone, Copy)]
pub(super) struct Pace {
    /// How long the helper's first answer is waited for before the window says the start is
    /// taking a while. It is waited for on after that: given up on, it would only start over.
    /// (The Windows helper's first answer has its own, fixed wait.)
    #[cfg_attr(windows, allow(dead_code))]
    pub(super) said_after: Duration,
    /// How long after a start failed, for no reason its helper named, the next is tried
    /// unasked; twice as long each time after.
    pub(super) retry_first: Duration,
    /// The longest between two such tries.
    pub(super) retry_most: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self { said_after: Duration::from_secs(120), retry_first: Duration::from_secs(15), retry_most: Duration::from_secs(300) }
    }
}

impl Bridge {
    /// The helper asked to start the store (`first`) answered with `error`, or ended without an
    /// answer: the window is told, with the backup when it may be offered, and a failure that
    /// may pass is tried again later.
    pub(super) fn start_failed(&mut self, first: &str, error: &io::Error) {
        use mailcraft_agent_store::{Damaged, Refusal};
        use mailcraft_ui_egui::AgentStoreRefusal as Said;
        let said = error.get_ref();
        let refusal = said.and_then(|e| e.downcast_ref::<Refusal>()).map(|refusal| match refusal {
            Refusal::Newer => Said::Newer,
            Refusal::OtherMachine => Said::OtherMachine,
            Refusal::UpgradeFailed => Said::UpgradeFailed,
            Refusal::OtherVersion => Said::OtherVersion,
        });
        let damaged = said.is_some_and(|e| e.is::<Damaged>());
        // Guard: the backup is offered only on the helper's own word that the store's files
        // can't be used here (another processor's, another database version's, or damaged as
        // PostgreSQL itself said). A start that timed out, lost its connection or failed on the
        // database program's own files says nothing of them: offered then, a store that opens
        // a minute later would be set aside for an older backup. A newer MailCraft's store, or
        // one a step failed on, isn't carried on from an older backup either. Nor again once
        // carrying on from it failed.
        let offered = first == "local.ready" && (damaged || matches!(refusal, Some(Said::OtherMachine | Said::OtherVersion)));
        let backup = self.backup_made().filter(|_| offered);
        let named = refusal.is_some() || damaged;
        // Told once, each later start failing quietly; but a reason the helper names only at a
        // later start (the first was lost to something that passed) is told then, with its
        // offer. Asked to carry on, the person hears again however it went.
        let untold = !self.told_unavailable || (named && !self.told_why);
        if first != "local.ready" || untold {
            let _ = self.notices.try_send(Notice::Unavailable(refusal, backup));
            self.told_unavailable = true;
            self.told_why = named;
        }
        // What the helper named stays so until MailCraft or the folder changes; anything else
        // may pass, and is tried again unasked. (Not on Windows, whose helper names no reason:
        // there every failure would be tried again for good.)
        if named {
            self.retry = None;
        } else if cfg!(unix) && self.retry.is_none() {
            self.retry = Instant::now().checked_add(self.pace.retry_first).map(|at| (at, self.pace.retry_first));
        }
        self.ctx.request_repaint();
    }

    /// How long until the store is next started unasked: none while it's open, or after a
    /// failure its helper named.
    pub(super) fn retry_in(&self) -> Option<Duration> {
        let (at, _) = self.retry.filter(|_| self.client.is_none())?;
        Some(at.saturating_duration_since(Instant::now()))
    }

    /// Start the store again, unasked, when it's time to.
    pub(super) fn retry_start(&mut self) {
        let Some((at, waited)) = self.retry.filter(|_| self.client.is_none()) else { return };
        if Instant::now() < at {
            return;
        }
        // The next try, should this one fail too: `start_failed` keeps it.
        let next = waited.saturating_mul(2).min(self.pace.retry_most);
        self.retry = Instant::now().checked_add(next).map(|at| (at, next));
        let _ = self.connect("local.ready", &|| false);
    }
}
