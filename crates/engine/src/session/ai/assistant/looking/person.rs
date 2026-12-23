//! `everything_with`: everything exchanged with one person, as MailCraft's MCP server's
//! `everything_with` gives it to outside agents (the same gathering,
//! [`Session::person_activity_in`], narrowed by [`Session::person_searched`]): the
//! conversations with them, the files and links in that mail, the meetings with them, and the
//! others on that mail. From the accounts whose mail may go to the chat's model alone, as
//! plain text, capped. The documents in the folders granted that name their address come after,
//! where the chat's model may be given documents.

use super::*;

/// The most of each part given: conversations, each one's newest messages, files, links,
/// meetings and people.
const CONVERSATIONS_MOST: usize = 20;
const PER_CONVERSATION: usize = 5;
const FILES_MOST: usize = 20;
const LINKS_MOST: usize = 20;
const MEETINGS_MOST: usize = 20;
const PEOPLE_MOST: usize = 15;
const DOCUMENTS_MOST: usize = 10;
/// The longest query and address taken, in characters, and the most of what it gives.
const QUERY_MOST: usize = 200;
const ADDRESS_MOST: usize = 320;
const RESULT_CHARS: usize = 24_000;

impl Session {
    /// `everything_with`: the person at `email`, and everything exchanged with them that the
    /// chat's model may read, narrowed by `query` when given. Each message listed is in the chat
    /// then, with its account.
    pub(in crate::session::ai::assistant) fn tool_everything_with(&mut self, chat: &mut Chat, profile: &AiProfile, input: &Value) -> Outcome {
        let email = input.get("email").and_then(Value::as_str).map(str::trim).unwrap_or_default();
        if email.chars().count() > ADDRESS_MOST || !mailcraft_model::addr::is_valid_email(email) {
            return Outcome::failed(phrase!("Everything with someone"), "`email` must be their address, as zoe@studio.example".into());
        }
        let what = phrase!("Everything with {email}", email = email.to_string());
        let query = input.get("query").and_then(Value::as_str).map(str::trim).filter(|q| !q.is_empty());
        if query.is_some_and(|q| q.chars().count() > QUERY_MOST) {
            return Outcome::failed(&what, format!("`query` is at most {QUERY_MOST} characters"));
        }
        let readable: Vec<String> = self.readable_accounts(profile).iter().map(|a| a.config.id.clone()).collect();
        if readable.is_empty() {
            return Outcome::failed(&what, "no account's mail may go to this model".into());
        }
        let all = self.person_activity_in(email, &|a| readable.iter().any(|r| r == a));
        let p = match query {
            Some(q) => self.person_searched(&all, q),
            None => all,
        };
        let mut ids: Vec<String> = Vec::new();
        let mut out = vec![format!(
            "Everything with {} <{}>{}: {} messages in {} conversations.",
            p.name,
            p.email,
            query.map(|q| format!(", narrowed to “{q}”")).unwrap_or_default(),
            p.message_count(),
            p.threads.len()
        )];
        let mut conversations = Vec::new();
        for t in p.threads.iter().take(CONVERSATIONS_MOST) {
            let more = t.messages.len().saturating_sub(PER_CONVERSATION);
            let more = if more > 0 { format!(" ({more} older not listed: read_thread reads it whole)") } else { String::new() };
            out.push(format!("\nConversation “{}”, {} messages{more}:", t.subject, t.messages.len()));
            let mut listed = Vec::new();
            for m in t.messages.iter().take(PER_CONVERSATION) {
                chat.holds(&m.key.account);
                ids.push(m.key.to_id());
                out.push(format!("- {}", self.message_row(m)));
                listed.push(self.message_data(m));
            }
            conversations.push(json!({"subject": t.subject, "latest": t.latest, "count": t.messages.len(), "messages": listed}));
        }
        let when = |at: i64| mailcraft_model::dates::full_time(at, &self.clock);
        let mut files = Vec::new();
        if !p.files.is_empty() {
            out.push("\nFiles:".into());
        }
        for f in p.files.iter().take(FILES_MOST) {
            chat.holds(&f.key.account);
            let id = f.key.to_id();
            let by = if f.from_them { "from them" } else { "not from them" };
            out.push(format!("- {} ({} KB, {by}, {}) in [{}]", f.name, f.size.div_ceil(1024), when(f.date), message_name(&id)));
            files.push(json!({"name": f.name, "size": f.size, "message": message_name(&id), "date": f.date, "fromThem": f.from_them}));
            ids.push(id);
        }
        let mut links = Vec::new();
        if !p.links.is_empty() {
            out.push("\nLinks:".into());
        }
        for l in p.links.iter().take(LINKS_MOST) {
            chat.holds(&l.key.account);
            let id = l.key.to_id();
            out.push(format!("- {} in [{}]", l.url, message_name(&id)));
            links.push(json!({"url": l.url, "message": message_name(&id), "date": l.date}));
            ids.push(id);
        }
        let mut meetings = Vec::new();
        if !p.meetings.is_empty() {
            out.push("\nMeetings:".into());
        }
        for m in p.meetings.iter().take(MEETINGS_MOST) {
            chat.holds(&m.account);
            let theirs = if m.theirs { " (they organise it)" } else { "" };
            out.push(format!("- {}, {}{theirs}", m.summary, when(m.start)));
            meetings.push(json!({"title": m.summary, "start": m.start, "end": m.end, "allDay": m.all_day, "theirs": m.theirs}));
        }
        if !p.people.is_empty() {
            out.push("\nOthers on that mail:".into());
        }
        let people: Vec<Value> = p.people.iter().take(PEOPLE_MOST).map(|x| json!({"name": x.name, "email": x.email, "count": x.count})).collect();
        out.extend(p.people.iter().take(PEOPLE_MOST).map(|x| format!("- {} <{}>, on {} messages", x.name, x.email, x.count)));
        if p.cut_short {
            out.push("\nThere's more mail with them than is gathered: the oldest is left out.".into());
        }
        // The documents in the folders granted that name their address (`tools/documents/found.rs`).
        let documents = self.documents_naming(chat, profile, &p.email, query, DOCUMENTS_MOST);
        out.extend(documents.section("Documents naming their address"));
        let data = json!({
            "email": p.email, "name": p.name, "messages": p.message_count(), "conversations": conversations,
            "files": files, "links": links, "meetings": meetings, "people": people, "documents": documents.data,
        });
        let mut seen = HashSet::new();
        ids.retain(|i| seen.insert(i.clone()));
        Outcome::Ran { what, messages: ids, found: documents.found, result: cut(&out.join("\n"), RESULT_CHARS), data }
    }
}
