//! The assistant's tools that read: run at once, as the model calls them, changing nothing.
//! Each reads only mail of an account allowed to go to the chat's model; reading it puts that
//! account's mail in the chat. Finding never touches the window's list or search. A search and
//! a grep also give the documents in the folders the person granted, beside the mail, where
//! the chat's model may be given them (`tools/documents/found.rs`).

use std::collections::HashSet;

use mailcraft_model::{EmailAddress, Flag, FolderRole, Job, MessageKey, Summary};
use regex::RegexBuilder;
use serde_json::{Value, json};

use super::super::meaning::{NEAREST_MOST, NearestFound, QueryVector, fused};
use super::context::{MESSAGE_CHARS, cut};
use super::links::message_name;
use super::tools::Outcome;
use super::*;
use crate::session::{AccountState, GrepHit, Grepped};
use crate::{CmdError, Session};

/// The most messages a search gives at once, and when the model doesn't say.
const FOUND_MOST: usize = 50;
const FOUND_AT_FIRST: usize = 20;
/// The most of a message's text a read gives, in characters.
const READ_CHARS_MOST: usize = 40_000;
/// The most folders listed for an account.
const FOLDERS_MOST: usize = 300;
/// The longest preview shown for a message found, in characters.
const PREVIEW_CHARS: usize = 160;
/// The most text one grep reads, in bytes: then it says where the next goes on from.
const GREP_BYTES: usize = 64 << 20;
/// The most a grep's pattern may take, compiled; and of why it can't be read, in characters.
const PATTERN_SIZE: usize = 1 << 20;
const PATTERN_ERROR_CHARS: usize = 300;
/// The furthest a search's cursor goes on to, in messages: past it, a narrower search finds more.
const CURSOR_MOST: usize = 1_000;

pub(super) mod fence;
mod person;
mod thread;

impl Session {
    /// A message's summary by its key: in the list shown, or in its folder's.
    pub(crate) fn shared_of(&mut self, key: &MessageKey) -> Option<SharedSummary> {
        if let Some(m) = self.index_of(key).and_then(|i| self.list.get(i)) {
            return Some(m.clone());
        }
        self.folder_state(&key.account, &key.folder).messages.iter().find(|m| &m.key == key).cloned()
    }

    /// A message's text as it reads, and its files (those with a name), when its source is kept
    /// here.
    fn message_files(&self, key: &MessageKey) -> Option<(String, Vec<mailcraft_mime::AttachmentInfo>)> {
        let raw = self.body_raw(key)?;
        let p = mailcraft_mime::parse(&raw)?;
        let files = p.attachments.into_iter().filter(|a| !a.name.is_empty()).collect();
        Some((p.text.trim().to_string(), files))
    }

    /// A message's text as it reads, and its files' names, when its source is kept here.
    fn message_parts(&self, key: &MessageKey) -> Option<(String, Vec<String>)> {
        let (text, files) = self.message_files(key)?;
        Some((text, files.into_iter().map(|a| a.name).collect()))
    }

    /// A message's text as it reads, its files named after it, when its source is kept here.
    pub(crate) fn message_text(&self, key: &MessageKey) -> Option<String> {
        let (text, files) = self.message_parts(key)?;
        let files = if files.is_empty() { String::new() } else { format!("\n\n[Files: {}]", files.join(", ")) };
        Some(format!("{text}{files}"))
    }

    /// Who wrote a message to whom, when, about what, and where it is.
    pub(crate) fn message_head(&self, m: &Summary) -> String {
        let list = |l: &[mailcraft_model::EmailAddress]| l.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        let mut head = format!("From: {}\nTo: {}", m.from, list(&m.to));
        if !m.cc.is_empty() {
            head.push_str(&format!("\nCc: {}", list(&m.cc)));
        }
        head.push_str(&format!(
            "\nDate: {}\nSubject: {}\nFolder: {}",
            mailcraft_model::dates::full_time(m.date, &self.clock),
            m.subject,
            self.folder_name(&m.key.account, &m.key.folder)
        ));
        head
    }

    pub(super) fn folder_name(&self, account: &str, folder: &str) -> String {
        self.folder(account, folder).map_or_else(|| folder.to_string(), |f| f.display_name())
    }

