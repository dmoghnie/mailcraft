//! Requests made by the person browsing File › Info.
use std::sync::mpsc::{Receiver, Sender, channel};

use super::MailApp;
pub(crate) mod storage;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), derive(serde::Serialize))]
pub enum DirectoryView {
    #[default]
    Runs,
    Events(i64),
    Conversations(i64),
    Transcript {
        session: i64,
        conversation: i64,
    },
}

pub struct DirectoryRequest {
    pub view: DirectoryView,
    pub search: String,
    pub before: Option<i64>,
    pub reply: Sender<Result<Vec<DirectoryRow>, String>>,
}

#[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), derive(serde::Deserialize))]
pub enum DirectoryRow {
    Run {
        id: i64,
        title: String,
        agent: String,
        at: i64,
        started: i64,
    },
    Event {
        id: i64,
        title: String,
        at: i64,
    },
    Conversation {
        id: i64,
        group: bool,
        /// A channel's name: a channel is a conversation with a name.
        #[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), serde(default))]
        channel: Option<String>,
    },
    Message {
        id: i64,
        sender: i64,
        agent: String,
        body: String,
        reply_to: Option<i64>,
    },
}

impl DirectoryRow {
    pub fn id(&self) -> i64 {
        match self {
            Self::Run { id, .. } | Self::Event { id, .. } | Self::Conversation { id, .. } | Self::Message { id, .. } => *id,
        }
    }
}

#[derive(Default)]
pub(crate) struct Directory {
    pub available: bool,
    pub storage: storage::Storage,
    pub search: String,
    pub selected: Option<(i64, String)>,
    pub view: DirectoryView,
    pub cursors: Vec<i64>,
    pub rows: Vec<DirectoryRow>,
    pub error: bool,
    pub loading: bool,
    pub opened: bool,
    outgoing: Option<DirectoryRequest>,
    incoming: Option<Receiver<Result<Vec<DirectoryRow>, String>>>,
}

impl Directory {
    pub fn open(&mut self, view: DirectoryView) {
        self.view = view;
        self.cursors.clear();
        self.load();
    }

    pub fn load(&mut self) {
        let (reply, rx) = channel();
        self.outgoing = Some(DirectoryRequest { view: self.view, search: self.search.clone(), before: self.cursors.last().copied(), reply });
        // Replacing the receiver discards late results for the previous search or run.
        self.incoming = Some(rx);
        self.rows.clear();
        self.error = false;
        self.loading = true;
    }

    pub fn poll(&mut self) {
        let Some(rx) = &self.incoming else { return };
        match rx.try_recv() {
            Ok(Ok(rows)) => self.rows = rows,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            _ => self.error = true,
        }
        self.loading = false;
        self.incoming = None;
    }
}

impl MailApp {
    pub fn take_local_directory_request(&mut self) -> Option<DirectoryRequest> {
        self.ui.agents.directory.available = true;
        self.ui.agents.directory.outgoing.take()
    }
}
