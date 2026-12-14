//! A conversation a deal links to follows its message. A link names a message by its key, which
//! names its folder: a message moved to another folder (here, by a rule, on the phone, in
//! webmail) has a new key, and the old one opens nothing. The link keeps the message's
//! Message-ID, learnt while its key still finds it; once its folder no longer holds it, the
//! account's other folders are looked through for that Message-ID, and the link is changed to
//! where it is now. Only a message found nowhere in its account is said to be gone.

use mailcraft_model::{MessageKey, Summary};

use crate::Session;
use crate::hub::{HubWrite, Link, LinkKind, message_id_ok};

/// The most links followed at once, and folders of an account looked through.
const LINKS_FOLLOWED: usize = 512;
const FOLDERS_LOOKED: usize = 500;

/// Where a deal's message is, as far as the folders read here say.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// Where its key says, with its Message-ID.
    There(String),
    /// Moved: its key now.
    Moved(MessageKey),
    /// Its folder no longer holds it, and no folder of its account has it.
    Gone,
    /// Not known yet: its folder, or another of its account, hasn't been read, or holds only its
    /// newest mail and not as far back as this message.
    Unknown,
}

/// A message as a link may name it: not one marked deleted, which is on its way out.
fn kept(m: &Summary) -> bool {
    !m.flags.deleted
}

impl Session {
    /// Each open deal's conversations followed to where their messages are: a message moved to
    /// another folder of its account is found by its Message-ID and its link changed to it; a
    /// link that doesn't know its message's Message-ID yet learns it; one whose message is
    /// nowhere in its account is said to be gone ([`crate::hub::Hub::gone`]). Changed links go to the
    /// store with the next batch, as the person's own. The changes made.
    pub fn follow_deal_links(&mut self) -> usize {
        if !self.hub.available() || !self.hub.loaded() {
            return 0;
        }
        self.hub.followed_at = Some(self.clock.now);
        let links: Vec<(String, Link)> = self
            .hub
            .deals()
            .iter()
            .filter(|d| d.stage.open())
            .flat_map(|d| d.linked(LinkKind::Message).map(|l| (d.uid.clone(), l.clone())))
            .take(LINKS_FOLLOWED)
            .collect();
        let (mut writes, mut gone) = (Vec::new(), Vec::new());
        for (deal, link) in links {
            let Some(key) = MessageKey::from_id(&link.item) else { continue };
            match self.message_place(&key, link.message_id.as_deref()) {
                Place::There(id) if link.message_id.is_none() && message_id_ok(&id) => {
                    writes.push(HubWrite::Follow { deal, from: link.item.clone(), to: link.item, message_id: id });
                }
                Place::There(_) | Place::Unknown => {}
                Place::Moved(to) => {
                    let message_id = link.message_id.unwrap_or_default();
                    writes.push(HubWrite::Follow { deal, from: link.item, to: to.to_id(), message_id });
                }
                Place::Gone => gone.push(link.item),
            }
        }
        self.hub.set_gone(gone);
        let mut made = 0;
        for write in writes {
            match self.hub.write(write) {
                Ok(()) => made += 1,
                Err(why) => log::warn!("a deal's conversation couldn't be followed: {why}"),
            }
        }
        made
    }

    /// When the deals' conversations were last followed, if they were.
    pub fn deal_links_followed_at(&self) -> Option<i64> {
        self.hub.followed_at
    }

    /// Where the message `key` named is, found again by `message_id` once its folder no longer
    /// holds it.
    fn message_place(&mut self, key: &MessageKey, message_id: Option<&str>) -> Place {
        if let Some(m) = self.known_summary(key).filter(|m| kept(m)) {
            return Place::There(m.message_id.trim().to_string());
        }
        // A JMAP, Graph or EWS account's next number is its list's highest + 1, not a server's
        // UIDNEXT: the newest message moved out leaves it at its own number or below, so it says
        // nothing of whether this message could still be there.
        let listed_next = self.account(&key.account).is_some_and(|a| a.config.is_api());
        let state = self.folder_state(&key.account, &key.folder);
        if let Some(m) = state.messages.iter().find(|m| m.key == *key && kept(m)) {
            return Place::There(m.message_id.trim().to_string());
        }
        // Its folder was read, under another UIDVALIDITY or as far back as this message (all of
        // it, or its newest mail back to here): it isn't there under this key. Else it may only be
        // older than the newest mail kept of it.
        let whole = state.window == 0 || state.messages.len() < state.window;
        let reaches = whole || state.messages.iter().any(|m| m.key.uid <= key.uid);
        let numbered = listed_next || key.uid < state.uid_next;
        let not_there = state.validity != 0 && (state.validity != key.validity || (numbered && reaches));
        if !not_there {
            return Place::Unknown;
        }
        let Some(id) = message_id.map(str::trim).filter(|id| message_id_ok(id)) else { return Place::Gone };
        let folders: Vec<String> = self
            .account(&key.account)
            .map(|a| a.folders.iter().filter(|f| f.selectable && f.mailbox.is_none()).map(|f| f.path.clone()).take(FOLDERS_LOOKED).collect())
            .unwrap_or_default();
        let mut all_read = true;
        for folder in folders {
            let state = self.folder_state(&key.account, &folder);
            all_read &= state.validity != 0;
            if let Some(m) = state.messages.iter().find(|m| kept(m) && m.key != *key && m.message_id.trim() == id) {
                return Place::Moved(m.key.clone());
            }
        }
        if all_read { Place::Gone } else { Place::Unknown }
    }
}
