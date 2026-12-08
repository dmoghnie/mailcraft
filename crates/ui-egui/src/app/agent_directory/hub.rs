//! The window's requests to the agents' store for the business hub's deals: the changes the
//! person approved, sent one batch at a time, answered with every deal as the store keeps them.
//! Only the desktop app has the store: it takes a request each frame and sends the answer back.
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use mailcraft_engine::hub::{Deal, HubWrite, LinkKind, NotKept};
use mailcraft_engine::model::MessageKey;

use super::MailApp;

/// A batch for the store, and where its answer goes.
pub struct HubRequest {
    pub writes: Vec<HubWrite>,
    pub reply: Sender<Result<Vec<Deal>, NotKept>>,
}

impl MailApp {
    /// The store's answer to the batch taken last, given to the session; then the next batch, if
    /// one is due. Called each frame by the desktop app, which has the store: until it is, there
    /// is no hub, and nothing offers one.
    pub fn take_hub_request(&mut self) -> Option<HubRequest> {
        let now = self.session.clock.now;
        if let Some(rx) = &self.ui.agents.directory.hub {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Ok(answer) => self.session.hub.stored(answer, now),
                Err(TryRecvError::Disconnected) => self.session.hub.stored(Err(NotKept::Unavailable("agent store unavailable".into())), now),
            }
            self.ui.agents.directory.hub = None;
            self.read_deals_folders();
        }
        let writes = self.session.hub.take(now)?;
        let (reply, rx) = channel();
        self.ui.agents.directory.hub = Some(rx);
        Some(HubRequest { writes, reply })
    }

    /// The folders of the conversations open deals link to, read, so Deals names each by its
    /// subject.
    fn read_deals_folders(&mut self) {
        let mut folders: Vec<(String, String)> = Vec::new();
        for deal in self.session.hub.deals().iter().filter(|d| d.stage.open()) {
            for link in deal.linked(LinkKind::Message) {
                if let Some(key) = MessageKey::from_id(&link.item)
                    && !folders.iter().any(|(a, f)| *a == key.account && *f == key.folder)
                {
                    folders.push((key.account, key.folder));
                }
            }
        }
        for (account, folder) in folders.iter().take(FOLDERS_READ) {
            self.session.folder_state(account, folder);
        }
    }
}

/// The most folders read for Deals at once.
const FOLDERS_READ: usize = 32;

/// The receiver of the store's answer, while a batch is on its way.
pub(crate) type HubAnswer = Option<Receiver<Result<Vec<Deal>, NotKept>>>;
