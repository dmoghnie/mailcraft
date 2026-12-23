//! The window's requests to the agents' store for the indexed documents' records (fork issue
//! 213): the session's next batch of writes, sent one at a time, answered with whether it was
//! kept. Only the desktop app has the store: it takes a request each frame and sends the answer
//! back. Without it nothing is taken, and the session keeps nothing waiting.
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use mailcraft_engine::{DocWrite, DocsNotKept};

use super::MailApp;

/// A batch for the store, and where its answer goes.
pub struct DocumentsRequest {
    pub writes: Vec<DocWrite>,
    pub reply: Sender<Result<(), DocsNotKept>>,
}

impl MailApp {
    /// The store's answer to the batch taken last, given to the session; then the next batch, if
    /// one is due. Called each frame by the desktop app, which has the store.
    pub fn take_documents_request(&mut self) -> Option<DocumentsRequest> {
        if let Some(rx) = &self.ui.agents.directory.documents {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Ok(answer) => self.session.documents_stored(answer),
                Err(TryRecvError::Disconnected) => self.session.documents_stored(Err(DocsNotKept::Unavailable("agent store unavailable".into()))),
            }
            self.ui.agents.directory.documents = None;
        }
        let writes = self.session.documents_take()?;
        let (reply, rx) = channel();
        self.ui.agents.directory.documents = Some(rx);
        Some(DocumentsRequest { writes, reply })
    }
}

/// The receiver of the store's answer, while a batch is on its way.
pub(crate) type DocumentsAnswer = Option<Receiver<Result<(), DocsNotKept>>>;
