//! What agents read, tool by tool ([`Session::agent_read`] dispatches to them): a folder's mail,
//! a search of it, one message, the calendar, the tasks and everything with one person, each
//! leaving out the accounts kept from agents.

use mailcraft_model::summary::{MessageKey, Summary};

use super::*;

/// How many tasks `list_tasks` gives a page.
const TASKS_PAGE: usize = 500;
/// The most of a conversation's text `read_thread` gives, in characters, when not asked; and the
/// least and most it may be asked for.
const THREAD_CHARS: usize = 40_000;
const THREAD_CHARS_LEAST: usize = 4_000;
const THREAD_CHARS_MOST: usize = 80_000;
/// The most messages of a conversation `read_thread` gives, the newest.
const THREAD_MESSAGES_MOST: usize = 50;

impl Session {
    /// A message's summary as agents read it.
    pub(crate) fn agent_summary(&self, m: &Summary) -> Value {
        let folder = self.account(&m.key.account).and_then(|a| by_path(&a.folders, &m.key.folder)).map(|f| f.display_name()).unwrap_or_default();
        json!({
            "key": m.key.to_id(),
            "account": m.key.account,
            "folder": m.key.folder,
            "folderName": folder,
            "date": m.date,
            "when": mailcraft_model::dates::full_time(m.date, &self.clock),
            "from": m.from.to_string(),
            "to": mailcraft_model::addr::format_list(&m.to),
            "cc": mailcraft_model::addr::format_list(&m.cc),
            "subject": m.subject,
            "preview": m.preview,
            "unread": !m.flags.seen,
            "flagged": m.flags.flagged,
            "attachments": m.has_attachments,
        })
    }

    /// The addresses the accounts agents read know of, lower-case: their address books', and
    /// their Inbox's and Sent Items' (senders and recipients), as far as those are on this
    /// computer. Every folder of every account would be too much to load for one look-up.
    pub(super) fn agent_known_people(&mut self) -> std::collections::HashSet<String> {
        let mut known = std::collections::HashSet::new();
        for (a, p) in &self.pim {
            if self.agent_sees(a) {
                known.extend(p.cards.iter().flat_map(|c| c.card.emails.iter().map(|e| e.value.trim().to_lowercase())));
            }
        }
        let folders: Vec<(String, String)> = self
            .accounts
            .iter()
            .filter(|a| self.agent_sees(&a.config.id))
            .flat_map(|a| {
                [mailcraft_model::FolderRole::Inbox, mailcraft_model::FolderRole::Sent]
                    .into_iter()
                    .filter_map(|role| a.folder(role).map(|f| (a.config.id.clone(), f.path.clone())))
            })
            .collect();
        for (a, f) in folders {
            for m in &self.folder_state(&a, &f).messages {
                known.extend(std::iter::once(&m.from).chain(&m.to).chain(&m.cc).map(|x| x.email.trim().to_lowercase()));
            }
        }
        known
    }

    /// The account `id` names, when agents read it; else as if there were none.
    pub(super) fn agent_account(&self, id: &str) -> Result<&crate::AccountState, String> {
        self.account(id).filter(|_| self.agent_sees(id)).ok_or_else(|| format!("no account `{id}`"))
    }

    pub(super) fn agent_messages(&mut self, args: &Value) -> Result<Value, String> {
        let account = match text(args, "account") {
            Some(a) => self.agent_account(a)?,
            None => self.accounts.iter().find(|a| self.agent_sees(&a.config.id)).ok_or("no accounts yet")?,
        };
        let id = account.config.id.clone();
        let folder = match text(args, "folder") {
            Some(f) => by_path(&account.folders, f).map(|f| f.path.clone()).ok_or_else(|| format!("no folder `{f}` in {id}"))?,
            None => account.folder(mailcraft_model::FolderRole::Inbox).map(|f| f.path.clone()).ok_or("the account has no Inbox")?,
        };
        // A cursor goes on from where the last page ended; else `offset` says.
        let limit = count(args, "limit", 50, MESSAGES_MAX);
        let offset =
            if args.get("cursor").is_some_and(|c| !c.is_null()) { page_at("list_messages", args)? } else { count(args, "offset", 0, usize::MAX) };
        let mut list: Vec<mailcraft_model::summary::SharedSummary> =
            self.folder_state(&id, &folder).messages.iter().filter(|m| !m.flags.deleted).cloned().collect();
        list.sort_by_key(|m| std::cmp::Reverse(m.date));
        let total = list.len();
        let messages: Vec<Value> = list.iter().skip(offset).take(limit).map(|m| self.agent_summary(m)).collect();
        let mut v = json!({"account": id, "folder": folder, "total": total, "messages": messages});
        let next = offset.saturating_add(limit);
        if next < total {
            v["nextCursor"] = json!(cursor_at("list_messages", next));
        }
        Ok(v)
    }