    /// A message found, in a line: its name first, as the tools take it.
    fn message_row(&self, m: &Summary) -> String {
        let to: Vec<String> = m.to.iter().take(3).map(ToString::to_string).collect();
        let more = if m.to.len() > 3 { format!(" and {} more", m.to.len() - 3) } else { String::new() };
        let mut marks = Vec::new();
        if !m.flags.seen {
            marks.push("unread".to_string());
        }
        if Flag::Flagged.get(&m.flags) {
            marks.push("flagged".into());
        }
        if m.has_attachments {
            marks.push("files".into());
        }
        marks.extend(self.prefs.categories.iter().filter(|c| m.flags.has(&c.keyword)).map(|c| format!("category {}", c.name)));
        let marks = if marks.is_empty() { String::new() } else { format!(" | {}", marks.join(", ")) };
        let preview: String = m.preview.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(PREVIEW_CHARS).collect();
        format!(
            "[{}] {} | From: {} | To: {}{more} | Subject: {} | {}{marks} | {preview}",
            message_name(&m.key.to_id()),
            mailcraft_model::dates::full_time(m.date, &self.clock),
            m.from,
            to.join(", "),
            m.subject,
            self.folder_name(&m.key.account, &m.key.folder)
        )
    }

    /// A message found, as a script has it: what its row says, each part apart.
    fn message_data(&self, m: &Summary) -> Value {
        let marks = self.prefs.categories.iter().filter(|c| m.flags.has(&c.keyword)).map(|c| c.name.as_str());
        json!({
            "id": message_name(&m.key.to_id()),
            "account": m.key.account,
            "folder": self.folder_name(&m.key.account, &m.key.folder),
            "date": m.date,
            "when": mailcraft_model::dates::full_time(m.date, &self.clock),
            "from": address(&m.from),
            "to": m.to.iter().map(address).collect::<Vec<_>>(),
            "cc": m.cc.iter().map(address).collect::<Vec<_>>(),
            "subject": m.subject,
            "unread": !m.flags.seen,
            "flagged": Flag::Flagged.get(&m.flags),
            "answered": m.flags.answered,
            "bulk": m.bulk,
            "files": m.has_attachments,
            "categories": marks.collect::<Vec<_>>(),
            "preview": m.preview.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(PREVIEW_CHARS).collect::<String>(),
        })
    }

    /// The accounts whose mail may go to `profile`.
    pub(super) fn readable_accounts(&self, profile: &AiProfile) -> Vec<&AccountState> {
        self.accounts.iter().filter(|a| self.prefs.ai.allows(profile, Some(&a.config.id))).collect()
    }

    /// Why mail of `account` can't be read for `profile`, when it can't.
    pub(super) fn unreadable(&self, account: &str, profile: &AiProfile) -> Option<String> {
        if self.account(account).is_none() {
            return Some(format!("there's no account {account}"));
        }
        // Its agent doesn't read it (`kept/agents/applying.rs`): said of the agent, whose say it is.
        if let Some(b) = profile.blueprint.as_ref().filter(|b| b.accounts.as_ref().is_some_and(|ids| !ids.contains(account))) {
            return Some(format!(
                "the agent {} may not read account {account}: the person ticks the accounts it reads in its settings (the Agents board)",
                b.agent
            ));
        }
        (!self.prefs.ai.allows(profile, Some(account)))
            .then(|| format!("account {account}'s mail may not go to {}: the person decides that in AI settings", profile.name))
    }

