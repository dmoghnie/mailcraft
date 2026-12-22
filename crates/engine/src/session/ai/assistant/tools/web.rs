//! The web for the assistant (owner decision 11; design F section 4): `web_search`, through the
//! provider the person picked, and `fetch_page`, a page read by its link. Each is told once
//! turned on in AI settings and loaded when wanted (`deferred.rs`); their descriptions never
//! change, so the start of a question a provider keeps in its cache changes only with a switch.
//!
//! A query or a link can carry mail, so a call is refused: in a run arriving mail started (where
//! neither is offered either, `exchange/mail_started.rs`); in a chat holding mail of an account
//! not let go to any model, or any mail at all while only local models may be asked (a chat
//! with no mail may, the owner's default); for a link the chat hasn't seen word for word (the
//! person's words, or what a tool gave), so a model can't make one up to carry mail out; and
//! past [`SEARCHES_MOST`] searches or [`FETCHES_MOST`] pages a reply. What comes back is fenced
//! off as data. The record keeps the provider or the page's host, what it was for, its sizes and
//! how it went: never the query, the path or the page.

use std::collections::{HashMap, VecDeque};

use mailcraft_model::job::WEB_QUERY_CHARS;
use mailcraft_model::{AiTool, AiToolCall, AiToolResult, AiWork, Job, ScriptHttp, WebFetch, WebHit, WebPage, WebPageKind, WebSearch};
use serde_json::{Value, json};

use super::super::*;
use super::Outcome;
use crate::{AiLogEntry, AiReach, Session};

/// The tools' names.
pub(in crate::session::ai::assistant) const WEB_SEARCH: &str = "web_search";
pub(in crate::session::ai::assistant) const FETCH_PAGE: &str = "fetch_page";
/// The most searches, and pages fetched, in one reply.
const SEARCHES_MOST: usize = 10;
const FETCHES_MOST: usize = 20;
/// The most results a search asks for, and how many when not said.
const COUNT_MOST: u64 = 10;
const COUNT_AT_FIRST: u8 = 5;
/// The most of a page's text one call gives, in characters: the rest by `offset`.
const PART_CHARS: usize = 20_000;
/// The most links listed with a page's first part.
const LINKS_SAID: usize = 50;
/// The pages kept while MailCraft runs, the newest last, so the next part of one is read
/// without fetching it again.
const PAGES_KEPT: usize = 8;

/// Whether `tool` is one of the web's.
pub(in crate::session::ai::assistant) fn is_web_tool(tool: &str) -> bool {
    tool == WEB_SEARCH || tool == FETCH_PAGE
}

/// The web's tools, those turned on: `search`, `fetch`.
pub(in crate::session::ai::assistant) fn web_tools(search: bool, fetch: bool) -> Vec<AiTool> {
    let mut tools = Vec::new();
    if search {
        tools.push(AiTool {
            name: WEB_SEARCH.into(),
            description: "Search the web through the search provider the person chose: each result's title, link and text. What you search for leaves this computer, so put nothing from the person's mail in it unless they asked you to. Read a result with fetch_page. Example: {\"query\": \"storyboard review checklist\", \"count\": 5}.".into(),
            schema: json!({"type": "object", "properties": {
                "query": {"type": "string", "maxLength": WEB_QUERY_CHARS, "description": "What to look for, as typed in a search box"},
                "count": {"type": "integer", "minimum": 1, "maximum": COUNT_MOST, "description": "How many results at most (5 when not said)"}},
                "required": ["query"], "additionalProperties": false}),
        });
    }
    if fetch {
        tools.push(AiTool {
            name: FETCH_PAGE.into(),
            description: "Read a web page by its link, from the public internet over HTTPS: its text (a web page's, a text file's or a PDF's) and the links in it, a part at a time. Only a link already in this chat can be read: one the person wrote, or one a tool gave (a search result, a page's links, a message). Example: {\"url\": \"https://example.org/agenda\", \"offset\": 0}.".into(),
            schema: json!({"type": "object", "properties": {
                "url": {"type": "string", "description": "The link, word for word as it is in the chat"},
                "offset": {"type": "integer", "minimum": 0, "description": "Where in the page's text to go on from, as the last part said (0 when not said)"}},
                "required": ["url"], "additionalProperties": false}),
        });
    }
    tools
}

/// The web's calls waiting for the network, and the pages kept.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct WebState {
    waits: HashMap<u64, Waiting>,
    pages: VecDeque<Kept>,
}

/// A call waiting: its chat and call, its line in the record, and (a page's) the link asked for
/// and where its part starts.
struct Waiting {
    chat: String,
    call: String,
    line: u64,
    page: Option<(String, usize)>,
}

