//! Bringing a folder's cache up to date from Microsoft Graph: what Graph says, for the sync the
//! Exchange transports share (`exchange::window`).

use std::collections::HashSet;

use super::*;
use crate::exchange::window::{self, Window};

/// Bring one folder's cache up to date.
pub fn sync_folder(c: &Client, st: &mut State, store: &Store, account: &str, folder: &str, opts: &SyncOptions) -> Result<SyncReport> {
    sync_folder_as(c, st, store, account, folder, opts, store.removals(account))
}

/// [`sync_folder`] for a worker that started when its account had been removed `seen` times: a
/// removal since, while the sync talks to the server, has it write nothing of the account again.
pub fn sync_folder_as(c: &Client, st: &mut State, store: &Store, account: &str, folder: &str, opts: &SyncOptions, seen: u64) -> Result<SyncReport> {
    // A shared mailbox's folder: read in that mailbox.
    match st.mailbox(folder).map(str::to_string) {
        Ok(id) => c.in_folder(&id, || window::sync_folder_as(c, st, store, account, folder, opts, seen)),
        Err(_) => window::sync_folder_as(c, st, store, account, folder, opts, seen),
    }
}

impl Window for Client {
    type Item = Value;

    fn newest_in(&self, id: &str, window: usize) -> Result<(Vec<(String, Flags)>, (u32, u32), Vec<Value>)> {
        let (listed, counts) = self.newest(id, window)?;
        let newest = listed.iter().filter_map(|m| Some((m.get("id")?.as_str()?.to_string(), flags(m)))).collect();
        Ok((newest, counts, listed))
    }

    fn still_in_folder(&self, id: &str, ids: &[String]) -> Result<Vec<(String, Flags)>> {
        self.still_in(id, ids)
    }

    /// Graph says whether it's read, flagged (and done) or a draft, and a flag's day and reminder;
    /// it has no answered flag or categories here, which stay as they are.
    fn merged(&self, kept: &Flags, server: &Flags) -> Flags {
        let mut next = Flags {
            seen: server.seen,
            flagged: server.flagged,
            draft: server.draft,
            follow_up_due: server.follow_up_due,
            reminder: server.reminder,
            ..kept.clone()
        };
        next.set_keyword(mailcraft_model::FOLLOW_UP_COMPLETE, server.follow_up_complete());
        next
    }

    /// A small gap: per-message GETs with internet headers. A big one: the listing's entries.
    fn headers_of(&self, missing: &[String], listed: Vec<Value>) -> Result<Vec<Value>> {
        if missing.len() <= FEW {
            return self.headers(missing);
        }
        let wanted: HashSet<&str> = missing.iter().map(String::as_str).collect();
        Ok(listed.into_iter().filter(|m| m["id"].as_str().is_some_and(|i| wanted.contains(i))).collect())
    }

    fn id_of(item: &Value) -> Option<&str> {
        item.get("id").and_then(Value::as_str)
    }

    fn summary(item: &Value, key: MessageKey, headers: &[String]) -> Summary {
        message_summary(item, key, headers)
    }

    /// Graph lists no sizes: mail with attachments waits until it's opened.
    fn ahead(&self, m: &Summary, _opts: &SyncOptions) -> bool {
        !m.has_attachments
    }

    fn source(&self, id: &str, opts: &SyncOptions) -> Result<Option<Vec<u8>>> {
        let raw = self.download(id)?;
        Ok((raw.len() <= usize::try_from(opts.prefetch_max_bytes).unwrap_or(usize::MAX)).then_some(raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gap 24: an entry from a message's own headers (a few new ones, asked one by one) knows
    /// the headers rules name, there or not; one from a listing (`LIST_FIELDS`, no headers)
    /// knows none of them, though its header block is made from its other fields.
    #[test]
    fn only_a_messages_own_headers_are_read_for_rules() {
        let names = ["x-mailer".to_string(), "x-spam".to_string()];
        let own = serde_json::json!({"id": "m1", "subject": "Hi", "internetMessageHeaders": [
            {"name": "Subject", "value": "Hi"}, {"name": "X-Mailer", "value": "Acme"}]});
        let s = <Client as Window>::summary(&own, MessageKey::default(), &names);
        assert_eq!(s.headers, [("x-mailer".to_string(), "Acme".to_string())]);
        assert!(s.header_read("X-Spam") && s.header_read("x-mailer"), "{:?}", s.headers_read);
        let listed = serde_json::json!({"id": "m2", "subject": "Hi", "from": {"emailAddress": {"address": "a@example.com"}}});
        let s = <Client as Window>::summary(&listed, MessageKey::default(), &names);
        assert!(s.headers.is_empty() && !s.header_read("x-mailer") && !s.header_read("x-spam"), "{:?}", s.headers_read);
    }
}
