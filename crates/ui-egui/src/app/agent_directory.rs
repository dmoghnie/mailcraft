//! Requests made by the person browsing File › Info.
use std::sync::mpsc::{Receiver, Sender, channel};

use super::MailApp;
pub(crate) mod hub;
pub(crate) mod storage;
pub(crate) mod tasks;

pub use tasks::{TaskAction, TaskState};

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
    /// The task board, the tasks in one state.
    Tasks(TaskState),
}

pub struct DirectoryRequest {
    pub view: DirectoryView,
    pub search: String,
    pub before: Option<i64>,
    /// The person's withdraw or reassign, made before the page is read.
    pub task: Option<TaskAction>,
    /// The task board's session: with one selected, the board lists its tasks alone.
    pub session: Option<i64>,
    /// The session the person ends, before the page is read.
    pub end: Option<i64>,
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
        /// When it ended, if it did.
        #[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), serde(default))]
        ended: Option<i64>,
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
    Task {
        id: i64,
        title: String,
        offerer: i64,
        /// The offerer's agent name.
        agent: String,
        for_session: Option<i64>,
        for_conversation: Option<i64>,
        claimer: Option<i64>,
        result: Option<String>,
    },
}

impl DirectoryRow {
    pub fn id(&self) -> i64 {
        match self {
            Self::Run { id, .. } | Self::Event { id, .. } | Self::Conversation { id, .. } | Self::Message { id, .. } | Self::Task { id, .. } => *id,
        }
    }
}

#[derive(Default)]
pub(crate) struct Directory {
    pub available: bool,
    pub storage: storage::Storage,
    pub search: String,
    pub selected: Option<(i64, String)>,
    /// The selected session has ended: nothing more can be done to it.
    pub selected_ended: bool,
    pub view: DirectoryView,
    pub cursors: Vec<i64>,
    pub rows: Vec<DirectoryRow>,
    pub error: bool,
    pub loading: bool,
    pub opened: bool,
    /// The person's withdraw or reassign under way on the task board.
    pub acting: tasks::Acting,
    task: Option<TaskAction>,
    /// The session the person ends with the next page.
    end: Option<i64>,
    /// The page on its way follows the person ending the selected session.
    ending: bool,
    /// The business hub's batch on its way to the store.
    hub: hub::HubAnswer,
    outgoing: Option<DirectoryRequest>,
    incoming: Option<Receiver<Result<Vec<DirectoryRow>, String>>>,
}

impl Directory {
    pub fn open(&mut self, view: DirectoryView) {
        self.view = view;
        self.cursors.clear();
        self.acting = tasks::Acting::Nothing;
        self.load();
    }

    pub fn load(&mut self) {
        let (reply, rx) = channel();
        let task = self.task.take();
        let end = self.end.take();
        self.ending = end.is_some();
        // The board follows the session selected; opened from every session's list, it has all.
        let session = self.selected.as_ref().filter(|_| matches!(self.view, DirectoryView::Tasks(_))).map(|(id, _)| *id);
        self.outgoing =
            Some(DirectoryRequest { view: self.view, search: self.search.clone(), before: self.cursors.last().copied(), task, session, end, reply });
        // Replacing the receiver discards late results for the previous search or run.
        self.incoming = Some(rx);
        self.rows.clear();
        self.error = false;
        self.loading = true;
    }

    /// Do `action` to a task, and read the board's first page again.
    pub fn act(&mut self, action: TaskAction) {
        self.task = Some(action);
        self.acting = tasks::Acting::Nothing;
        self.cursors.clear();
        self.load();
    }

    /// End the selected session, the person's own action once they confirmed it, and show what
    /// it did: its activity, which says it ended.
    pub fn end_session(&mut self, session: i64) {
        self.end = Some(session);
        self.acting = tasks::Acting::Nothing;
        self.view = DirectoryView::Events(session);
        self.cursors.clear();
        self.load();
    }

    pub fn poll(&mut self) {
        let Some(rx) = &self.incoming else { return };
        match rx.try_recv() {
            Ok(Ok(rows)) => {
                self.rows = rows;
                self.selected_ended |= self.ending;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            _ => self.error = true,
        }
        self.ending = false;
        self.loading = false;
        self.incoming = None;
    }
}

impl MailApp {
    pub fn take_local_directory_request(&mut self) -> Option<DirectoryRequest> {
        self.ui.agents.directory.available = true;
        self.ui.agents.directory.outgoing.take()
    }

    /// One the agents' store couldn't take yet: given again by the next call, unless the person
    /// asked for another meanwhile.
    pub fn local_directory_request_later(&mut self, req: DirectoryRequest) {
        let directory = &mut self.ui.agents.directory;
        if directory.outgoing.is_none() {
            directory.outgoing = Some(req);
        }
    }
}
