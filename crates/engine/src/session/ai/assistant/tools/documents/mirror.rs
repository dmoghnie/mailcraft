//! The documents' records on their way to the agents' store (desktop only), which keeps a copy
//! of them: each one's folder, path inside it, source, the item's id there, dates, size, hash
//! and kind, never what it says. The index here is the one that's searched; the store's copy
//! follows it, one batch at a time ([`Session::documents_take`]), each answered
//! ([`Session::documents_stored`]). The first batch after MailCraft starts lets go of what the
//! store kept and every record follows, so the copy is made whole again however the last run
//! ended. Without the store (the command line, the phones, the browser) nothing is taken, and
//! nothing waits: the next whole copy holds it.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::book::{DOCUMENTS_MOST, Document};
use crate::Session;

/// The most writes in one batch: the store takes no more at once, so the largest batch (each
/// record's path and source at their longest) stays under the shortest line its transports carry.
pub const DOC_WRITES_MOST: usize = 64;
/// The most writes that wait: past it, a whole copy is made again instead.
const QUEUE_MOST: usize = DOCUMENTS_MOST * 2;
/// How long a batch the store couldn't take waits before it's sent again, and how long before
/// a whole copy is tried again after one it refused, in seconds.
const RETRY_SECS: i64 = 30;
const REFUSED_SECS: i64 = 3600;

/// One change to the store's copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum DocWrite {
    /// Everything it keeps of documents let go: what follows is all there is.
    Reset,
    /// A document's record kept, in place of the one with its id.
    Put { document: Document },
    /// The record with this id let go.
    Drop { id: String },
}

/// Why a batch wasn't kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocsNotKept {
    /// The store couldn't be reached: the batch is sent again.
    Unavailable(String),
    /// The store said no to it: a whole copy is made again, later.
    Refused(String),
}

/// What waits for the store.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct Mirror {
    /// A whole copy was begun since MailCraft started: from then on each change follows.
    whole: bool,
    queue: VecDeque<DocWrite>,
    /// The batch on its way.
    sent: Option<Vec<DocWrite>>,
    /// Nothing is sent before this.
    wait_until: i64,
}

impl Mirror {
    fn write(&mut self, write: DocWrite) {
        if !self.whole {
            return;
        }
        if self.queue.len() >= QUEUE_MOST {
            // Too far behind (the store away for long): the next whole copy holds it all.
            self.queue.clear();
            self.whole = false;
            return;
        }
        self.queue.push_back(write);
    }

    pub(super) fn put(&mut self, document: Document) {
        self.write(DocWrite::Put { document });
    }

    pub(super) fn drop_one(&mut self, id: &str) {
        self.write(DocWrite::Drop { id: id.to_string() });
    }
}

impl Session {
    /// The next batch for the agents' store, when one is due and none is on its way: taken by
    /// the desktop app, which has the store, and answered with [`Session::documents_stored`].
    pub fn documents_take(&mut self) -> Option<Vec<DocWrite>> {
        let now = self.clock.now;
        let d = &mut self.ai.assistant.documents;
        if d.mirror.sent.is_some() || now < d.mirror.wait_until {
            return None;
        }
        if !d.mirror.whole {
            d.mirror.whole = true;
            d.mirror.queue = std::iter::once(DocWrite::Reset).chain(d.book.all().cloned().map(|document| DocWrite::Put { document })).collect();
        }
        if d.mirror.queue.is_empty() {
            return None;
        }
        let n = d.mirror.queue.len().min(DOC_WRITES_MOST);
        let batch: Vec<DocWrite> = d.mirror.queue.drain(..n).collect();
        d.mirror.sent = Some(batch.clone());
        Some(batch)
    }

    /// The store's answer to the batch taken last.
    pub fn documents_stored(&mut self, answer: Result<(), DocsNotKept>) {
        let now = self.clock.now;
        let m = &mut self.ai.assistant.documents.mirror;
        let Some(batch) = m.sent.take() else { return };
        match answer {
            Ok(()) => {}
            Err(DocsNotKept::Unavailable(_)) => {
                for write in batch.into_iter().rev() {
                    m.queue.push_front(write);
                }
                m.wait_until = now.saturating_add(RETRY_SECS);
            }
            Err(DocsNotKept::Refused(why)) => {
                log::warn!("the agents' store refused the documents' records: {why}");
                m.queue.clear();
                m.whole = false;
                m.wait_until = now.saturating_add(REFUSED_SECS);
            }
        }
    }
}