/// A page fetched for a chat, by the link it was asked for.
struct Kept {
    chat: String,
    url: String,
    page: WebPage,
}

/// `url` without its fragment, trimmed.
fn bare(url: &str) -> &str {
    url.trim().split('#').next().unwrap_or_default()
}

/// The tools whose results may give a link to read: they read what others wrote (mail, the
/// calendar, people, tasks, notes, the web). Never one whose result the model can make say what
/// it likes: a script's output, a memory it wrote, a refusal naming what it was called with.
const LINK_SOURCES: [&str; 12] = [
    "find_messages",
    "grep_messages",
    "read_message",
    "read_thread",
    "everything_with",
    "find_events",
    "find_people",
    "find_tasks",
    "find_notes",
    "selected_messages",
    WEB_SEARCH,
    FETCH_PAGE,
];

/// Whether a text in `input`, what a call was made with, holds `url` (a tool's answer that
/// repeats what it was asked then holds it too). Model input is JSON parsed with serde_json's
/// depth limit.
fn input_holds(input: &Value, url: &str) -> bool {
    match input {
        Value::String(s) => s.contains(url),
        Value::Array(a) => a.iter().any(|v| input_holds(v, url)),
        Value::Object(o) => o.iter().any(|(k, v)| k.contains(url) || input_holds(v, url)),
        _ => false,
    }
}

/// Whether `url` is word for word in `chat`: in what the person said (or pointed at), or in
/// what a tool that reads others' words gave back, unasked: never only where the model put it
/// (in a call's input a tool repeated, or a script's output), so it can't make a link up and
/// have it read back.
fn seen_in(chat: &Chat, url: &str) -> bool {
    let url = bare(url);
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) || url.len() <= "https://".len() {
        return false;
    }
    let mut asked: &[AiToolCall] = &[];
    for t in &chat.turns {
        if t.turn.role == AiRole::Assistant {
            asked = &t.turn.calls;
            continue;
        }
        if t.turn.text.contains(url) || t.context_text.contains(url) {
            return true;
        }
        let given = |r: &AiToolResult| {
            !r.error
                && r.content.contains(url)
                && asked.iter().any(|c| c.id == r.id && LINK_SOURCES.contains(&c.name.as_str()) && !input_holds(&c.input, url))
        };
        if t.turn.results.iter().any(given) {
            return true;
        }
    }
    false
}

/// How many calls to `tool` this reply made, up to and with `call`: since the person (or an
/// automation, or a loop's wake) last said something.
fn made_this_reply(chat: &Chat, tool: &str, call: &str) -> usize {
    let said = chat.turns.iter().rposition(|t| t.turn.role == AiRole::User && t.turn.results.is_empty()).map_or(0, |n| n.saturating_add(1));
    let mut made = 0;
    let calls = chat.turns.iter().skip(said).filter(|t| t.turn.role == AiRole::Assistant).flat_map(|t| &t.turn.calls);
    for c in calls {
        if c.name == tool {
            made += 1;
        }
        if c.id == call {
            break;
        }
    }
    made
}

/// What a search found, for the model.
fn hits_said(hits: &[WebHit]) -> String {
    if hits.is_empty() {
        return "The search found nothing.".into();
    }
    let lines: Vec<String> = hits.iter().enumerate().map(|(n, h)| format!("{}. {}\n   {}\n   {}", n + 1, h.title, h.url, h.snippet)).collect();
    lines.join("\n")
}

/// The part of `page` from `offset`, for the model and for a script: its text, where the next
/// part starts, and (with the first part) its links.
fn part_of(page: &WebPage, offset: usize) -> (String, Value) {
    let total = page.text.chars().count();
    let start = offset.min(total);
    let text: String = page.text.chars().skip(start).take(PART_CHARS).collect();
    let end = start.saturating_add(text.chars().count());
    let next = (end < total).then_some(end);
    let kind = match page.kind {
        WebPageKind::Html => "web page",
        WebPageKind::Text => "text",
        WebPageKind::Pdf => "PDF",
    };
    let mut said =
        format!("{} ({kind}, characters {start} to {end} of {total}{}):\n{text}", page.url, if page.cut { ", the rest left out" } else { "" });
    if text.trim().is_empty() {
        said.push_str("(no text here)");
    }
    if let Some(n) = next {
        said.push_str(&format!("\n\n[More: fetch_page with offset {n}]"));
    }
    let links: Vec<&String> = if start == 0 { page.links.iter().take(LINKS_SAID).collect() } else { Vec::new() };
    if !links.is_empty() {
        said.push_str("\n\nLinks:");
        for l in &links {
            said.push_str(&format!("\n- {l}"));
        }
    }
    (said, json!({"url": page.url, "kind": kind, "chars": total, "offset": start, "nextOffset": next, "text": text, "links": links}))
}

