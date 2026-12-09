//! Whether each local browser is ready: checked when the person opens a browser picker (AI
//! settings' or a chat's), never before a run, and starting no browser. The network layer looks
//! for the programs and asks the endpoints ([`AiWork::CheckBrowsers`]); the engine keeps what
//! the last check found, in memory alone.

use super::*;
use mailcraft_model::job::BrowserReadiness;
use mailcraft_model::{AiWork, Job};

/// The last check's findings, and the check under way.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct BrowserChecks {
    /// The check waited for, by its id.
    asked: Option<u64>,
    found: Vec<(BrowserTarget, BrowserReadiness)>,
}

/// At most this many findings are kept from a check.
const FOUND_MOST: usize = 8;

impl Session {
    /// The local browsers a check looks at: CEF and agent-browser, which every picker offers,
    /// then each debugging endpoint set in AI settings.
    pub fn local_browsers(&self) -> Vec<BrowserTarget> {
        let mut targets = vec![BrowserTarget::Cef, BrowserTarget::AgentBrowser];
        for target in [Some(self.prefs.ai.browser_endpoint()), self.prefs.ai.alternate_browser()].into_iter().flatten() {
            if matches!(target, BrowserTarget::Endpoint(_)) && !targets.contains(&target) {
                targets.push(target);
            }
        }
        targets
    }

    /// Check whether each local browser is ready, unless a check is under way already. What it
    /// finds comes with [`Session::browser_readiness`]. The browsers it checks.
    pub fn check_browsers(&mut self) -> Vec<BrowserTarget> {
        let targets = self.local_browsers();
        if self.ai.assistant.browser_checks.asked.is_none() {
            let id = self.ai.next_id();
            self.ai.assistant.browser_checks.asked = Some(id);
            self.jobs.push(Job::Ai { work: AiWork::CheckBrowsers { id, targets: targets.clone() } });
        }
        targets
    }

    /// Whether a check of the local browsers is under way.
    pub fn checking_browsers(&self) -> bool {
        self.ai.assistant.browser_checks.asked.is_some()
    }

    /// What the last check found of `target`: none before one, and for what isn't a local
    /// browser (a Chrome tab, an MCP server's tools).
    pub fn browser_readiness(&self, target: &BrowserTarget) -> Option<BrowserReadiness> {
        self.ai.assistant.browser_checks.found.iter().find(|(t, _)| t == target).map(|(_, state)| *state)
    }

    /// A check's findings came; one no longer waited for is let go.
    pub(in crate::session::ai) fn browsers_checked(&mut self, id: u64, mut states: Vec<(BrowserTarget, BrowserReadiness)>) {
        let checks = &mut self.ai.assistant.browser_checks;
        if checks.asked != Some(id) {
            return;
        }
        states.truncate(FOUND_MOST);
        checks.asked = None;
        checks.found = states;
    }

    /// `assistant.checkBrowsers`: start a check, and say what the last one found.
    pub(crate) fn check_browsers_command(&mut self, _: &Value) -> CmdResult {
        self.check_browsers();
        let found = &self.ai.assistant.browser_checks.found;
        let browsers: Vec<Value> = found.iter().map(|(target, state)| json!({"browser": target, "state": state})).collect();
        Ok(json!({"checking": self.checking_browsers(), "browsers": browsers}))
    }
}
