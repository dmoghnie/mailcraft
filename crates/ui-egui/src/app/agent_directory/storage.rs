//! Local operator controls for the agent database. The external control channel cannot construct these requests.
use super::*;
use std::path::PathBuf;

#[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), derive(serde::Serialize))]
pub enum StorageWork {
    Usage(i64),
    Limits {
        session: i64,
        run: i64,
        agent: i64,
    },
    /// Drop a run's scratch tables, then show its usage again.
    DropTables(i64),
    /// Keep an ended run's scratch tables past the days they're kept, or stop keeping them, then
    /// show its usage again.
    KeepTables {
        session: i64,
        keep: bool,
    },
    Save(PathBuf),
    Restore(PathBuf),
}
#[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), derive(serde::Deserialize))]
pub struct StorageReply {
    pub run: i64,
    pub agent: i64,
    pub run_limit: i64,
    pub agent_limit: i64,
    /// Of `run`, the run's scratch tables: its schema's tables and what its objects keep in the
    /// catalogue, above zero whenever it has a schema (none where the store has no tables).
    #[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), serde(default))]
    pub tables: i64,
    /// The person keeps the run's tables once it has ended: they aren't dropped by themselves.
    #[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), serde(default))]
    pub kept: bool,
}
pub struct StorageRequest {
    pub work: StorageWork,
    pub reply: Sender<Result<Option<StorageReply>, String>>,
}

#[derive(Default)]
pub(crate) struct Storage {
    pub pending: Option<StorageWork>,
    pub pick_save: bool,
    pub pick_restore: bool,
    pub confirm: Option<PathBuf>,
    /// The run whose scratch tables the person asked to drop, waiting for them to confirm.
    pub confirm_drop: Option<i64>,
    pub usage: Option<StorageReply>,
    pub run_limit: i64,
    pub agent_limit: i64,
    pub viewing: Option<i64>,
    pub opened: bool,
    pub error: Option<String>,
    pub done: bool,
    incoming: Option<Receiver<Result<Option<StorageReply>, String>>>,
    /// The work on its way is a restore.
    restoring: bool,
    /// A restore finished since the window last looked: what it holds of the store (the business
    /// hub's deals) is read again.
    restored: bool,
}
impl Storage {
    pub fn poll(&mut self) {
        let Some(rx) = &self.incoming else { return };
        match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Ok(Ok(Some(usage))) => {
                self.run_limit = usage.run_limit;
                self.agent_limit = usage.agent_limit;
                self.usage = Some(usage);
            }
            Ok(Ok(None)) => {
                self.done = true;
                self.viewing = None;
                self.usage = None;
                self.restored |= self.restoring;
            }
            Ok(Err(error)) => self.error = Some(error),
            Err(_) => self.error = Some("agent store unavailable".into()),
        }
        self.incoming = None;
        self.restoring = false;
    }
    pub fn busy(&self) -> bool {
        self.incoming.is_some() || self.pending.is_some()
    }
}
impl MailApp {
    /// Restore the agents' store from the backup at `path`: what File › Info's agent storage
    /// does once the person confirms it.
    pub fn restore_agent_store(&mut self, path: PathBuf) {
        self.ui.agents.directory.storage.pending = Some(StorageWork::Restore(path));
    }

    /// The window's next request to the agents' store's storage, taken each frame by the desktop
    /// app; first, the answer to the last one, wherever it's shown.
    pub fn take_local_storage_request(&mut self) -> Option<StorageRequest> {
        let storage = &mut self.ui.agents.directory.storage;
        storage.poll();
        if std::mem::take(&mut storage.restored) {
            self.session.hub.restored();
        }
        if std::mem::take(&mut storage.pick_save)
            && let Some(path) = self.services.save_path("agent-store.mailcraft-agents")
        {
            storage.pending = Some(StorageWork::Save(path));
        }
        if std::mem::take(&mut storage.pick_restore) {
            storage.confirm = self.services.pick_files().into_iter().next();
        }
        // File › Info's first, else the assistant's Agents view's (fork issue 143).
        let Some(work) = storage.pending.take() else { return self.ui.assistant.agents.store.take_storage() };
        self.ui.assistant.agents.store.storage_not_taken();
        let (reply, rx) = channel();
        storage.incoming = Some(rx);
        storage.restoring = matches!(work, StorageWork::Restore(_));
        storage.error = None;
        storage.done = false;
        Some(StorageRequest { work, reply })
    }

    /// One the agents' store couldn't take yet: given again by the next call, unless the person
    /// asked for another meanwhile.
    pub fn local_storage_request_later(&mut self, req: StorageRequest) {
        // The Agents view's own is asked again by the view.
        let Some(req) = self.ui.assistant.agents.store.storage_later(req) else { return };
        let storage = &mut self.ui.agents.directory.storage;
        if storage.pending.is_none() {
            storage.pending = Some(req.work);
        }
        storage.incoming = None;
    }
}