    /// `list_folders`: the accounts it may read, and their folders (each account listed is in the
    /// chat then: its name, address and folders).
    pub(super) fn tool_list_folders(&mut self, chat: &mut Chat, profile: &AiProfile, input: &Value) -> Outcome {
        let only = input.get("account").and_then(Value::as_str).filter(|a| !a.is_empty());
        if let Some(why) = only.and_then(|a| self.unreadable(a, profile)) {
            return Outcome::failed(phrase!("List folders"), why);
        }
        let mut out = Vec::new();
        let mut data = Vec::new();
        for a in self.readable_accounts(profile).into_iter().filter(|a| only.is_none_or(|o| o == a.config.id)) {
            chat.holds(&a.config.id);
            out.push(format!("Account {} ({} <{}>):", a.config.id, a.config.name, a.config.email));
            let mut folders = Vec::new();
            for f in a.folders.iter().filter(|f| f.selectable).take(FOLDERS_MOST) {
                let role = if f.role == FolderRole::Other { String::new() } else { format!(" [{}]", f.role.code()) };
                out.push(format!("- {}{role}: {}, {} messages, {} unread", f.path, f.display_name(), f.total, f.unread));
                let role = (f.role != FolderRole::Other).then(|| f.role.code());
                folders.push(json!({"path": f.path, "name": f.display_name(), "role": role, "messages": f.total, "unread": f.unread}));
            }
            data.push(json!({"account": a.config.id, "name": a.config.name, "email": a.config.email, "folders": folders}));
        }
        if out.is_empty() {
            out.push("No account's mail may go to this model.".into());
        }
        Outcome::ran(phrase!("List folders"), Vec::new(), out.join("\n"), Value::Array(data))
    }

    /// The folders a search or listing looks in: an account's (one of them, by its path, role or
    /// name), or every account's the model may read.
    fn folders_for(&self, profile: &AiProfile, account: Option<&str>, folder: Option<&str>) -> Result<Vec<(String, String)>, String> {
        let accounts: Vec<&AccountState> = match account {
            Some(a) => match self.unreadable(a, profile) {
                Some(why) => return Err(why),
                None => self.account(a).into_iter().collect(),
            },
            None => self.readable_accounts(profile),
        };
        let mut out = Vec::new();
        for a in accounts {
            let picked = a.folders.iter().filter(|f| f.selectable).filter(|f| {
                folder.is_none_or(|w| {
                    f.path == w
                        || f.display_name().eq_ignore_ascii_case(w)
                        || FolderRole::from_code(w).is_some_and(|r| r != FolderRole::Other && r == f.role)
                })
            });
            out.extend(picked.map(|f| (a.config.id.clone(), f.path.clone())));
        }
        if out.is_empty() {
            return Err(match folder {
                Some(f) => format!("no folder `{f}`: list_folders names them"),
                None => "no account's mail may go to this model".into(),
            });
        }
        Ok(out)
    }

