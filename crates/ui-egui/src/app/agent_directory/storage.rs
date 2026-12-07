//! Local operator controls for the agent database. The external control channel cannot construct these requests.
use super::*;
use std::path::PathBuf;

#[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), derive(serde::Serialize))]
pub enum StorageWork {
    Usage(i64),
    Limits { session: i64, run: i64, agent: i64 },
    Save(PathBuf),
    Restore(PathBuf),
}
#[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), derive(serde::Deserialize))]
pub struct StorageReply {
    pub run: i64,
    pub agent: i64,
    pub run_limit: i64,
    pub agent_limit: i64,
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
    pub usage: Option<StorageReply>,
    pub run_limit: i64,
    pub agent_limit: i64,
    pub viewing: Option<i64>,
    pub opened: bool,
    pub error: Option<String>,
    pub done: bool,
    incoming: Option<Receiver<Result<Option<StorageReply>, String>>>,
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
            }
            Ok(Err(error)) => self.error = Some(error),
            Err(_) => self.error = Some("agent store unavailable".into()),
        }
        self.incoming = None;
    }
    pub fn busy(&self) -> bool {
        self.incoming.is_some() || self.pending.is_some()
    }
}
impl MailApp {
    pub fn take_local_storage_request(&mut self) -> Option<StorageRequest> {
        let storage = &mut self.ui.agents.directory.storage;
        if std::mem::take(&mut storage.pick_save)
            && let Some(path) = self.services.save_path("agent-store.mailcraft-agents")
        {
            storage.pending = Some(StorageWork::Save(path));
        }
        if std::mem::take(&mut storage.pick_restore) {
            storage.confirm = self.services.pick_files().into_iter().next();
        }
        let work = storage.pending.take()?;
        let (reply, rx) = channel();
        storage.incoming = Some(rx);
        storage.error = None;
        storage.done = false;
        Some(StorageRequest { work, reply })
    }
}