impl Session {
    /// Why `chat` may not make `call`, one of the web's; none when it may.
    fn web_refused(&self, chat: &Chat, call: &AiToolCall) -> Option<String> {
        let ai = &self.prefs.ai;
        if chat.started_by_mail {
            return Some(format!("{} isn't given to a run arriving mail started", call.name));
        }
        let on = if call.name == WEB_SEARCH { ai.web_search.is_some() } else { ai.web_fetch };
        if !on {
            return Some("the person turned this off in AI settings › Assistant › Web".into());
        }
        // Its agent's grant, as it is now (`kept/agents/granting.rs`).
        let what = if call.name == WEB_SEARCH { "searching the web" } else { "reading a page" };
        if let Some(why) = self.web_ungranted(chat, what) {
            return Some(why);
        }
        if !chat.accounts.is_empty() && ai.local_only {
            return Some("this chat holds mail, and only models on this computer or its network may be asked: the web isn't used in it. The person can ask in a new chat".into());
        }
        if chat.accounts.iter().any(|a| ai.accounts.get(a) != Some(&AiReach::Any)) {
            return Some("this chat holds mail of an account whose mail may go only to local models: the web isn't used in it. The person can ask in a new chat".into());
        }
        let most = if call.name == WEB_SEARCH { SEARCHES_MOST } else { FETCHES_MOST };
        if made_this_reply(chat, &call.name, &call.id) > most {
            return Some(format!("at most {most} calls to {} a reply: go on with what was found", call.name));
        }
        None
    }

    /// `web_search` for `chat`: sent, the call waiting for what's found; or why not.
    pub(in crate::session::ai::assistant) fn tool_web_search(&mut self, chat: &Chat, call: &AiToolCall) -> Outcome {
        if let Some(why) = self.web_refused(chat, call) {
            return Outcome::failed(Phrase::plain(WEB_SEARCH), why);
        }
        let Some(provider) = self.prefs.ai.web_search else { return Outcome::failed(Phrase::plain(WEB_SEARCH), "web search is off".into()) };
        let query = call.input.get("query").and_then(Value::as_str).map(str::trim).unwrap_or_default();
        if query.is_empty() || query.chars().count() > WEB_QUERY_CHARS {
            return Outcome::failed(Phrase::plain(WEB_SEARCH), format!("give `query`: what to look for, at most {WEB_QUERY_CHARS} characters"));
        }
        let count = call
            .input
            .get("count")
            .and_then(Value::as_u64)
            .map_or(COUNT_AT_FIRST, |n| u8::try_from(n.clamp(1, COUNT_MOST)).unwrap_or(COUNT_AT_FIRST));
        let line = self.ai_record(AiLogEntry {
            at: self.clock.now,
            purpose: "web search".into(),
            profile: provider.label().into(),
            server: provider.host().into(),
            outcome: "waiting".into(),
            ..AiLogEntry::default()
        });
        self.ai_log_sent(line, u64::try_from(query.len()).unwrap_or(u64::MAX));
        let id = self.ai.next_id();
        self.ai.assistant.web.waits.insert(id, Waiting { chat: chat.id.clone(), call: call.id.clone(), line, page: None });
        let search = WebSearch { provider, query: query.to_string(), count };
        self.jobs.push(Job::Ai { work: AiWork::WebSearch { id, search } });
        Outcome::Scripting { what: phrase!("Searched the web: {query}", query = cut(query, 80)) }
    }

