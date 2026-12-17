//! A conversion and a network delivery cannot own the same queued message concurrently.
use super::*;

pub struct OutboxUse {
    account: String,
    users: Arc<Mutex<HashMap<String, usize>>>,
}

impl Drop for OutboxUse {
    fn drop(&mut self) {
        let mut users = self.users.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = users.get_mut(&self.account) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                users.remove(&self.account);
            }
        }
    }
}

impl Store {
    /// A delivery or queue write may share the account with other normal workers.
    /// A conversion needs exclusive ownership, and returns immediately if a send is active.
    pub fn use_outbox(&self, account: &str, converting: bool) -> Result<OutboxUse> {
        let mut users = self.outbox_users.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = users.get(account).copied();
        if (converting && count.is_some()) || count == Some(0) {
            return Err(StoreError::Busy { path: "Outbox".into() });
        }
        users.insert(account.to_owned(), if converting { 0 } else { count.unwrap_or(0).saturating_add(1) });
        Ok(OutboxUse { account: account.to_owned(), users: self.outbox_users.clone() })
    }

    /// Whether any account's Outbox is in use now: a message being sent (from the Outbox, or
    /// kept there as it fails), or the Outbox being converted. A process handing the data folder
    /// to another waits for it to go ([`OutboxUse`] let go): stopped mid-send, a message the
    /// server took stays in the Outbox, and the next process sends it again.
    pub fn outbox_in_use(&self) -> bool {
        !self.outbox_users.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }

    /// A delivery succeeded or was permanently refused, but its Outbox files could not
    /// record the outcome. A different transport must not treat that entry as unsent.
    pub fn outbox_outcome_unwritten(&self, account: &str, id: u64) {
        self.unfinished_outbox_updates.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert((account.to_owned(), id));
    }

    /// An interrupted conversion may leave an inactive account's files. Never give its
    /// ID to an unrelated new account, which would otherwise send mail from that queue.
    pub fn has_account_files(&self, account: &str) -> bool {
        self.files.exists(&self.account_dir(account))
    }

    /// Verify both halves of every live row while copying to an unpublished account.
    /// A live metadata file with a missing body must stop conversion. Tombstones suppress
    /// either half of a previously removed message.
    pub fn stage_outbox(&self, from: &str, to: &str) -> Result<()> {
        let dir = self.outbox_dir(from);
        let files = self.files.list_checked(&dir).map_err(io_err(&dir))?;
        let mut ids = std::collections::BTreeSet::new();
        let mut removed = std::collections::BTreeSet::new();
        for (name, path) in files {
            let Some((stem, ext)) = name.rsplit_once('.') else { continue };
            if !matches!(ext, "json" | "eml" | "gone") {
                continue;
            }
            let id = stem
                .parse::<u64>()
                .ok()
                .filter(|id| id.to_string() == stem)
                .ok_or_else(|| StoreError::Damaged { path: path.display().to_string(), what: "invalid queued message ID".into() })?;
            if ext == "gone" {
                removed.insert(id);
            } else {
                ids.insert(id);
            }
        }
        for id in ids.difference(&removed) {
            if self.unfinished_outbox_updates.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&(from.to_owned(), *id)) {
                return Err(StoreError::Damaged {
                    path: "Outbox".into(),
                    what: "a delivery outcome could not be saved; review and remove that queued message before moving the account".into(),
                });
            }
            let meta = dir.join(format!("{id}.json"));
            let bytes = self.files.read(&meta).map_err(io_err(&meta))?;
            let item: OutboxItem = serde_json::from_slice(&bytes).map_err(|source| StoreError::Json { path: meta.display().to_string(), source })?;
            if item.id != *id {
                return Err(StoreError::Damaged { path: meta.display().to_string(), what: "queued message ID does not match its file".into() });
            }
            let body = dir.join(format!("{id}.eml"));
            let raw = self.files.read(&body).map_err(io_err(&body))?;
            self.outbox_add(to, &item, &raw)?;
        }
        self.seal(to)?;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((packs, _)) = self.in_data_file(to)
            && !ids.is_subset(&removed)
        {
            packs.keep_file_names()?;
        }
        Ok(())
    }
}