    /// `find_messages`: a search (as the search box takes it), or the newest messages. What it
    /// finds is in the chat then, as a message read is: who wrote it, about what, its start.
    /// Where search by meaning is on, the best of what its words and its meaning find, as one
    /// list ([`super::super::meaning`]): the call waits for its question's vector, then for the
    /// messages likest it.
    pub(super) fn tool_find_messages(&mut self, chat: &mut Chat, profile: &AiProfile, input: &Value) -> Outcome {
        let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let query = s("query").unwrap_or_default();
        let what = if query.is_empty() {
            phrase!("List the newest messages")
        } else {
            phrase!("Find “{query}”", query = query.chars().take(80).collect::<String>())
        };
        let most =
            input.get("limit").and_then(Value::as_u64).map_or(FOUND_AT_FIRST, |n| usize::try_from(n).unwrap_or(FOUND_MOST).clamp(1, FOUND_MOST));
        let skip = match cursor_of(input) {
            Ok(n) => n,
            Err(why) => return Outcome::failed(&what, why),
        };
        let folders = match self.folders_for(profile, s("account"), s("folder")) {
            Ok(f) => f,
            Err(why) => return Outcome::failed(&what, why),
        };
        // The messages up to the end of this page, those before it left out after.
        let upto = skip.saturating_add(most);
        let mut accounts: Vec<String> = folders.iter().map(|(a, _)| a.clone()).collect();
        accounts.dedup();
        let (vector, mut failed) = match (query.is_empty(), self.meaning_query(query, &accounts, &chat.accounts)) {
            (true, _) | (false, QueryVector::Off) => (None, None),
            (false, QueryVector::Asked(id)) => return Outcome::Meaning { what, id },
            (false, QueryVector::Ready(v)) => (Some(v), None),
            (false, QueryVector::Failed(why)) => (None, Some(why)),
        };
        // Its vector came: the likest messages, asked of the network layer (a second wait).
        let meaning = match vector.map(|v| self.meaning_nearest(&v, &folders)) {
            None => None,
            Some(NearestFound::Asked(id)) => return Outcome::Meaning { what, id },
            Some(NearestFound::Ready(m)) => Some(m),
            Some(NearestFound::Failed(why)) => {
                failed = Some(why);
                None
            }
        };
        // By meaning, what only it found: the model is told which.
        let mut by_meaning: HashSet<MessageKey> = HashSet::new();
        let hybrid = meaning.is_some();
        // How far a cursor goes on: by words and meaning together, as far as the two are ranked
        // (the best of each alone); else to the last found.
        let mut ranked_most: Option<usize> = None;
        let found = if query.is_empty() {
            let mut all: Vec<SharedSummary> = Vec::new();
            for (a, f) in &folders {
                all.extend(self.folder_state(a, f).messages.iter().cloned());
            }
            all.sort_by_key(|m| std::cmp::Reverse(m.date));
            let total = all.len();
            all.truncate(upto);
            crate::session::FoundAside { found: all, total, unchecked: 0, ranked: false }
        } else if let Some(meaning) = meaning {
            let words = self.rank_aside(query, &folders, NEAREST_MOST);
            let worded: HashSet<&MessageKey> = words.found.iter().map(|m| &m.key).collect();
            let mut best = fused(&words.found, &meaning);
            ranked_most = Some(best.len());
            best.truncate(upto);
            by_meaning = best.iter().filter(|m| !worded.contains(&m.key)).map(|m| m.key.clone()).collect();
            crate::session::FoundAside { found: best, total: words.total, unchecked: words.unchecked, ranked: true }
        } else {
            self.rank_aside(query, &folders, upto)
        };
        let found = crate::session::FoundAside { found: found.found.into_iter().skip(skip).collect(), ..found };
        for m in &found.found {
            chat.holds(&m.key.account);
        }
        let ids: Vec<String> = found.found.iter().map(|m| m.key.to_id()).collect();
        let messages: Vec<Value> = found
            .found
            .iter()
            .map(|m| {
                let mut d = self.message_data(m);
                if by_meaning.contains(&m.key) {
                    d["byMeaning"] = json!(true);
                }
                d
            })
            .collect();
        let shown = found.found.len();
        let pageable = ranked_most.unwrap_or(found.total);
        let next = next_cursor(skip, shown, pageable);
        // Found, but past where a cursor goes on to: a narrower search finds them.
        let beyond = next.is_none() && skip.saturating_add(shown) < found.total;
        let data = json!({"messages": messages, "total": found.total, "unchecked": found.unchecked, "nextCursor": next});
        let mut out: Vec<String> = found
            .found
            .iter()
            .map(|m| if by_meaning.contains(&m.key) { format!("{} [by meaning]", self.message_row(m)) } else { self.message_row(m) })
            .collect();
        // Past a cursor, which of them these are: the 21st to the 40th.
        let page = shown;
        let shown = if skip > 0 { format!("{} to {}", skip.saturating_add(1), skip.saturating_add(page)) } else { page.to_string() };
        out.push(match (found.total, by_meaning.len()) {
            (0, 0) => "Nothing found.".to_string(),
            (n, _) if page == 0 && !beyond => format!("Nothing more: the {n} found were given before."),
            (n, _) if page == 0 => format!("Nothing more here: of the {n} found, the rest are past where a cursor goes on to."),
            (n, 0) if skip == 0 && n <= page => format!("{n} found."),
            (n, 0) if hybrid => format!("{n} found in all; these are the {shown} best, by their words and meaning."),
            (n, 0) if found.ranked => format!("{n} found in all, with some of the words; these are the {shown} best."),
            (n, 0) => format!("{n} found in all; these are the newest {shown}."),
            (n, m) => format!(
                "{n} found by their words, and {m} more, marked [by meaning], that are about it in other words: these are the {shown} best, by their words and meaning."
            ),
        });
        if let Some(why) = failed {
            out.push(format!("Search by meaning failed ({why}): these were found by their words alone."));
        }
        if found.unchecked > 0 {
            out.push(format!("{} more may match: their text isn't downloaded or indexed yet.", found.unchecked));
        }
        if let Some(next) = next {
            out.push(format!("For the next {most}, call it again as it is with cursor \"{next}\"."));
        } else if beyond {
            out.push("To find the rest, narrow the search (more words, from:, a folder, or before: and after: dates).".into());
        }
        // The documents in the folders granted, beside the mail (`tools/documents/found.rs`): on
        // a search's first page, where it isn't narrowed to an account's mail or a mail folder.
        let mut data = data;
        let mut documents = Vec::new();
        if skip == 0 && !query.is_empty() && s("account").is_none() && s("folder").is_none() {
            let (docs, refused) = self.documents_found(chat, profile, query, most);
            if !docs.is_empty() && found.total == 0 && by_meaning.is_empty() {
                // Said of the mail alone, with documents after it.
                for line in out.iter_mut().filter(|line| line.as_str() == "Nothing found.") {
                    *line = "No messages found.".into();
                }
            }
            out.extend(docs.section("Documents in the folders granted"));
            if let Some(why) = refused {
                out.push(format!("(Documents weren't looked through: {why}.)"));
            }
            data["documents"] = json!(docs.data);
            documents = docs.found;
        }
        Outcome::Ran { what, messages: ids, found: documents, result: out.join("\n"), data }
    }