    pub(super) fn agent_message(&mut self, args: &Value) -> Result<Value, String> {
        let id = text(args, "key").ok_or("say which message (its key)")?;
        let key = MessageKey::from_id(id).ok_or_else(|| format!("`{id}` isn't a message's key"))?;
        if !self.agent_sees(&key.account) {
            return Err(format!("no message `{id}`"));
        }
        let summary = self.folder_state(&key.account, &key.folder).messages.iter().find(|m| m.key == key).cloned();
        let Some(raw) = self.body_raw(&key) else {
            let s = summary.ok_or_else(|| format!("no message `{id}`"))?;
            let mut v = self.agent_summary(&s);
            v["downloaded"] = json!(false);
            return Ok(v);
        };
        let m = mailcraft_mime::parse(&raw).ok_or("the message couldn't be read")?;
        let body = cut_text(&m.text, TEXT_MAX);
        Ok(json!({
            "key": key.to_id(),
            "downloaded": true,
            "from": m.from.to_string(),
            "to": mailcraft_model::addr::format_list(&m.to),
            "cc": mailcraft_model::addr::format_list(&m.cc),
            "date": m.date,
            "when": mailcraft_model::dates::full_time(m.date, &self.clock),
            "subject": m.subject,
            "text": body,
            "attachments": m.attachments.iter().map(|a| json!({"index": a.index, "name": a.name, "mime": a.mime, "size": a.size})).collect::<Vec<_>>(),
            "unread": summary.is_some_and(|s| !s.flags.seen),
        }))
    }

    pub(super) fn agent_events(&mut self, args: &Value) -> Result<Value, String> {
        let day = |name: &str| -> Result<Option<i64>, String> {
            text(args, name)
                .map(|d| mailcraft_model::dates::read_day(d, self.clock.style.order).ok_or_else(|| format!("{name}: `{d}` isn't a day (YYYY-MM-DD)")))
                .transpose()
        };
        let today = self.clock.local_day(self.clock.now);
        let first = day("from")?.unwrap_or(today);
        let last = day("to")?.unwrap_or_else(|| first.saturating_add(6));
        if last < first || last.saturating_sub(first) >= DAYS_MAX {
            return Err("from one day to another, a year at most".into());
        }
        let (from, to) = (self.local_midnight(first), self.local_midnight(last.saturating_add(1)));
        let mine = self.my_addresses();
        let events: Vec<Value> = self
            .agenda(from, to)
            .into_iter()
            .filter(|i| !i.task && self.agent_sees(&i.account))
            .take(1000)
            .map(|i| {
                let stored = self.pim.get(&i.account).and_then(|p| {
                    p.events
                        .iter()
                        .find(|e| e.event.uid == i.uid && e.event.recurrence_id == Some(i.occurrence))
                        .or_else(|| p.events.iter().find(|e| e.event.uid == i.uid && e.event.recurrence_id.is_none()))
                });
                let calendar = self.pim.get(&i.account).and_then(|p| p.calendars.iter().find(|c| c.id == i.calendar)).map(|c| c.name.clone());
                let mut v = json!({
                    "uid": i.uid,
                    "account": i.account,
                    "calendar": calendar.unwrap_or_else(|| i.calendar.clone()),
                    "calendarId": i.calendar,
                    "title": i.summary,
                    "location": i.location,
                    "start": i.start,
                    "end": i.end,
                    "when": mailcraft_model::dates::full_time(i.start, &self.clock),
                    "allDay": i.all_day,
                    "recurring": i.recurring,
                    "occurrence": i.occurrence,
                    "status": i.status,
                    "showAs": format!("{:?}", i.show_as),
                    "busyOnly": i.busy_only,
                });
                if let Some(e) = stored.map(|s| &s.event).filter(|_| !i.busy_only) {
                    v["organizer"] = json!(e.organizer.as_ref().map(|o| o.email.clone()));
                    v["guests"] =
                        json!(e.attendees.iter().map(|a| json!({"email": a.email, "name": a.name, "answer": a.partstat})).collect::<Vec<_>>());
                    v["yourAnswer"] =
                        json!(e.attendees.iter().find(|a| mine.iter().any(|m| m.eq_ignore_ascii_case(&a.email))).map(|a| a.partstat.clone()));
                    v["notes"] = json!(e.description.chars().take(4000).collect::<String>());
                }
                v
            })
            .collect();
        Ok(json!({"from": from, "to": to, "events": events}))
    }

