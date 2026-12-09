//! Whether each local browser is ready: checked when the person opens a browser picker (AI
//! settings' or a chat's), never before a run, and starting no browser. The network layer looks
//! for the programs and asks the endpoints ([`AiWork::CheckBrowsers`]); the engine keeps what
//! the last check found, in memory alone.

use super::*;
use mailcraft_model::job::{BROWSER_CHECK_SECONDS, BrowserReadiness};
use mailcraft_model::{AiWork, Job};

/// The last check's findings, and the check under way.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct BrowserChecks {
    /// The last check sent, by its id; waited for until its answer, or [`waited_most`].
    asked: Option<u64>,
    /// When it was sent, by the session's clock.
    asked_at: i64,
    /// The browsers it looks at, so a change in AI settings is checked again.
    sent: Option<Vec<BrowserTarget>>,
    found: Vec<(BrowserTarget, BrowserReadiness)>,
}

/// At most this many findings are kept from a check.
const FOUND_MOST: usize = 8;

/// How long a check is waited for, in seconds: longer than the network layer gives it
/// ([`BROWSER_CHECK_SECONDS`]), so its answer comes first. Past it, an answer that never came
/// (lost, or its thread ended without one) no longer holds "Checking…" up or later checks back.
fn waited_most() -> i64 {
    i64::try_from(BROWSER_CHECK_SECONDS).map_or(i64::MAX, |seconds| seconds.saturating_add(5))
}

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

    /// Check whether each local browser is ready, unless a check of the same browsers is under
    /// way already. What it finds comes with [`Session::browser_readiness`]. The browsers it
    /// checks.
    pub fn check_browsers(&mut self) -> Vec<BrowserTarget> {
        let targets = self.local_browsers();
        if self.checking_browsers() && self.ai.assistant.browser_checks.sent.as_ref() == Some(&targets) {
            return targets;
        }
        // A check of other browsers under way is let go: its answer no longer fits the settings.
        let id = self.ai.next_id();
        let checks = &mut self.ai.assistant.browser_checks;
        checks.asked = Some(id);
        checks.asked_at = self.clock.now;
        checks.sent = Some(targets.clone());
        self.jobs.push(Job::Ai { work: AiWork::CheckBrowsers { id, targets: targets.clone() } });
        targets
    }

    /// Whether a check of the local browsers is under way: sent, unanswered, and not given up on.
    pub fn checking_browsers(&self) -> bool {
        let checks = &self.ai.assistant.browser_checks;
        // A clock set back counts as past the wait, so it can't hold "Checking…" up.
        checks.asked.is_some() && (0..waited_most()).contains(&self.clock.now.saturating_sub(checks.asked_at))
    }

    /// Whether the local browsers changed in AI settings since the last check was sent (a
    /// debugging endpoint saved, an alternate chosen): what's said of them is then out of date.
    /// Before any check, false: a picker checks as it opens.
    pub fn browsers_changed_since_checked(&self) -> bool {
        self.ai.assistant.browser_checks.sent.as_ref().is_some_and(|sent| sent != &self.local_browsers())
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