    /// `grep_messages`: a regular expression looked for in the mail's text, the newest first,
    /// the lines that match given (`session/searching/aside/grep.rs`).
    pub(super) fn tool_grep_messages(&mut self, chat: &mut Chat, profile: &AiProfile, input: &Value) -> Outcome {
        let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let Some(pattern) = input.get("pattern").and_then(Value::as_str).filter(|p| !p.is_empty()) else {
            return Outcome::failed(phrase!("Look for a pattern"), "`pattern` is needed: a regular expression".into());
        };
        let what = phrase!("Look for “{pattern}”", pattern = pattern.chars().take(80).collect::<String>());
        let case = input.get("case_sensitive").and_then(Value::as_bool).unwrap_or(false);
        let re =
            match RegexBuilder::new(pattern).case_insensitive(!case).multi_line(true).size_limit(PATTERN_SIZE).dfa_size_limit(PATTERN_SIZE).build() {
                Ok(re) => re,
                Err(e) => {
                    return Outcome::failed(
                        &what,
                        format!("the pattern can't be read: {}", e.to_string().chars().take(PATTERN_ERROR_CHARS).collect::<String>()),
                    );
                }
            };
        if re.is_match("") {
            return Outcome::failed(&what, "the pattern matches an empty text, so every line: give it something to find".into());
        }
        let most =
            input.get("limit").and_then(Value::as_u64).map_or(FOUND_AT_FIRST, |n| usize::try_from(n).unwrap_or(FOUND_MOST).clamp(1, FOUND_MOST));
        let skip = match grep_cursor_of(input) {
            Ok(n) => n,
            Err(why) => return Outcome::failed(&what, why),
        };
        let folders = match self.folders_for(profile, s("account"), s("folder")) {
            Ok(f) => f,
            Err(why) => return Outcome::failed(&what, why),
        };
        let g = self.grep_aside(&re, s("query").unwrap_or_default(), &folders, skip, most, GREP_BYTES);
        for h in &g.found {
            chat.holds(&h.m.key.account);
        }
        let ids: Vec<String> = g.found.iter().map(|h| h.m.key.to_id()).collect();
        let messages: Vec<Value> = g
            .found
            .iter()
            .map(|h| {
                let mut d = self.message_data(&h.m);
                d["lines"] = json!(h.lines);
                d["matched"] = json!(h.matched);
                d
            })
            .collect();
        let looked = skip.saturating_add(g.looked);
        let next = (looked < g.total).then(|| looked.to_string());
        let data = json!({"messages": messages, "looked": g.looked, "total": g.total, "summariesOnly": g.summaries_only, "nextCursor": next});
        let mut out: Vec<String> = g.found.iter().map(|h| self.grep_row(h)).collect();
        out.extend(self.grep_said(&g, skip));
        // The documents in the folders granted, looked in too: on a grep's first page, where it
        // isn't narrowed to some of the mail.
        let mut data = data;
        let mut documents = Vec::new();
        if skip == 0 && s("account").is_none() && s("folder").is_none() && s("query").is_none() {
            let docs = self.documents_grepped(chat, profile, &re, most);
            out.extend(docs.section("Documents in the folders granted with lines that match"));
            data["documents"] = json!(docs.data);
            documents = docs.found;
        }
        Outcome::Ran { what, messages: ids, found: documents, result: out.join("\n"), data }
    }