    /// `fetch_page` for `chat`: the next part of a page fetched already, or the page fetched,
    /// the call waiting for it; or why not.
    pub(in crate::session::ai::assistant) fn tool_fetch_page(&mut self, chat: &Chat, call: &AiToolCall) -> Outcome {
        if let Some(why) = self.web_refused(chat, call) {
            return Outcome::failed(Phrase::plain(FETCH_PAGE), why);
        }
        let asked = call.input.get("url").and_then(Value::as_str).unwrap_or_default();
        let url = bare(asked).to_string();
        let offset = call.input.get("offset").and_then(Value::as_u64).map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX));
        if !seen_in(chat, &url) {
            return Outcome::failed(
                Phrase::plain(FETCH_PAGE),
                "only a link already in this chat can be read, word for word: one the person wrote, or one a tool gave".into(),
            );
        }
        // An `http` link is read as `https`: its host is what the record keeps.
        let https = match url.get(..7) {
            Some(p) if p.eq_ignore_ascii_case("http://") => format!("https://{}", url.get(7..).unwrap_or_default()),
            _ => url.clone(),
        };
        let Some(host) = ScriptHttp::https_host(&https).map(str::to_ascii_lowercase) else {
            return Outcome::failed(Phrase::plain(FETCH_PAGE), "that isn't a web address MailCraft can read".into());
        };
        let blocked = self.prefs.ai.script_blocked_hosts.clone();
        if ScriptHttp::host_blocked(&host, &blocked) {
            return Outcome::failed(Phrase::plain(FETCH_PAGE), format!("{host} is blocked in AI settings"));
        }
        let what = phrase!("Read a web page: {host}", host = cut(&host, 80));
        if let Some(kept) = self.ai.assistant.web.pages.iter().find(|k| k.chat == chat.id && k.url == url) {
            let (said, data) = part_of(&kept.page, offset);
            return Outcome::ran(&what, Vec::new(), said, data);
        }
        let line = self.ai_record(AiLogEntry {
            at: self.clock.now,
            purpose: "web page".into(),
            server: host,
            outcome: "waiting".into(),
            ..AiLogEntry::default()
        });
        let id = self.ai.next_id();
        self.ai.assistant.web.waits.insert(id, Waiting { chat: chat.id.clone(), call: call.id.clone(), line, page: Some((url.clone(), offset)) });
        self.jobs.push(Job::Ai { work: AiWork::WebFetch { id, fetch: WebFetch { url, blocked } } });
        Outcome::Scripting { what }
    }

    /// What search `id` found, or why nothing: its call reads it, and its chat goes on.
    pub(in crate::session::ai) fn web_searched(&mut self, id: u64, result: Result<Vec<WebHit>, String>) {
        let Some(w) = self.ai.assistant.web.waits.remove(&id) else { return };
        let received = result.as_ref().map_or(0, |hits| hits.iter().map(|h| h.title.len() + h.url.len() + h.snippet.len()).sum::<usize>());
        self.ai_settle(w.line, if result.is_ok() { "answered" } else { "failed" }, u64::try_from(received).unwrap_or(u64::MAX));
        let came = result.map(|hits| (hits_said(&hits), json!({"results": hits})));
        self.web_came(&w, came.map_err(|e| format!("the search couldn't be made: {e}")));
    }

    /// The page fetch `id` read, or why not: its call reads its first part, and its chat goes on.
    pub(in crate::session::ai) fn web_fetched(&mut self, id: u64, result: Result<WebPage, String>) {
        let Some(w) = self.ai.assistant.web.waits.remove(&id) else { return };
        self.ai_settle(w.line, if result.is_ok() { "answered" } else { "failed" }, result.as_ref().map_or(0, |p| p.bytes));
        let Some((url, offset)) = w.page.clone() else { return };
        let came = match result {
            Ok(page) => {
                let part = part_of(&page, offset);
                let pages = &mut self.ai.assistant.web.pages;
                pages.retain(|k| !(k.chat == w.chat && k.url == url));
                pages.push_back(Kept { chat: w.chat.clone(), url, page });
                while pages.len() > PAGES_KEPT {
                    pages.pop_front();
                }
                Ok(part)
            }
            Err(e) => Err(format!("the page couldn't be read: {e}")),
        };
        self.web_came(&w, came);
    }

    /// What call `w` waited for came: its run reads it (fenced off as data when sent), or why
    /// it failed; and the chat goes on once nothing else waits.
    fn web_came(&mut self, w: &Waiting, came: Result<(String, Value), String>) {
        let Ok(mut chat) = self.take_chat(&w.chat) else { return };
        if let Some(r) = chat.run_mut(&w.call).filter(|r| r.state == RunState::Waiting) {
            (r.state, r.result) = match came {
                Ok((said, _)) => (RunState::Ran, said),
                Err(e) => (RunState::Failed, e),
            };
        }
        self.put_chat(chat);
        self.assistant_go_on(&w.chat);
    }

    /// Chat `id`'s calls to the web let go: stopped, their answers dropped as they come.
    pub(in crate::session::ai::assistant) fn web_let_go(&mut self, id: &str) {
        let mine: Vec<u64> = self.ai.assistant.web.waits.iter().filter(|(_, w)| w.chat == id).map(|(q, _)| *q).collect();
        for q in mine {
            if let Some(w) = self.ai.assistant.web.waits.remove(&q) {
                self.ai_settle(w.line, "failed", 0);
            }
            self.jobs.push(Job::Ai { work: AiWork::Cancel { id: q } });
        }
    }

    /// The pages kept for chat `id`, deleted, forgotten.
    pub(in crate::session::ai::assistant) fn web_forget(&mut self, id: &str) {
        self.ai.assistant.web.pages.retain(|k| k.chat != id);
    }
}