    pub(super) fn agent_tasks(&self, args: &Value) -> Result<Value, String> {
        let done = args.get("done").and_then(Value::as_bool).unwrap_or(false);
        let offset = page_at("list_tasks", args)?;
        let shown: Vec<_> =
            self.tasks(text(args, "query").unwrap_or("")).into_iter().filter(|t| (done || !t.task.is_done()) && self.agent_sees(t.account)).collect();
        let next = offset.saturating_add(TASKS_PAGE);
        let tasks: Vec<Value> = shown
            .iter()
            .skip(offset)
            .take(TASKS_PAGE)
            .map(|t| {
                json!({
                    "uid": t.task.uid,
                    "account": t.account,
                    "list": t.list,
                    "title": t.task.title,
                    "due": t.task.due,
                    "done": t.task.is_done(),
                    "notes": t.task.notes.chars().take(4000).collect::<String>(),
                })
            })
            .collect();
        let mut v = json!({"tasks": tasks});
        if next < shown.len() {
            v["nextCursor"] = json!(cursor_at("list_tasks", next));
        }
        Ok(v)
    }

    /// `search_mail`: `indexed`, each account's search index read whole
    /// ([`Session::agent_read_here`]).
    pub(super) fn agent_search(&mut self, args: &Value, indexed: bool) -> Result<Value, String> {
        let query = text(args, "query").ok_or("say what to search for")?;
        let folders: Vec<(String, String)> = match (text(args, "account"), text(args, "folder")) {
            (Some(a), Some(f)) => {
                let account = self.agent_account(a)?;
                let folder = by_path(&account.folders, f).ok_or_else(|| format!("no folder `{f}` in {a}"))?;
                vec![(a.to_string(), folder.path.clone())]
            }
            (Some(a), None) => {
                let account = self.agent_account(a)?;
                account.folders.iter().filter(|f| f.selectable).map(|f| (a.to_string(), f.path.clone())).collect()
            }
            (None, Some(_)) => return Err("say the folder's account too".into()),
            (None, None) => {
                let mut all = self.scope_folders(crate::SearchScope::All);
                all.retain(|(a, _)| self.agent_sees(a));
                all
            }
        };
        let (found, index) = if indexed {
            let (found, used) = self.agent_search_indexed(query, &folders);
            (found, Some(used))
        } else {
            (self.agent_search_in(query, &folders), None)
        };
        let (limit, offset) = (count(args, "limit", 50, MESSAGES_MAX), page_at("search_mail", args)?);
        let messages: Vec<Value> = found.hits.iter().skip(offset).take(limit).map(|m| self.agent_summary(m)).collect();
        let mut v = json!({
            "query": query,
            "found": found.hits.len(),
            "messages": messages,
            "textsRead": found.texts_read,
            "textsNotRead": found.texts_left,
        });
        let next = offset.saturating_add(limit);
        if next < found.hits.len() {
            v["nextCursor"] = json!(cursor_at("search_mail", next));
        }
        if let Some(used) = index {
            v["searchIndex"] = json!({"read": true, "accountsWithout": used.without, "notIndexed": used.not_indexed});
            if let Some(note) = used.note() {
                v["note"] = json!(note);
            }
        }
        Ok(v)
    }

