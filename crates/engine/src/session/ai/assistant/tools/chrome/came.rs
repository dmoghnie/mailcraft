//! Chrome's calls sent, one at a time on a connection, and what came back: the tab's site
//! remembered (where an action left it, the tabs it opened), the call's run given what Chrome
//! said (`said.rs`, fenced off as data: it holds a page), the record settled, and the chat
//! going on. A call Chrome didn't answer in time is asked once more when it only reads or
//! waits (issue #229); one that acts never is, as it may have been done.

use mailcraft_model::job::CHROME_NO_ANSWER;
use mailcraft_model::{AiWork, Job};

use super::*;
use crate::AiLogEntry;

/// The most tabs already on a site that an opened tab's answer names.
const BESIDE_SAID: usize = 3;
/// What the record says the calls were for.
const CHROME_PURPOSE: &str = "chrome tab";
const DOWNLOAD_PURPOSE: &str = "chrome download";
const UPLOAD_PURPOSE: &str = "chrome upload";

impl Session {
    /// `op` for call `call` of chat `chat`, on connection `binding`: sent at once, or after the
    /// call it waits behind on that connection; `submit`, with the form it submits approved.
    pub(in crate::session::ai::assistant) fn chrome_send(&mut self, chat: &str, call: &str, binding: u64, op: ChromeOp, submit: bool) {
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
        let waiting = Waiting { chat: chat.into(), call: call.into(), line, binding, op, submit, sent: false, again: false };
        self.ai.assistant.chrome.waits.insert(id, waiting);
        self.chrome_next(binding);
    }

    /// The next call waiting on connection `binding`, sent, unless one is with Chrome: with the
    /// form policy AI settings and its chat's approvals give it as it goes.
    fn chrome_next(&mut self, binding: u64) {
        let waits = &mut self.ai.assistant.chrome.waits;
        if waits.values().any(|w| w.binding == binding && w.sent) {
            return;
        }
        let Some((&id, w)) = waits.iter_mut().find(|(_, w)| w.binding == binding) else { return };
        w.sent = true;
        let (op, chat, submit) = (w.op.clone(), w.chat.clone(), w.submit);
        let forms = self.chrome_form_policy(&chat, submit);
        let blocked = self.prefs.ai.script_blocked_hosts.clone();
        let remaining_ms = op.answer_within_ms();
        self.jobs.push(Job::Ai { work: AiWork::ChromeAction { id, binding, op, blocked, allowed: None, forms, remaining_ms } });
    }

