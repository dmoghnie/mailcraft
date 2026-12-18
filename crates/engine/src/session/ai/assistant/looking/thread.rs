//! `read_thread`: the conversation a message is in, read whole and in order, oldest first, as
//! plain text. The conversation is worked out as the list works one out
//! ([`mailcraft_model::thread::threads`]), over the messages of the message's account that could
//! be in it (its base subject, or a Message-ID one names): every folder but Junk and Deleted
//! Items, so the person's own replies in Sent Items are in it. What it gives is capped: the
//! newest messages while there's room, each one's text cut as a read's is.

use std::collections::HashSet;

use mailcraft_model::thread::{base_subject, threads};

use super::*;

/// The most messages of a conversation read, the newest.
const THREAD_MESSAGES_MOST: usize = 50;
/// The most of a conversation's text given, in characters, when the model doesn't say; and the
/// least and most it may ask for.
const THREAD_CHARS: usize = 40_000;
const THREAD_CHARS_LEAST: usize = 4_000;
const THREAD_CHARS_MOST: usize = 80_000;
/// The most messages of an account looked through for a conversation's.
const CANDIDATES_MOST: usize = 200_000;

/// A Message-ID as a thread names it: no angle brackets, lower-case.
fn norm_id(id: &str) -> String {
    id.trim().trim_start_matches('<').trim_end_matches('>').to_lowercase()
}

impl Session {
    /// The messages of message `key`'s conversation, oldest first: those of its account (not in
    /// Junk or Deleted Items) the list would group with it. Its account must be readable.
    pub(crate) fn thread_messages(&mut self, key: &MessageKey) -> Vec<SharedSummary> {
        let Some(target) = self.shared_of(key) else { return Vec::new() };
        let subject = base_subject(&target.subject).to_lowercase();
        let mut ids: HashSet<String> = target.references.iter().map(|r| norm_id(r)).collect();
        ids.insert(norm_id(&target.in_reply_to));
        ids.insert(norm_id(&target.message_id));
        ids.remove("");
        let folders: Vec<String> = self
            .account(&key.account)
            .map(|a| {
                a.folders.iter().filter(|f| f.selectable && !matches!(f.role, FolderRole::Junk | FolderRole::Trash)).map(|f| f.path.clone()).collect()
            })
            .unwrap_or_default();
        let related = |m: &Summary| {
            ids.contains(&norm_id(&m.message_id))
                || m.references.iter().chain([&m.in_reply_to]).any(|r| ids.contains(&norm_id(r)))
                || (!subject.is_empty() && base_subject(&m.subject).to_lowercase() == subject)
        };
        let target_id = norm_id(&target.message_id);
        let mut seen: HashSet<String> = HashSet::new();
        let mut candidates: Vec<SharedSummary> = vec![target.clone()];
        let mut looked = 0usize;
        for folder in folders {
            for m in self.folder_state(&key.account, &folder).messages.iter() {
                looked = looked.saturating_add(1);
                if looked > CANDIDATES_MOST || m.key == *key || !related(m) {
                    continue;
                }
                // The message itself in another folder, or one met in two (Gmail's labels): once.
                let id = norm_id(&m.message_id);
                if !id.is_empty() && (id == target_id || !seen.insert(id)) {
                    continue;
                }
                candidates.push(m.clone());
            }
        }
        let mut members: Vec<SharedSummary> = threads(&candidates)
            .into_iter()
            .find(|t| t.messages.contains(&0))
            .map(|t| t.messages.iter().filter_map(|&i| candidates.get(i).cloned()).collect())
            .unwrap_or_else(|| vec![target]);
        members.sort_by_key(|m| m.when());
        members
    }

    /// `read_thread`: message `id`'s conversation, read whole, oldest first, as plain text: each
    /// message's head and text (one not downloaded yet: its preview, read_message waiting for
    /// it). The newest messages while there's room.
    pub(in crate::session::ai::assistant) fn tool_read_thread(&mut self, chat: &mut Chat, profile: &AiProfile, input: &Value) -> Outcome {
        let what = || phrase!("Read a conversation");
        let Some(key) = input.get("id").and_then(Value::as_str).and_then(|n| chat.message_named(n)) else {
            return Outcome::failed(what(), "`id` must be a message's id, as the tools give it".into());
        };
        if let Some(why) = self.unreadable(&key.account, profile) {
            return Outcome::failed(what(), why);
        }
        let Some(first) = self.shared_of(&key) else {
            return Outcome::failed(what(), format!("there's no message {} (any more)", key.to_id()));
        };
        let what = phrase!("Read the conversation “{subject}”", subject = first.subject.chars().take(80).collect::<String>());
        let room = input
            .get("max_chars")
            .and_then(Value::as_u64)
            .map_or(THREAD_CHARS, |n| usize::try_from(n).unwrap_or(THREAD_CHARS_MOST).clamp(THREAD_CHARS_LEAST, THREAD_CHARS_MOST));
        let members = self.thread_messages(&key);
        chat.holds(&key.account);
        // The newest first while there's room; then put back in order.
        let (mut parts, mut data, mut ids, mut used) = (Vec::new(), Vec::new(), Vec::new(), 0usize);
        for m in members.iter().rev().take(THREAD_MESSAGES_MOST) {
            let id = m.key.to_id();
            let (text, files) = match self.message_parts(&m.key) {
                Some((text, files)) if text.is_empty() => ("(No text: it may be encrypted, or only pictures.)".to_string(), files),
                Some((text, files)) => (cut(&text, MESSAGE_CHARS), files),
                None => (format!("(Its text isn't downloaded yet: read_message reads it. It begins: {})", m.preview.trim()), Vec::new()),
            };
            let shown = if files.is_empty() { text.clone() } else { format!("{text}\n\n[Files: {}]", files.join(", ")) };
            let part = format!("<message id=\"{}\">\n{}\n\n{shown}\n</message>", message_name(&id), self.message_head(m));
            if !parts.is_empty() && used.saturating_add(part.chars().count()) > room {
                break;
            }
            used = used.saturating_add(part.chars().count());
            parts.push(cut(&part, room));
            let mut d = self.message_data(m);
            d["text"] = json!(text);
            d["files"] = json!(files);
            data.push(d);
            ids.push(id);
        }
        parts.reverse();
        data.reverse();
        let left_out = members.len().saturating_sub(parts.len());
        let older = if left_out > 0 { format!(", the {left_out} oldest left out for room") } else { String::new() };
        let result = format!("{} messages in this conversation, oldest first{older}:\n\n{}", members.len(), parts.join("\n\n"));
        let data = json!({"subject": first.subject, "messages": data, "total": members.len(), "leftOut": left_out});
        Outcome::ran(&what, ids, result, data)
    }
}
