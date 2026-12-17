//! What waits for the person, as the engine lists it (`Session::review_waiting`): every
//! proposal of every chat, automation and open loop, with whether it may be approved with others
//! and the rule "Always allow this" would add. Kept between frames and listed again only when a
//! chat that waits changed, so a frame reads no chat it read already. The review inbox (the rail
//! and the banner), the cards and Activity read it.

use std::hash::{DefaultHasher, Hash, Hasher};

use mailcraft_engine::loops::{SEND_IN_LOOP, START_LOOP};
use mailcraft_engine::{ReviewItem, ReviewOrigin, RunState, Session};

/// What waits, as last listed.
#[derive(Default)]
pub(crate) struct Review {
    /// What the chats that wait were like when it was listed.
    stamp: Option<u64>,
    pub(crate) items: Vec<ReviewItem>,
}

impl Review {
    /// Listed again when a chat that waits changed since (none waits: nothing, and no chat is
    /// read for it).
    pub(crate) fn refresh(&mut self, s: &mut Session) {
        let now = stamp(s);
        if self.stamp == Some(now) {
            return;
        }
        self.items = if waits(s) { s.review_waiting() } else { Vec::new() };
        // The chats read for the list are in now: what they're like is taken again.
        self.stamp = Some(stamp(s));
    }

    /// Chat `chat`'s proposal `call`, as listed.
    pub(crate) fn item(&self, chat: &str, call: &str) -> Option<&ReviewItem> {
        self.items.iter().find(|i| i.chat == chat && i.call == call)
    }

    /// How many changes wait for the person, an open loop's own aside (Activity's Open loops
    /// says those).
    pub(crate) fn changes(&self) -> usize {
        self.items.iter().filter(|i| i.origin != ReviewOrigin::Loop).count()
    }
}

/// Whether `item` is a loop's message (its first, starting it, too): read in full on its own
/// card, never approved from a list.
pub(crate) fn sends(item: &ReviewItem) -> bool {
    item.tool == SEND_IN_LOOP || item.tool == START_LOOP
}

/// Whether any chat may wait on the person: one that says so, or an older one that doesn't say.
fn waits(s: &Session) -> bool {
    s.ai.assistant.heads().any(|h| !h.locked && h.waits_on_you != Some(false))
}

/// What the chats that may wait are like: each one's id, when it changed and whether it waits,
/// and, read already, its turns and the calls it proposed; and how many accounts there are (a
/// move's folder is judged by its account's).
fn stamp(s: &Session) -> u64 {
    let mut h = DefaultHasher::new();
    for head in s.ai.assistant.heads().filter(|h| !h.locked && h.waits_on_you != Some(false)) {
        (&head.id, head.updated, head.waits_on_you).hash(&mut h);
        if let Some(chat) = s.ai.assistant.chat(&head.id) {
            chat.turns.len().hash(&mut h);
            for run in chat.runs.iter().filter(|r| r.state == RunState::Proposed) {
                run.call.hash(&mut h);
            }
        }
    }
    s.accounts.len().hash(&mut h);
    h.finish()
}
