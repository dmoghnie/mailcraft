//! Chrome's calls sent, one at a time on a connection, and what came back: the tab's site
//! remembered, the call's run given what Chrome said (fenced off as data when it holds a page),
//! the record settled, and the chat going on.

use mailcraft_model::{AiWork, Job};

use super::*;
use crate::AiLogEntry;

/// What the record says the calls were for.
const CHROME_PURPOSE: &str = "chrome tab";
const DOWNLOAD_PURPOSE: &str = "chrome download";
const UPLOAD_PURPOSE: &str = "chrome upload";
/// How long Chrome has for one call, in milliseconds (a page going to another waits for it),
/// and for one moving a file.
const CALL_MS: u64 = 15_000;
const FILE_CALL_MS: u64 = 120_000;
/// The most tabs listed for the model.
const TABS_SAID: usize = 100;

/// What Chrome gave a call, for the model.
fn said(op: &ChromeOp, value: &Value, approved: &dyn Fn(&str) -> bool) -> String {
    match op {
        ChromeOp::ListTabs {} => {
            let tabs = value.as_array().map(Vec::as_slice).unwrap_or_default();
            if tabs.is_empty() {
                return "No HTTPS tab is open in the person's Chrome.".into();
            }
            let mut lines = vec!["The HTTPS tabs in the person's Chrome:".to_string()];
            for t in tabs.iter().take(TABS_SAID) {
                let (Some(tab), Some(site)) = (t["tab"].as_u64(), t["host"].as_str()) else { continue };
                let front = if t["active"] == true { " (in front)" } else { "" };
                let title = match t["title"].as_str() {
                    Some(title) if approved(site) => format!(": {}", title.chars().take(300).collect::<String>()),
                    _ => " (its title is shown once the site is approved)".to_string(),
                };
                lines.push(format!("- tab {tab}{front}, {site}{title}"));
            }
            lines.join("\n")
        }
        ChromeOp::OpenTab { .. } | ChromeOp::Navigate { .. } => match (value["tab"].as_u64(), value["host"].as_str()) {
            (Some(tab), Some(site)) => format!("Tab {tab} is on {site} now."),
            (Some(tab), None) => format!("Tab {tab} is on a page MailCraft can't use (not HTTPS)."),
            _ => "Done.".into(),
        },
        ChromeOp::Click { .. } => "Clicked.".into(),
        ChromeOp::Upload { name, drop, .. } => {
            let into = if *drop { "dropped on the element" } else { "put into the file field" };
            format!("{name} was {into}. Nothing was submitted: click the site's own button to send it, if the person wants that.")
        }
        // Kept in the chat as it came (`files.rs`): never said here.
        ChromeOp::Download { .. } => String::new(),
        ChromeOp::ReadTitle { .. } | ChromeOp::ReadUrl { .. } | ChromeOp::ReadText { .. } => value.as_str().unwrap_or_default().to_string(),
    }
}

impl Session {
    /// `op` for call `call` of chat `chat`, on connection `binding`: sent at once, or after the
    /// call it waits behind on that connection.
    pub(in crate::session::ai::assistant) fn chrome_send(&mut self, chat: &str, call: &str, binding: u64, op: ChromeOp) {
        let (purpose, sent) = match &op {
            ChromeOp::Download { .. } => (DOWNLOAD_PURPOSE, 0),
            ChromeOp::Upload { data, .. } => (UPLOAD_PURPOSE, u64::try_from(data.len() / 4 * 3).unwrap_or(u64::MAX)),
            _ => (CHROME_PURPOSE, 0),
        };
        // The site, what for, sizes and outcome: never a file's name, an address or a page.
        let line = self.ai_record(AiLogEntry {
            at: self.clock.now,
            purpose: purpose.into(),
            server: op.sites().join(", "),
            sent,
            outcome: "waiting".into(),
            ..AiLogEntry::default()
        });
        let id = self.ai.next_id();
        let waiting = Waiting { chat: chat.into(), call: call.into(), line, binding, op, sent: false };
        self.ai.assistant.chrome.waits.insert(id, waiting);
        self.chrome_next(binding);
    }

    /// The next call waiting on connection `binding`, sent, unless one is with Chrome.
    fn chrome_next(&mut self, binding: u64) {
        let waits = &mut self.ai.assistant.chrome.waits;
        if waits.values().any(|w| w.binding == binding && w.sent) {
            return;
        }
        let Some((&id, w)) = waits.iter_mut().find(|(_, w)| w.binding == binding) else { return };
        w.sent = true;
        let op = w.op.clone();
        let blocked = self.prefs.ai.script_blocked_hosts.clone();
        let remaining_ms = if op.moves_a_file() { FILE_CALL_MS } else { CALL_MS };
        self.jobs.push(Job::Ai { work: AiWork::ChromeAction { id, binding, op, blocked, allowed: None, remaining_ms } });
    }

