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
    /// How often the backup an offer names is looked at, while the offer may be up.
    pub(super) offer_look: Duration,
}

/// The backup the window was offered for a store that didn't open: when it was made, and its
/// file as it was then, so that it's read again only once it changed.
pub(super) struct Offered {
    made: i64,
    file: Option<(std::time::SystemTime, u64)>,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            said_after: Duration::from_secs(120),
            retry_first: Duration::from_secs(15),
            retry_most: Duration::from_secs(300),
            offer_look: Duration::from_secs(5),
        }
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
            self.offered = backup.map(|made| Offered { made, file: self.backup_file() });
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
    fn retry_in(&self) -> Option<Duration> {
        let (at, _) = self.retry.filter(|_| self.client.is_none())?;
        Some(at.saturating_duration_since(Instant::now()))
    }

    /// How long the worker waits for work before it looks at a store that isn't open: to start
    /// it again, or at the backup it offered. None: until work comes.
    pub(super) fn idle_for(&self) -> Option<Duration> {
        let look = self.offered.as_ref().filter(|_| self.client.is_none()).map(|_| self.pace.offer_look);
        match (self.retry_in(), look) {
            (Some(retry), Some(look)) => Some(retry.min(look)),
            (retry, look) => retry.or(look),
        }
    }

    /// The backup's file beside the store, as it is now: when it was written, and its size.
    fn backup_file(&self) -> Option<(std::time::SystemTime, u64)> {
        #[cfg(unix)]
        let path = mailcraft_agent_store::backup::current::path(&self.cluster);
        // The Windows helper keeps none yet.
        #[cfg(windows)]
        let path: Option<std::path::PathBuf> = None;
        let meta = std::fs::metadata(path?).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    /// While the window may still offer the store's backup: tell it when another one stands
    /// beside the store now (the offer names that one, which Restore would carry on from), or
    /// none does (there's nothing left to offer). The offer named the backup there was when it
    /// was first made, however long it stayed up.
    pub(super) fn look_at_offer(&mut self) {
        let Some(offered) = self.offered.as_ref().filter(|_| self.client.is_none()) else { return };
        let file = self.backup_file();
        if file == offered.file {
            return;
        }
        let now = self.backup_made();
        if now != Some(offered.made) {
            let _ = self.notices.try_send(Notice::BackupNow(now));
            self.ctx.request_repaint();
        }
        self.offered = now.map(|made| Offered { made, file });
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