    /// What Chrome answered action `id`, when it's one of the chat's own calls; else it's given
    /// back, for a kept script's.
    pub(in crate::session::ai) fn chrome_tool_came(&mut self, id: u64, result: Result<Value, String>) -> Result<(), Result<Value, String>> {
        if self.chrome_asked_again(id, &result) {
            return Ok(());
        }
        let Some(w) = self.ai.assistant.chrome.waits.remove(&id) else {
            // A kept script's: a click something covers is an error to it, never page text.
            return Err(result.and_then(|value| said::covered_error(&value).map_or(Ok(value), Err)));
        };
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
                // Looked for before the new tab joins them.
                let beside = self.chrome_opened_beside(&w.chat, &w.op, &value);
                self.chrome_saw(&w.chat, &w.op, &value);
                let link = self.chrome_link(&w.chat);
                let approved = |site: &str| link.is_some_and(|l| l.approved(site));
                let mut text = said::said(&w.op, &value, &approved);
                if let Some(note) = beside {
                    text.push('\n');
                    text.push_str(&note);
                }
                Ok((text, value))
            }
            Ok(_) => Err("Chrome disconnected from this chat or moved to another before it answered.".to_string()),
            Err(why) if why == CHROME_NO_ANSWER => Err(no_answer_said(&w)),
            Err(why) => Err(why),
        };
        self.chrome_next(w.binding);
        let Ok(mut chat) = self.take_chat(&w.chat) else { return Ok(()) };
        let mut waited = false;
        if chat.run(&w.call).is_some_and(|r| r.state == RunState::Waiting) {
            waited = true;
            let site = w.op.sites().join(", ");
            // A form Chrome didn't submit, to ask the person about: a card in place of a result.
            let asked = came.as_ref().ok().and_then(|(_, value)| forms::form_asked(&w.op, value));
            let card = asked.map(|a| a.and_then(|a| self.chrome_form_card(&chat, &w.call, w.binding, w.op.clone(), a)));
            let done = match card {
                Some(Ok(what)) => Err(what),
                Some(Err(why)) => Ok(Err(why)),
                None => Ok(came.and_then(|(text, value)| match &w.op {
                    ChromeOp::Download { .. } => self.chrome_downloaded(&mut chat, &w.call, &site, &value),
                    _ => Ok(text),
                })),
            };
            if let Some(r) = chat.run_mut(&w.call) {
                match done {
                    Err(card) => {
                        r.state = RunState::Proposed;
                        r.say(card);
                    }
                    Ok(Ok(text)) => (r.state, r.result) = (RunState::Ran, text),
                    Ok(Err(why)) => (r.state, r.result) = (RunState::Failed, format!("Chrome couldn't do it: {why}")),
                }
            }
        }
        self.put_chat(chat);
        if waited {
            self.assistant_go_on(&w.chat);
        }
        Ok(())
    }

    /// Whether action `id`, which Chrome didn't answer in time (`result`), was sent once more:
    /// only one of a chat's own calls that reads or waits, asked once so far, on a connection
    /// the chat still holds. It keeps its place on the connection and its line in the record.
    fn chrome_asked_again(&mut self, id: u64, result: &Result<Value, String>) -> bool {
        let timed_out = result.as_ref().is_err_and(|why| why == CHROME_NO_ANSWER);
        let Some(w) = self.ai.assistant.chrome.waits.get(&id).filter(|w| timed_out && !w.again && w.op.repeats_safely()) else { return false };
        let binding = w.binding;
        if !self.chrome_link(&w.chat).is_some_and(|l| l.binding == binding) {
            return false;
        }
        if let Some(w) = self.ai.assistant.chrome.waits.get_mut(&id) {
            w.again = true;
            w.sent = false;
        }
        self.chrome_next(binding);
        true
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
            // An action says where its tab is now, and the tabs it opened.
            op if op.acts() => {
                if let Some(tab) = tab_of(value) {
                    link.seen(tab, if value["closed"] == true { None } else { site_of(value) });
                }
                for t in value["tabs"].as_array().map(Vec::as_slice).unwrap_or_default() {
                    if let Some(tab) = tab_of(t) {
                        link.noted(tab, site_of(t));
                    }
                }
            }
            other => {
                if let Some(tab) = other.tab() {
                    link.last_tab = Some(tab);
                }
            }
        }
    }

    /// What's said when `op` opened a tab on a site where chat `chat` already knew of one (as
    /// Chrome answered, `value`): which, and to go on there. A model given a link opened a tab
    /// for each page of one task, and left them all open (fork issue 239).
    fn chrome_opened_beside(&self, chat: &str, op: &ChromeOp, value: &Value) -> Option<String> {
        if !matches!(op, ChromeOp::OpenTab { .. }) {
            return None;
        }
        let site = value["host"].as_str().and_then(|h| chrome_site(&format!("https://{h}/")))?;
        let opened = value["tab"].as_u64().and_then(|n| u32::try_from(n).ok());
        let link = self.chrome_link(chat)?;
        let there: Vec<String> =
            link.tabs.iter().filter(|(tab, on)| **on == site && Some(**tab) != opened).take(BESIDE_SAID).map(|(tab, _)| tab.to_string()).collect();
        (!there.is_empty()).then(|| {
            format!(
                "Tab {} was on {site} already when last seen: to go on with the same task, use chrome_navigate or chrome_click there rather than opening more tabs.",
                there.join(", ")
            )
        })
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

/// What's said of call `w` that Chrome didn't answer in time: asked twice, for one that reads or
/// waits; and for one that acts, that it wasn't asked again and may have been done, so the page
/// is looked at before it's done again (the tabs, for one that opens a tab).
fn no_answer_said(w: &Waiting) -> String {
    if w.again {
        "Chrome didn't answer in time, asked twice. The tab may be asleep or showing a dialog of its own: the person can bring it to the front."
            .into()
    } else if w.op.repeats_safely() {
        CHROME_NO_ANSWER.into()
    } else if matches!(w.op, ChromeOp::OpenTab { .. }) {
        // No tab's number came back to look at: the tabs are listed instead.
        format!(
            "{CHROME_NO_ANSWER} It wasn't asked again, as it may have been done: the tab may have opened and still be loading, so list the tabs with chrome_tabs and go on in the one on that site rather than opening it again."
        )
    } else {
        format!("{CHROME_NO_ANSWER} It wasn't asked again, as it may have been done: look with chrome_snapshot before doing it again.")
    }
}
