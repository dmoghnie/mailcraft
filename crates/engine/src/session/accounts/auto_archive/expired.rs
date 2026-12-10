//! AutoArchive's expired mail (Outlook's option to delete expired items): set to, as it runs,
//! each message whose `Expires` (or `Expiry-Date`) has passed goes to its account's Deleted
//! Items, never deleted for good, as a sweep moves mail there (no Undo: it isn't what the user
//! just did). Not from Deleted Items itself, nor a folder AutoArchive leaves alone, nor a message
//! marked "Do not AutoArchive". Only the mail whose header is on this computer is known.

use super::*;

impl Session {
    /// Expired mail to Deleted Items, in each account AutoArchive takes. How many went.
    pub(in crate::session) fn delete_expired(&mut self) -> usize {
        let now = self.clock.now;
        let accounts: Vec<String> =
            self.accounts.iter().map(|a| a.config.id.clone()).filter(|id| self.auto_archives(id) && !self.importing.held(id)).collect();
        let mut moved = 0usize;
        let mut no_trash = false;
        for account in accounts {
            let trash = self.account(&account).and_then(|a| a.folder(FolderRole::Trash)).map(|f| f.path.clone());
            let folders: Vec<String> = self.expired_folders(&account).into_iter().filter(|f| Some(f) != trash.as_ref()).collect();
            for folder in folders {
                let gone: Vec<SharedSummary> =
                    self.folder_state(&account, &folder).messages.iter().filter(|m| m.expired(now) && !m.kept_from_archive()).cloned().collect();
                if gone.is_empty() {
                    continue;
                }
                // Never deleted for good: without a Deleted Items folder it stays.
                if trash.is_none() {
                    no_trash = true;
                    break;
                }
                match self.sweep_away(&account, &gone, false) {
                    Ok(n) => moved = moved.saturating_add(n),
                    Err(e) => log::warn!("AutoArchive: expired mail couldn't be moved: {e}"),
                }
            }
        }
        match moved {
            0 => {}
            1 => self.notice("AutoArchive: 1 expired message moved to Deleted Items".to_string(), false),
            n => self.notice(format!("AutoArchive: {n} expired messages moved to Deleted Items"), false),
        }
        if no_trash {
            self.notice("AutoArchive: expired mail stays where it is in an account without a Deleted Items folder.".to_string(), true);
        }
        moved
    }

    /// The folders of `account` whose expired mail AutoArchive moves: those it takes, never the
    /// Outbox, nor one set never to be archived.
    fn expired_folders(&self, account: &str) -> Vec<String> {
        let settings = &self.prefs.auto_archive;
        let Some(a) = self.account(account) else { return Vec::new() };
        a.folders
            .iter()
            .filter(|f| f.selectable && f.path != OUTBOX && settings.folder(account, &f.path) != Some(None))
            .map(|f| f.path.clone())
            .collect()
    }
}
