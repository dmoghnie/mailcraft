//! A draft's contact groups (gap 25), kept with it as its follow-up is (#297). A draft goes to
//! Drafts with each group's people in its place, as another app reads it; MailCraft keeps the
//! boxes as they were written, the groups in them, in its own data ([`DRAFT_GROUPS`]) under the
//! draft's Message-ID. Opened again, the boxes come back so, and Send checks each group again: one
//! that's gone, too big or too deep is said then, never sent to cut short or left out. A draft
//! changed elsewhere since (to other people) opens as it is now.
//!
//! Never in the message: only what MailCraft kept puts a group back, never a header someone else
//! could write (a stand-in read from a message is left out, [`addr::format_field`]).

use mailcraft_model::thread::norm_id;
use serde::{Deserialize, Serialize};

use super::*;

/// Where the boxes of drafts with contact groups in them are kept.
pub(crate) const DRAFT_GROUPS: &str = "draft-groups.json";
/// Drafts' boxes kept at most; past it, the oldest are let go.
const DRAFTS_MAX: usize = 1000;
/// The longest box kept, in bytes: a longer one's draft opens with the people it was kept to.
const BOX_MAX: usize = 1 << 18;

/// The boxes of the draft with this Message-ID, as written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DraftGroups {
    pub message_id: String,
    /// To, Cc and Bcc, as written: the groups' entries in them.
    pub boxes: [String; 3],
    /// Who the draft was kept to: To's, Cc's and Bcc's addresses, in lower case.
    pub kept: [Vec<String>; 3],
}

/// The addresses of `list`, in lower case: how a draft's boxes are compared with the draft.
fn emails(list: &[EmailAddress]) -> Vec<String> {
    list.iter().map(|a| a.email.trim().to_ascii_lowercase()).collect()
}

/// Whether `d` can be one: a Message-ID, boxes no longer than [`BOX_MAX`], a group in one.
fn sound(d: &DraftGroups) -> bool {
    !d.message_id.is_empty()
        && d.boxes.iter().all(|b| b.len() <= BOX_MAX)
        && d.boxes.iter().any(|b| addr::groups::may_hold_group(b))
        && d.kept.iter().all(|k| k.len() <= BOX_MAX)
}

/// The drafts' boxes read from the disk that can be ones, at most [`DRAFTS_MAX`] (the newest).
pub(crate) fn sound_draft_groups(mut read: Vec<DraftGroups>) -> Vec<DraftGroups> {
    read.retain(sound);
    let over = read.len().saturating_sub(DRAFTS_MAX);
    read.drain(..over);
    read
}

impl Session {
    /// `c` is kept as draft `d` with Message-ID `mid`: its boxes are kept with that draft when a
    /// contact group is in one, and none with the copy it replaces.
    pub(crate) fn keep_draft_groups(&mut self, c: &Compose, d: &mime::Draft, mid: &str) {
        let (was, now) = (norm_id(&c.draft_id), norm_id(mid));
        let drafts = &mut self.recipient_groups.drafts;
        let before = drafts.len();
        drafts.retain(|g| g.message_id != was && g.message_id != now);
        let mut changed = drafts.len() != before;
        let kept =
            DraftGroups { message_id: now, boxes: [c.to.clone(), c.cc.clone(), c.bcc.clone()], kept: [emails(&d.to), emails(&d.cc), emails(&d.bcc)] };
        if sound(&kept) {
            if drafts.len() >= DRAFTS_MAX {
                drafts.remove(0);
            }
            drafts.push(kept);
            changed = true;
        }
        if changed {
            self.save_draft_groups();
        }
    }

    /// `c`, a draft opened again: its boxes as they were written, when it was kept with a group
    /// in one and is still to the people it was kept to.
    pub(crate) fn restore_draft_groups(&self, c: &mut Compose) {
        let id = norm_id(&c.draft_id);
        let Some(g) = self.recipient_groups.drafts.iter().find(|g| !id.is_empty() && g.message_id == id) else { return };
        let now = [&c.to, &c.cc, &c.bcc].map(|b| emails(&addr::parse_valid(b)));
        if now != g.kept {
            return;
        }
        let [to, cc, bcc] = g.boxes.clone();
        c.show_bcc |= !bcc.trim().is_empty();
        (c.to, c.cc, c.bcc) = (to, cc, bcc);
    }

    /// The draft with Message-ID `id` was sent: its boxes went with it.
    pub(crate) fn forget_draft_groups(&mut self, id: &str) {
        let id = norm_id(id);
        let before = self.recipient_groups.drafts.len();
        self.recipient_groups.drafts.retain(|g| g.message_id != id);
        if self.recipient_groups.drafts.len() != before {
            self.save_draft_groups();
        }
    }

    fn save_draft_groups(&self) {
        // What couldn't be read isn't written over.
        if self.docs_unread.contains(DRAFT_GROUPS) {
            return;
        }
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(DRAFT_GROUPS, &self.recipient_groups.drafts)
        {
            log::warn!("{DRAFT_GROUPS}: {e}");
        }
    }
}
