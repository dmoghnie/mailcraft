//! New mail, as outside agents learn of it (design G, owner's decision 12): a feed of the
//! messages that came into an Inbox, naming only their keys, which an agent reads with
//! `read_message` under the access it has. It's filled with what automations are given of an
//! Inbox's new mail, so what blocked senders, ignored conversations and rules took isn't in it.
//! Who may read what is decided as it's read, not as mail arrives: an account kept from agents
//! since is left out, its earlier arrivals too.
//!
//! The feed is in memory, from the session's start: a cursor names the session it came from
//! (its epoch), so one from before MailCraft started again, or from the background agent before
//! the window took over, is answered `reset`, and what came since a time (`since`) is found in
//! the Inboxes instead.

use mailcraft_model::summary::MessageKey;

use super::*;

/// How many keys one answer gives when it isn't asked for fewer, and the most it gives.
const ARRIVALS_GIVEN: usize = 50;
/// The longest cursor read: longer is junk.
const CURSOR_LONGEST: usize = 48;

/// A cursor as given: its epoch and the last number given.
fn read_cursor(cursor: &str) -> Option<(i64, u64)> {
    if cursor.len() > CURSOR_LONGEST {
        return None;
    }
    let (epoch, seq) = cursor.split_once('.')?;
    Some((epoch.parse().ok()?, seq.parse().ok()?))
}

impl Session {
    /// `mail_arrivals`: the keys of the mail come into an Inbox after `cursor` (none: from now),
    /// oldest first, of the accounts agents read. `live`: from this session's feed; false when
    /// MailCraft is closed (`mailcraft-cli mcp` reading the data folder), where only `since` finds
    /// any. `reset`: the cursor wasn't this feed's, or arrivals after it were let go of, so some
    /// may be missing: with `since` (Unix seconds), what the Inboxes hold that came after it is
    /// given instead.
    pub(super) fn agent_arrivals(&mut self, args: &Value, live: bool) -> Result<Value, String> {
        let limit = count(args, "limit", ARRIVALS_GIVEN, ARRIVALS_GIVEN).max(1);
        let since = match args.get("since") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_i64().ok_or("since: Unix seconds (a whole number)")?),
        };
        let cursor = match args.get("cursor") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let text = v.as_str().ok_or("cursor: as mail_arrivals gave it (a string)")?;
                Some(read_cursor(text).ok_or("cursor: not one mail_arrivals gave")?)
            }
        };
        let feed = &self.arrivals;
        let after = match cursor {
            Some((epoch, seq)) if live && epoch == feed.epoch => {
                if seq >= feed.next {
                    return Err("cursor: not one mail_arrivals gave".into());
                }
                Some(seq)
            }
            _ => None,
        };
        // Arrivals after the cursor were let go of, or it's another session's: some may be missing.
        let lost = after.is_some_and(|seq| feed.ring.front().is_some_and(|(first, _)| *first > seq.saturating_add(1)));
        let reset = (cursor.is_some() && after.is_none()) || lost;
        let mut v = json!({"keys": [], "reset": reset, "live": live, "more": false});
        if live {
            v["cursor"] = json!(feed.head());
        } else {
            v["note"] = json!(
                "MailCraft isn't running: new mail is told of only while it (or its background agent) runs. `since` finds what the Inboxes hold that came after a time."
            );
        }
        if let Some(since) = since.filter(|_| after.is_none() || lost) {
            // A fresh start, or a cursor that can't be followed: what came since the time asked.
            let (keys, more) = self.inbox_arrivals_since(since, limit);
            v["keys"] = json!(keys);
            v["more"] = json!(more);
        } else if let Some(seq) = after {
            let feed = &self.arrivals;
            let mut fresh = feed.ring.iter().filter(|(n, _)| *n > seq).filter(|(_, k)| self.agent_sees(&k.account));
            let given: Vec<(u64, String)> = fresh.by_ref().take(limit).map(|(n, k)| (*n, k.to_id())).collect();
            // More past the limit: the cursor stops at the last key given.
            if fresh.next().is_some()
                && let Some((n, _)) = given.last()
            {
                v["cursor"] = json!(format!("{}.{n}", feed.epoch));
                v["more"] = json!(true);
            }
            v["keys"] = json!(given.into_iter().map(|(_, k)| k).collect::<Vec<_>>());
        }
        Ok(v)
    }

    /// The keys of what the Inboxes agents read hold that came after `since` (Unix seconds),
    /// oldest first: the newest `limit`, and whether there were more.
    fn inbox_arrivals_since(&mut self, since: i64, limit: usize) -> (Vec<String>, bool) {
        let inboxes: Vec<(String, String)> = self
            .accounts
            .iter()
            .filter(|a| self.agent_sees(&a.config.id))
            .filter_map(|a| a.folder(mailcraft_model::FolderRole::Inbox).map(|f| (a.config.id.clone(), f.path.clone())))
            .collect();
        let mut found: Vec<(i64, MessageKey)> = Vec::new();
        for (account, folder) in inboxes {
            let st = self.folder_state(&account, &folder);
            found.extend(st.messages.iter().filter(|m| !m.flags.deleted && m.when() > since).map(|m| (m.when(), m.key.clone())));
        }
        found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.uid.cmp(&b.1.uid)));
        let cut = found.len() > limit;
        let skip = found.len().saturating_sub(limit);
        (found.into_iter().skip(skip).map(|(_, k)| k.to_id()).collect(), cut)
    }
}