    pub(super) fn agent_person(&mut self, args: &Value) -> Result<Value, String> {
        let email = text(args, "email").ok_or("say whose (their address)")?;
        if !mailcraft_model::addr::is_valid_email(email) {
            return Err(format!("`{email}` isn't an address"));
        }
        let page = page_at("everything_with", args)?;
        // From the accounts agents read alone, before any limit or a message met twice is left out.
        let kept = self.agents_kept();
        let all = self.person_activity_in(email, &|a| !kept.iter().any(|k| k == a));
        let p = match text(args, "query") {
            Some(q) => self.person_searched(&all, q),
            None => all,
        };
        // Page `page` of each list, as many to a page as each gives at once; more of any, a
        // next page.
        let at = |size: usize| page.saturating_mul(size);
        let more = |len: usize, size: usize| len > at(size).saturating_add(size);
        let threads: Vec<Value> = p
            .threads
            .iter()
            .skip(at(100))
            .take(100)
            .map(|t| json!({"subject": t.subject, "latest": t.latest, "messages": t.messages.iter().take(50).map(|m| self.agent_summary(m)).collect::<Vec<_>>()}))
            .collect();
        let mut v = json!({
            "email": email,
            "messages": p.message_count(),
            "conversations": threads,
            "files": p.files.iter().skip(at(200)).take(200).map(|f| json!({
                "name": f.name, "size": f.size, "key": f.key.to_id(), "index": f.index, "date": f.date, "fromThem": f.from_them,
                // Whether read_attachment reads it.
                "readable": crate::ai_reads_file("", &f.name),
            })).collect::<Vec<_>>(),
            "links": p.links.iter().skip(at(200)).take(200).map(|l| json!({"url": l.url, "key": l.key.to_id(), "date": l.date})).collect::<Vec<_>>(),
            "meetings": p.meetings.iter().skip(at(200)).take(200).map(|m| json!({"uid": m.uid, "title": m.summary, "start": m.start, "theirs": m.theirs})).collect::<Vec<_>>(),
            "people": p.people.iter().skip(at(100)).take(100).map(|x| json!({"name": x.name, "email": x.email})).collect::<Vec<_>>(),
        });
        if more(p.threads.len(), 100)
            || more(p.files.len(), 200)
            || more(p.links.len(), 200)
            || more(p.meetings.len(), 200)
            || more(p.people.len(), 100)
        {
            v["nextCursor"] = json!(cursor_at("everything_with", page.saturating_add(1)));
        }
        Ok(v)
    }

    /// `read_thread`: the conversation message `key` is in, as the list groups it, in its own
    /// account (not Junk or Deleted Items): the newest messages while `maxChars` of their text
    /// hold them, given oldest first, each with its text.
    pub(super) fn agent_thread(&mut self, args: &Value) -> Result<Value, String> {
        let id = text(args, "key").ok_or("say which message (its key)")?;
        let key = MessageKey::from_id(id).ok_or_else(|| format!("`{id}` isn't a message's key"))?;
        if !self.agent_sees(&key.account) {
            return Err(format!("no message `{id}`"));
        }
        let room = args
            .get("maxChars")
            .and_then(Value::as_u64)
            .map_or(THREAD_CHARS, |n| usize::try_from(n).unwrap_or(THREAD_CHARS_MOST).clamp(THREAD_CHARS_LEAST, THREAD_CHARS_MOST));
        let members = self.thread_messages(&key);
        let subject = members.iter().find(|m| m.key == key).map(|m| m.subject.clone()).ok_or_else(|| format!("no message `{id}`"))?;
        let (mut given, mut used) = (Vec::new(), 0usize);
        for m in members.iter().rev().take(THREAD_MESSAGES_MOST) {
            let parsed = self.body_raw(&m.key).and_then(|raw| mailcraft_mime::parse(&raw));
            let downloaded = parsed.is_some();
            let text = parsed.map(|p| p.text).unwrap_or_default();
            let left = room.saturating_sub(used);
            // The newest is given cut to the room; an older one only whole.
            if !given.is_empty() && text.chars().count() > left {
                break;
            }
            let text = cut_text(&text, left);
            used = used.saturating_add(text.chars().count());
            let mut v = self.agent_summary(m);
            v["downloaded"] = json!(downloaded);
            v["text"] = json!(text);
            given.push(v);
        }
        given.reverse();
        Ok(json!({
            "key": key.to_id(),
            "subject": subject,
            "total": members.len(),
            "leftOut": members.len().saturating_sub(given.len()),
            "messages": given,
        }))
    }
}
