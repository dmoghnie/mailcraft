//! The internals panel's side of a page: the steps a script takes on it, the sites it may use
//! and their revocation, and watching its requests and console while the panel is open.
use super::internals::Capture;
use super::*;

impl BrowserPane {
    pub fn internals(&self) -> &internals::PageInternals {
        &self.internals
    }

    /// Whether the page outlives its script, kept for the chat's later scripts.
    pub fn kept_for_chat(&self) -> bool {
        self.sharing.is_some()
    }

    /// Whether the page shown came over a secure connection: `None` for a blank or local page.
    pub fn secure(&self) -> Option<bool> {
        let url = self.frame.as_ref()?.get("url")?.as_str()?;
        let (scheme, _) = url.split_once(':')?;
        match scheme.to_ascii_lowercase().as_str() {
            "https" => Some(true),
            "http" | "ws" | "ftp" => Some(false),
            _ => None,
        }
    }
}

impl Session {
    /// The sites page `run`'s script may open, when it may open only some.
    pub fn browser_page_sites(&self, run: u64) -> Option<&[String]> {
        self.ai.assistant.browser_grants.get(&run).map(|(_, hosts)| hosts.as_slice())
    }

    pub(in crate::session::ai::assistant) fn begin_browser_step(
        &mut self,
        chat: &str,
        run: u64,
        id: u64,
        index: u32,
        script: &str,
        action: &BrowserAction,
        remaining_ms: u64,
    ) {
        let now = self.clock.now;
        if let Some(pane) = self.ai.assistant.panes.by_id_mut(chat, run) {
            pane.internals.begin(id, index, script, action, now, remaining_ms);
        }
    }

    pub(in crate::session::ai::assistant) fn settle_browser_step(&mut self, id: u64, result: Result<(), &str>) {
        let now = self.clock.now;
        for pane in self.ai.assistant.panes.values_mut() {
            if pane.internals.settle(id, result, now) {
                return;
            }
        }
    }

    pub(super) fn hand_over_browser_step(&mut self, id: u64) {
        let now = self.clock.now;
        for pane in self.ai.assistant.panes.values_mut() {
            if pane.internals.hand_over(id, now) {
                return;
            }
        }
    }

    /// Open the panel: watch the chat's page. Close it: stop watching every page of the chat.
    pub(super) fn inspect_browser(&mut self, chat: &str, on: bool) -> CmdResult {
        let runs: Vec<u64> = if on {
            let run = self.ai.assistant.panes.active(chat).ok_or_else(|| CmdError::Disabled("This chat has no browser page.".into()))?;
            let watching = self.ai.assistant.panes.by_id(chat, run).is_some_and(|p| matches!(p.internals.capture(), Capture::Starting | Capture::On));
            if watching { Vec::new() } else { vec![run] }
        } else {
            self.browser_pages(chat).filter(|p| p.internals.capture() != Capture::Off).map(BrowserPane::run_id).collect()
        };
        for run in runs {
            let Some(pane) = self.ai.assistant.panes.by_id_mut(chat, run) else { continue };
            pane.internals.want(on);
            let input = BrowserPaneAction::Inspect { on };
            if !pane.pending() {
                self.send_pane_action(chat, run, input);
            } else {
                // Only the latest switch matters, and a full queue never drops it: the capture
                // state is already set, and Chromium would go on watching after the panel closed.
                pane.queued.retain(|queued| !matches!(queued, BrowserPaneAction::Inspect { .. }));
                pane.queued.push_back(input);
            }
        }
        Ok(json!({"inspect":on}))
    }

    /// End, in this chat alone, the browser access of the script driving the chat's page: its
    /// pages here close, with this one, its runs here can't browse again, and it may no longer
    /// browse in this chat. Its pages and runs in other chats go on.
    pub(super) fn revoke_browser_page(&mut self, chat: &str) -> CmdResult {
        let pane = self.assistant_browser_pane(chat).ok_or_else(|| CmdError::Disabled("This chat has no browser page.".into()))?;
        let name = pane.script_name.clone().ok_or_else(|| CmdError::Disabled("No script uses this page.".into()))?;
        let run = pane.run;
        let runs = self.end_script_browsing(chat, &name);
        let pages: Vec<u64> = self
            .browser_pages(chat)
            .filter(|p| p.run == run || runs.contains(&p.run) || p.script_name.as_deref() == Some(&name))
            .map(BrowserPane::run_id)
            .collect();
        // A run with no page shown (a headless one) still holds its page in the browser.
        let unseen: Vec<u64> = runs.iter().copied().filter(|r| !self.ai.assistant.panes.values().any(|p| p.run == *r)).collect();
        for page in pages {
            self.close_browser_page(chat, page);
        }
        for run in unseen {
            self.ai.assistant.browser_grants.remove(&run);
            self.jobs.push(Job::Ai { work: AiWork::CloseBrowser { run } });
        }
        if let Some(owner) = self.ai.assistant.chats.get_mut(chat) {
            owner.browser_revoked.insert(name);
            self.assistant_changed(chat);
        }
        Ok(json!({"open":self.assistant_browser_pane(chat).is_some()}))
    }
}