    /// What a grep says after the messages it found: how many of how many it looked through,
    /// where the next goes on from when it stopped short, and how many it could only look at
    /// the summary of.
    fn grep_said(&self, g: &Grepped, skip: usize) -> Vec<String> {
        let looked = skip.saturating_add(g.looked);
        let from = if skip > 0 { format!(" after the newest {skip} (cursor \"{skip}\")") } else { String::new() };
        let mut out = vec![match (g.found.len(), looked >= g.total) {
            (0, true) => format!("No line matches, in the {} messages looked through{from}.", g.looked),
            (n, true) => format!("{n} messages have lines that match, of the {} looked through{from}.", g.looked),
            (n, false) => {
                let next =
                    g.last.as_ref().map(|m| mailcraft_model::dates::day_string(self.clock.local_day(m.when()).saturating_add(1))).unwrap_or_default();
                format!(
                    "{n} messages have lines that match, in {} of {} looked through{from}: to look further back, grep again as it is with cursor \"{looked}\" (or before:{next} in the query).",
                    g.looked, g.total
                )
            }
        }];
        if g.summaries_only > 0 {
            out.push(format!("{} of them had only their summary to look in: their text isn't downloaded or indexed yet.", g.summaries_only));
        }
        out
    }

    /// A message grep found, as the model reads it: who wrote it, when, about what, where, and
    /// its lines that match.
    fn grep_row(&self, h: &GrepHit) -> String {
        let m = &h.m;
        let more = h.matched.saturating_sub(h.lines.len());
        let more = if more > 0 { format!("\n  ({more} more lines match: read_message reads it whole)") } else { String::new() };
        let lines: Vec<String> = h.lines.iter().map(|l| format!("  > {l}")).collect();
        format!(
            "[{}] {} | From: {} | Subject: {} | {}\n{}{more}",
            message_name(&m.key.to_id()),
            mailcraft_model::dates::full_time(m.date, &self.clock),
            m.from,
            m.subject,
            self.folder_name(&m.key.account, &m.key.folder),
            lines.join("\n")
        )
    }

    /// `read_message`: a message whole, as it reads; one not downloaded yet is asked for, and
    /// the call waits for it.
    pub(super) fn tool_read_message(&mut self, chat: &mut Chat, profile: &AiProfile, input: &Value) -> Outcome {
        let Some(key) = input.get("id").and_then(Value::as_str).and_then(|n| chat.message_named(n)) else {
            return Outcome::failed(phrase!("Read a message"), "`id` must be a message's id, as the tools give it".into());
        };
        let id = key.to_id();
        if let Some(why) = self.unreadable(&key.account, profile) {
            return Outcome::failed(phrase!("Read a message"), why);
        }
        let Some(m) = self.shared_of(&key) else {
            return Outcome::failed(phrase!("Read a message"), format!("there's no message {id} (any more)"));
        };
        let what = phrase!("Read “{subject}”", subject = m.subject.chars().take(80).collect::<String>());
        let chars = input
            .get("max_chars")
            .and_then(Value::as_u64)
            .map_or(MESSAGE_CHARS, |n| usize::try_from(n).unwrap_or(READ_CHARS_MOST).clamp(500, READ_CHARS_MOST));
        match self.message_files(&key) {
            Some((text, files)) => {
                chat.holds(&key.account);
                let body = cut(&text, chars);
                let mut data = self.message_data(&m);
                data["text"] = json!(body);
                data["files"] = json!(files.iter().map(|a| a.name.as_str()).collect::<Vec<_>>());
                data["attachments"] =
                    json!(files.iter().map(|a| json!({"file": a.index, "name": a.name, "type": a.mime, "size": a.size})).collect::<Vec<_>>());
                let mut shown = if text.is_empty() { "(No text: it may be encrypted, or only pictures.)".to_string() } else { body };
                if !files.is_empty() {
                    // By number, for read_file and look_at_files.
                    let rows: Vec<String> =
                        files.iter().map(|a| format!("{} · {} · {} · {}", a.index, a.name, a.mime, super::tools::size_text(a.size))).collect();
                    shown.push_str(&format!(
                        "\n\n[Files (number · name · type · size): read_file reads one, look_at_files looks at pictures and PDFs' pages]\n{}",
                        rows.join("\n")
                    ));
                }
                let name = message_name(&id);
                Outcome::ran(&what, vec![id], format!("<message id=\"{name}\">\n{}\n\n{shown}\n</message>", self.message_head(&m)), data)
            }
            None if self.account(&key.account).is_some_and(AccountState::is_local) => Outcome::failed(&what, "its text isn't kept here".into()),
            None => {
                self.jobs.push(Job::FetchBody { key: key.clone() });
                Outcome::Waiting { what, key }
            }
        }
    }