    /// What Chrome answered action `id`, when it's one of the chat's own calls; else it's given
    /// back, for a kept script's.
    pub(in crate::session::ai) fn chrome_tool_came(&mut self, id: u64, result: Result<Value, String>) -> Result<(), Result<Value, String>> {
        let Some(w) = self.ai.assistant.chrome.waits.remove(&id) else { return Err(result) };
        let received = match (&w.op, &result) {
            (ChromeOp::Download { .. }, Ok(v)) => v["data"].as_str().map_or(0, |d| d.len() / 4 * 3),
            (_, Ok(v)) => v.to_string().len(),
            (_, Err(_)) => 0,
        };
        self.ai_settle(w.line, if result.is_ok() { "answered" } else { "failed" }, u64::try_from(received).unwrap_or(u64::MAX));
        // Still this chat's connection: else what came is let go, unread.
        let held = self.chrome_link(&w.chat).is_some_and(|l| l.binding == w.binding);
        let came = match result {
            Ok(value) if held => {
                self.chrome_saw(&w.chat, &w.op, &value);
                let link = self.chrome_link(&w.chat);
                let approved = |site: &str| link.is_some_and(|l| l.approved(site));
                Ok((said(&w.op, &value, &approved), value))
            }
            Ok(_) => Err("Chrome disconnected from this chat or moved to another before it answered.".to_string()),
            Err(why) => Err(why),
        };
        self.chrome_next(w.binding);
        let Ok(mut chat) = self.take_chat(&w.chat) else { return Ok(()) };
        let mut waited = false;
        if chat.run(&w.call).is_some_and(|r| r.state == RunState::Waiting) {
            waited = true;
            let site = w.op.sites().join(", ");
            let done = came.and_then(|(text, value)| match &w.op {
                ChromeOp::Download { .. } => self.chrome_downloaded(&mut chat, &w.call, &site, &value),
                _ => Ok(text),
            });
            if let Some(r) = chat.run_mut(&w.call) {
                (r.state, r.result) = match done {
                    Ok(text) => (RunState::Ran, text),
                    Err(why) => (RunState::Failed, format!("Chrome couldn't do it: {why}")),
                };
            }
        }
        self.put_chat(chat);
        if waited {
            self.assistant_go_on(&w.chat);
        }
        Ok(())
    }

    /// What Chrome's answer to `op` says of chat `chat`'s tabs: the sites a listing gave, where
    /// a tab went, the tab used last.
    pub(in crate::session::ai::assistant) fn chrome_saw(&mut self, chat: &str, op: &ChromeOp, value: &Value) {
        let Some(link) = self.chrome_link_mut(chat) else { return };
        let tab_of = |v: &Value| v["tab"].as_u64().and_then(|n| u32::try_from(n).ok());
        let site_of = |v: &Value| v["host"].as_str().and_then(|h| chrome_site(&format!("https://{h}/")));
        match op {
            ChromeOp::ListTabs {} => {
                link.tabs.clear();
                for t in value.as_array().map(Vec::as_slice).unwrap_or_default() {
                    if let (Some(tab), Some(site)) = (tab_of(t), site_of(t)) {
                        link.seen(tab, Some(site));
                    }
                }
                link.last_tab = value.as_array().and_then(|tabs| tabs.iter().find(|t| t["active"] == true)).and_then(tab_of).or(link.last_tab);
            }
            ChromeOp::OpenTab { .. } | ChromeOp::Navigate { .. } => {
                if let Some(tab) = tab_of(value) {
                    link.seen(tab, site_of(value));
                }
            }
            other => {
                if let Some(tab) = other.tab() {
                    link.last_tab = Some(tab);
                }
            }
        }
    }

    /// Chat `chat`'s calls to Chrome forgotten as they stand: those waiting let go (their runs
    /// are the caller's to settle), and its cards' sites forgotten. One with Chrome already
    /// keeps its place on the connection until Chrome answers, and its answer is let go unread.
    pub(in crate::session::ai::assistant) fn chrome_forget(&mut self, chat: &str) {
        let mut dropped = Vec::new();
        self.ai.assistant.chrome.waits.retain(|_, w| {
            if w.chat != chat {
                return true;
            }
            if w.sent {
                w.chat.clear();
                return true;
            }
            dropped.push(w.line);
            false
        });
        for line in dropped {
            self.ai_settle(line, "failed", 0);
        }
        self.ai.assistant.chrome.proposed.retain(|(c, _), _| c != chat);
    }

    /// Chat `chat`'s connection ended or moved (`why`): its calls waiting fail, saying why, and
    /// it goes on.
    pub(in crate::session::ai::assistant) fn chrome_let_go(&mut self, chat: &str, why: &str) {
        let calls: Vec<String> = self.ai.assistant.chrome.waits.values().filter(|w| w.chat == chat).map(|w| w.call.clone()).collect();
        self.chrome_forget(chat);
        if calls.is_empty() {
            return;
        }
        let Ok(mut c) = self.take_chat(chat) else { return };
        for call in &calls {
            if let Some(r) = c.run_mut(call).filter(|r| r.state == RunState::Waiting) {
                r.state = RunState::Failed;
                r.result = why.into();
            }
        }
        self.put_chat(c);
        self.assistant_go_on(chat);
    }
}
