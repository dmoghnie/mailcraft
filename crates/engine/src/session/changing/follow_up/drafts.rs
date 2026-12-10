//! A follow-up chosen while writing, kept with the message's draft (issue #297), as Outlook keeps
//! the flag on the draft: saved in Drafts and opened again, the message still goes with it.
//!
//! It's kept twice. In the draft's own copy ([`mime::FOLLOW_UP_HEADER`], gap 29), so the
//! MailCraft of another computer opens the draft with it; that field is written in a draft's copy
//! alone, never in what MailCraft sends, which is built anew (another program sending the draft
//! may keep it: gap 29). And in MailCraft's own data
//! ([`DRAFT_FOLLOW_UPS`]) under the draft's Message-ID, which is read first: it holds for a draft
//! kept encrypted too. The draft's Message-ID comes back as it was written, from Drafts on a
//! server too (the copy saved again is found by it, #53); each save is a new copy, and its
//! follow-up moves to it.

use serde::{Deserialize, Serialize};

use super::*;

/// Where the follow-ups of messages kept as drafts are kept.
pub(crate) const DRAFT_FOLLOW_UPS: &str = "draft-follow-ups.json";
/// Drafts' follow-ups kept at most; past it, the oldest are let go.
const DRAFTS_MAX: usize = 1000;

/// The follow-up of the draft with this Message-ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DraftFollowUp {
    pub message_id: String,
    pub follow_up: SentFollowUp,
}

/// The drafts' follow-ups read from the disk that can be ones, at most [`DRAFTS_MAX`] (the
/// newest).
pub(crate) fn sound_drafts(mut read: Vec<DraftFollowUp>) -> Vec<DraftFollowUp> {
    read.retain(|d| replies::sound(&d.message_id, d.follow_up));
    let over = read.len().saturating_sub(DRAFTS_MAX);
    read.drain(..over);
    read
}

/// The follow-up a draft's copy `raw` says it's flagged with ([`mime::draft_follow_up`]), when
/// it can be one.
pub(crate) fn follow_up_in(raw: &[u8]) -> Option<SentFollowUp> {
    let f = mime::draft_follow_up(raw)?;
    let f = SentFollowUp { due: f.due, reminder: f.reminder };
    replies::sound_days(f).then_some(f)
}

impl Session {
    /// `c` is kept as a draft with Message-ID `mid`: its follow-up is kept with that draft, and
    /// none with the copy it replaces.
    pub(crate) fn keep_draft_follow_up(&mut self, c: &Compose, mid: &str) {
        let (was, now) = (mailcraft_model::thread::norm_id(&c.draft_id), mailcraft_model::thread::norm_id(mid));
        let before = self.draft_follow_ups.len();
        self.draft_follow_ups.retain(|d| d.message_id != was && d.message_id != now);
        let mut changed = self.draft_follow_ups.len() != before;
        if let Some(follow_up) = c.follow_up.filter(|f| replies::sound(&now, *f)) {
            if self.draft_follow_ups.len() >= DRAFTS_MAX {
                self.draft_follow_ups.remove(0);
            }
            self.draft_follow_ups.push(DraftFollowUp { message_id: now, follow_up });
            changed = true;
        }
        if changed {
            self.save_draft_follow_ups();
        }
    }

    /// The follow-up kept with the draft with Message-ID `id`, if it has one.
    pub(crate) fn draft_follow_up(&self, id: &str) -> Option<SentFollowUp> {
        let id = mailcraft_model::thread::norm_id(id);
        self.draft_follow_ups.iter().find(|d| !id.is_empty() && d.message_id == id).map(|d| d.follow_up)
    }

    /// The draft with Message-ID `id` was sent: its follow-up went with it.
    pub(crate) fn forget_draft_follow_up(&mut self, id: &str) {
        let id = mailcraft_model::thread::norm_id(id);
        let before = self.draft_follow_ups.len();
        self.draft_follow_ups.retain(|d| d.message_id != id);
        if self.draft_follow_ups.len() != before {
            self.save_draft_follow_ups();
        }
    }

    fn save_draft_follow_ups(&self) {
        // What couldn't be read isn't written over.
        if self.docs_unread.contains(DRAFT_FOLLOW_UPS) {
            return;
        }
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(DRAFT_FOLLOW_UPS, &self.draft_follow_ups)
        {
            log::warn!("{DRAFT_FOLLOW_UPS}: {e}");
        }
    }
}