    /// `selected_messages`: what the window has selected, and the message open (each shown is in
    /// the chat then).
    pub(super) fn tool_selected(&mut self, chat: &mut Chat, profile: &AiProfile) -> Outcome {
        let mut keys: Vec<MessageKey> = self.selection.clone();
        if let Some(r) = &self.reading
            && !keys.contains(&r.key)
        {
            keys.push(r.key.clone());
        }
        let mut out = Vec::new();
        let mut ids = Vec::new();
        let mut data = Vec::new();
        for key in keys.iter().take(FOUND_MOST) {
            if self.unreadable(&key.account, profile).is_some() {
                out.push("(A message of an account whose mail may not go to this model.)".to_string());
                continue;
            }
            if let Some(m) = self.shared_of(key) {
                chat.holds(&key.account);
                let is_open = self.reading.as_ref().is_some_and(|r| &r.key == key);
                let open = if is_open { " (open)" } else { "" };
                out.push(format!("{}{open}", self.message_row(&m)));
                let mut d = self.message_data(&m);
                d["open"] = json!(is_open);
                data.push(d);
                ids.push(key.to_id());
            }
        }
        if out.is_empty() {
            out.push("Nothing is selected.".into());
        }
        Outcome::ran(phrase!("See what's selected"), ids, out.join("\n"), json!({"messages": data}))
    }
}

impl Outcome {
    pub(super) fn ran(what: impl Into<Phrase>, messages: Vec<String>, result: String, data: Value) -> Outcome {
        Outcome::Ran { what: what.into(), messages, found: Vec::new(), result, data }
    }

    /// Read: the events or people `found`.
    pub(super) fn listed(what: impl Into<Phrase>, found: Vec<Found>, result: String, data: Value) -> Outcome {
        Outcome::Ran { what: what.into(), messages: Vec::new(), found, result, data }
    }

    pub(super) fn failed(what: impl Into<Phrase>, why: String) -> Outcome {
        Outcome::Failed { what: what.into(), result: why }
    }
}

/// Why a command can't go on, for the model.
pub(super) fn said(e: &CmdError) -> String {
    match e {
        CmdError::Params(s) | CmdError::Disabled(s) | CmdError::Failed(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Where a search goes on from (`cursor`, as the last one gave it): how many of what it finds
/// to pass over; 0 without one.
fn cursor_of(input: &Value) -> Result<usize, String> {
    let n = grep_cursor_of(input)?;
    if n > CURSOR_MOST {
        return Err(format!("a search goes on at most {CURSOR_MOST} messages in: narrow it instead"));
    }
    Ok(n)
}

/// A grep's cursor: how many of the messages its query keeps were looked through before.
fn grep_cursor_of(input: &Value) -> Result<usize, String> {
    match input.get("cursor") {
        None | Some(Value::Null) => Ok(0),
        Some(Value::String(c)) if c.trim().is_empty() => Ok(0),
        Some(Value::String(c)) => c.trim().parse::<usize>().map_err(|_| "`cursor` is what the last call gave as its next cursor".to_string()),
        Some(Value::Number(n)) => n.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| "`cursor` is what the last call gave".to_string()),
        Some(_) => Err("`cursor` is what the last call gave as its next cursor".into()),
    }
}

/// The cursor for the page after the `shown` messages given past `skip`, of `total`: none at
/// the end, or past [`CURSOR_MOST`].
fn next_cursor(skip: usize, shown: usize, total: usize) -> Option<String> {
    let next = skip.saturating_add(shown);
    (shown > 0 && next < total && next <= CURSOR_MOST).then(|| next.to_string())
}

/// Someone a message is from or to, as a script has them.
fn address(a: &EmailAddress) -> Value {
    json!({"name": a.name, "email": a.email})
}
