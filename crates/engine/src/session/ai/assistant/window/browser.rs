//! A browser pane and its inputs belong to one chat. Frames live only in memory.
use super::super::exchange::PluginScope;
use crate::{CmdError, CmdResult, Session, p};
use mailcraft_model::job::{BrowserAction, BrowserPaneAction, BrowserTarget};
use mailcraft_model::{AiWork, Job, ScriptHttp};
use serde_json::{Value, json};
use std::collections::VecDeque;

pub(super) mod continuity;
pub mod internals;
mod pages;
mod readiness;
mod watching;
pub(in crate::session::ai::assistant) use pages::BrowserPages;
pub(in crate::session::ai::assistant) use readiness::BrowserChecks;

/// The latest browser frame and the outcome of the last action in this chat.
pub struct BrowserPane {
    /// The named script whose page this is, available from the transcript.
    pub script_name: Option<String>,
    pub manual: bool,
    name: Option<String>,
    group: u64,
    sharing: Option<continuity::BrowserScope>,
    manual_since: i64,
    agent_request: Option<u64>,
    held: Option<Held>,
    changed: bool,
    pub frame: Option<Value>,
    pub error: Option<String>,
    failed_navigation: Option<(String, Option<PluginScope>)>,
    retrying: bool,
    pub recovered_page: Option<(String, String)>,
    run: u64,
    target: BrowserTarget,
    script: bool,
    reveal: bool,
    waiting: Option<(u64, bool)>,
    quote_url: Option<String>,
    link_url: Option<String>,
    attempted_url: Option<String>,
    quote: Option<String>,
    pub quote_error: Option<String>,
    queued: VecDeque<BrowserPaneAction>,
    internals: internals::PageInternals,
}

enum Held {
    Handoff(u64),
    Dispatched(u64, Result<Value, String>),
    /// Boxed: work is far larger than the other variants, and rarely held.
    Deferred(u64, Box<AiWork>),
}

impl BrowserPane {
    fn new(run: u64, target: BrowserTarget, script_name: Option<String>, reveal: bool) -> Self {
        Self {
            run,
            target,
            group: run,
            script: script_name.is_some(),
            script_name,
            reveal,
            name: None,
            manual: false,
            sharing: None,
            manual_since: 0,
            agent_request: None,
            held: None,
            changed: false,
            frame: None,
            error: None,
            failed_navigation: None,
            retrying: false,
            recovered_page: None,
            waiting: None,
            quote_url: None,
            link_url: None,
            attempted_url: None,
            quote: None,
            quote_error: None,
            queued: VecDeque::new(),
            internals: internals::PageInternals::default(),
        }
    }

    pub fn tab_group(&self) -> u64 {
        self.group
    }

    pub fn provider(&self) -> &BrowserTarget {
        &self.target
    }

    pub fn page_title(&self) -> Option<&str> {
        self.frame
            .as_ref()
            .and_then(|frame| frame["title"].as_str())
            .filter(|s| !s.trim().is_empty())
            .or(self.name.as_deref())
            .or(self.script_name.as_deref())
    }

    /// Identifies the current page across tab switches and changes when the page is replaced.
    pub fn run_id(&self) -> u64 {
        self.run
    }

    pub fn script_active(&self) -> bool {
        self.script
    }
    pub fn user_action_required(&self) -> bool {
        matches!(self.held, Some(Held::Handoff(_)))
    }
    pub fn manual_ready(&self) -> bool {
        self.manual && self.agent_request.is_none()
    }

    /// Refreshing a preview cannot invalidate manual input or delay handing control back.
    pub fn resume_ready(&self) -> bool {
        self.manual_ready() && !self.waiting.is_some_and(|(_, mutating)| mutating) && !self.queued.iter().any(changes_page)
    }

    pub fn can_retry_navigation(&self) -> bool {
        self.failed_navigation.is_some() && !self.script && !self.pending()
    }

    pub fn pending(&self) -> bool {
        self.waiting.is_some()
    }
}

fn changes_page(action: &BrowserPaneAction) -> bool {
    !matches!(
        action,
        BrowserPaneAction::Open
            | BrowserPaneAction::Frame
            | BrowserPaneAction::Resize { .. }
            | BrowserPaneAction::Quote { .. }
            | BrowserPaneAction::LinkAt { .. }
            | BrowserPaneAction::Inspect { .. }
    )
}

impl Session {
    /// Only a visible desktop chat can bring its script-driven page to the foreground.
    pub fn watch_browser_chat(&mut self, chat: Option<&str>) {
        self.ai.assistant.browser_ui_attached = true;
        if self.ai.assistant.visible_browser_chat.as_deref() != chat {
            self.ai.assistant.visible_browser_chat = chat.map(str::to_owned);
        }
    }

    pub fn take_browser_reveal(&mut self, chat: &str) -> bool {
        let handoff = self.browser_pages(chat).find(|p| p.reveal && p.user_action_required()).map(BrowserPane::run_id);
        if let Some(run) = handoff {
            return self.ai.assistant.panes.by_id_mut(chat, run).is_some_and(|p| std::mem::take(&mut p.reveal));
        }
        self.ai.assistant.panes.get_mut(chat).is_some_and(|p| std::mem::take(&mut p.reveal))
    }

    /// Take one requested passage for the named chat's editable composer.
    pub fn take_browser_quote(&mut self, chat: &str) -> Option<String> {
        self.ai.assistant.panes.get_mut(chat)?.quote.take()
    }

    pub fn assistant_browser_pane(&self, chat: &str) -> Option<&BrowserPane> {
        self.ai.assistant.panes.get(chat)
    }

    pub fn browser_pages(&self, chat: &str) -> impl Iterator<Item = &BrowserPane> {
        self.ai.assistant.panes.iter().filter(move |(owner, _)| owner.as_str() == chat).map(|(_, pane)| pane)
    }

    /// Chat owners of pages that have reached a human handoff. A chat can own several pages.
    pub fn browser_handoff_chats(&self) -> impl Iterator<Item = &str> {
        self.ai.assistant.panes.iter().filter(|(_, page)| page.user_action_required()).map(|(owner, _)| owner.as_str())
    }

    pub(crate) fn close_browser_pane(&mut self, chat: &str) {
        let runs: Vec<_> = self.browser_pages(chat).map(BrowserPane::run_id).collect();
        for run in runs {
            self.close_browser_page(chat, run);
        }
    }

    pub(in crate::session::ai::assistant) fn close_browser_page(&mut self, chat: &str, run: u64) {
        if let Some(pane) = self.ai.assistant.panes.remove(chat, run) {
            if pane.script {
                self.browser_was_closed(pane.run);
            }
            self.ai.assistant.browser_grants.remove(&pane.run);
            self.jobs.push(Job::Ai { work: AiWork::CloseBrowser { run: pane.run } });
            let id = match pane.held {
                Some(Held::Handoff(id) | Held::Deferred(id, _) | Held::Dispatched(id, _)) => Some(id),
                None => pane.agent_request,
            };
            if let Some(id) = id {
                self.script_browser_came(id, Err("The browser page was closed.".into()));
            }
        }
    }

    pub(crate) fn close_plugin_browsers(&mut self, names: &std::collections::BTreeSet<String>) {
        let parked: Vec<_> = self
            .ai
            .assistant
            .panes
            .iter()
            .filter(|(_, p)| p.sharing.is_some() && p.script_name.as_ref().is_some_and(|name| names.contains(name)))
            .map(|(chat, p)| (chat.clone(), p.run))
            .collect();
        for (chat, run) in parked {
            self.close_browser_page(&chat, run);
        }
        let runs: Vec<_> = self.ai.assistant.browser_grants.iter().filter(|(_, (name, _))| names.contains(name)).map(|(run, _)| *run).collect();
        for run in runs {
            let owner = self.ai.assistant.panes.iter().find(|(_, p)| p.run == run).map(|(c, _)| c.clone());
            if let Some(chat) = owner {
                self.close_browser_page(&chat, run);
                continue;
            }
            self.ai.assistant.browser_grants.remove(&run);
            self.jobs.push(Job::Ai { work: AiWork::CloseBrowser { run } });
        }
    }

    pub(crate) fn close_browser_panes(&mut self) {
        for chat in self.ai.assistant.chrome_tabs.keys().cloned().collect::<Vec<_>>() {
            self.disconnect_chrome(&chat);
        }
        for (chat, run) in self.ai.assistant.panes.iter().map(|(c, p)| (c.clone(), p.run)).collect::<Vec<_>>() {
            self.close_browser_page(&chat, run);
        }
    }

    /// Show the first approved script's page in its chat. A later script gets its own page.
    pub(crate) fn show_browser_script(&mut self, chat: &str, run: u64, target: BrowserTarget, first: bool, name: &str, share: bool) {
        if !first
            || self.ai.assistant.panes.by_id(chat, run).is_some()
            || (!share && self.ai.assistant.visible_browser_chat.is_none())
            || self.ai.assistant.panes.len() >= mailcraft_model::job::BROWSER_RUNS_MOST
        {
            return;
        }
        let reveal = self.ai.assistant.visible_browser_chat.as_deref() == Some(chat) && self.assistant_browser_pane(chat).is_none();
        let pane = BrowserPane::new(run, target, Some(name.to_owned()), reveal);
        self.ai.assistant.panes.insert(chat, pane, false);
    }

    pub(in crate::session::ai) fn remember_failed_navigation(&mut self, chat: &str, run: u64, url: &str, owner: Option<PluginScope>) {
        if let Some(pane) = self.ai.assistant.panes.by_id_mut(chat, run) {
            pane.failed_navigation = Some((url.to_owned(), owner));
        }
    }

    fn retry_browser_navigation(&mut self, chat: &str) -> CmdResult {
        let pane = self
            .assistant_browser_pane(chat)
            .filter(|p| p.can_retry_navigation())
            .ok_or_else(|| CmdError::Disabled("No failed navigation to retry.".into()))?;
        let (url, original_owner) = pane.failed_navigation.clone().ok_or_else(|| CmdError::Disabled("No browser URL to retry.".into()))?;
        let script = pane.script_name.as_deref().unwrap_or_default();
        let owner = self.ai.assistant.chat(chat).ok_or_else(|| CmdError::Disabled("This chat is unavailable.".into()))?;
        if self.script_owner(script)? != original_owner {
            return Err(CmdError::Disabled("The script's plugin or permissions changed since this lookup.".into()));
        }
        let profile = self.assistant_profile(owner)?;
        if !profile.scripts {
            return Err(CmdError::Disabled("Scripts are disabled for this model.".into()));
        }
        self.kept_web_permission(owner, &profile, script).map_err(|why| CmdError::Disabled(why.into()))?;
        // Reuse the ordinary navigation checks and the original run's plugin network policy.
        let result = self.browser_pane_command(&json!({"chat":chat,"action":"navigate","url":url}))?;
        if let Some(pane) = self.ai.assistant.panes.get_mut(chat) {
            pane.retrying = true;
        }
        Ok(result)
    }

    pub(crate) fn pane_holds_finished_script(&mut self, run: u64) -> bool {
        if let Some(pane) = self.ai.assistant.panes.values_mut().find(|p| p.run == run) {
            pane.script = false;
            return true;
        }
        false
    }

    pub(crate) fn browser_pane_command(&mut self, v: &Value) -> CmdResult {
        let chat = p::req_str(v, "chat")?;
        if chat.len() > 128 {
            return Err(CmdError::Params("invalid chat".into()));
        }
        let name = p::req_str(v, "action")?;
        let requested = v.get("page").map(|page| page.as_u64().ok_or_else(|| CmdError::Params("invalid browser page".into()))).transpose()?;
        let active = self.ai.assistant.panes.active(chat);
        if let Some(page) = requested {
            if self.ai.assistant.panes.by_id(chat, page).is_none() {
                return Err(CmdError::Disabled("This browser tab is closed or belongs to another chat.".into()));
            }
            if name == "focusTab" {
                self.ai.assistant.panes.select(chat, page);
                return Ok(json!({"page":page}));
            }
            if name == "close" {
                self.close_browser_page(chat, page);
                return Ok(json!({"open":self.assistant_browser_pane(chat).is_some()}));
            }
            if active != Some(page) {
                return Err(CmdError::Disabled("The selected browser tab changed.".into()));
            }
        }
        if name == "retryCapacity" {
            let pane = self
                .assistant_browser_pane(chat)
                .filter(|p| p.error.as_deref() == Some(mailcraft_model::job::BrowserResult::AT_CAPACITY))
                .ok_or_else(|| CmdError::Disabled("This page has no browser allocation to retry.".into()))?;
            let request = if let Some(url) = &pane.attempted_url {
                json!({"chat":chat,"page":pane.run,"action":"navigate","url":url})
            } else {
                json!({"chat":chat,"page":pane.run,"action":"open"})
            };
            return self.browser_pane_command(&request);
        }
        if name == "retryNavigation" {
            return self.retry_browser_navigation(chat);
        }
        if matches!(name, "takeControl" | "resume") {
            return self.browser_control(chat, name == "resume");
        }
        if name == "inspect" {
            let on = p::bool(v, "on").ok_or_else(|| CmdError::Params("on must be true or false".into()))?;
            return self.inspect_browser(chat, on);
        }
        if name == "revoke" {
            return self.revoke_browser_page(chat);
        }
        if name == "close" {
            if let Some(page) = active {
                self.close_browser_page(chat, page);
            }
            return Ok(json!({"open":self.assistant_browser_pane(chat).is_some()}));
        }
        if !self.prefs.ai.script_web_enabled || self.prefs.ai.active_browser_endpoint().is_none() {
            self.close_browser_pane(chat);
            return Err(CmdError::Disabled("Enable browser and internet access in AI settings".into()));
        }
        let fields = v.as_object().ok_or_else(|| CmdError::Params("invalid browser action".into()))?;
        if fields.len() > 7 || fields.values().any(|v| v.as_str().is_some_and(|s| s.len() > 65536) || v.is_array() || v.is_object()) {
            return Err(CmdError::Params("invalid browser action".into()));
        }
        let mut args = fields.clone();
        args.remove("chat");
        args.remove("page");
        let new_tab = name == "newTab";
        if new_tab {
            args.insert("action".to_owned(), json!(if args.contains_key("url") { "navigate" } else { "open" }));
        }
        let action: BrowserPaneAction = serde_json::from_value(Value::Object(args)).map_err(|_| CmdError::Params("invalid browser action".into()))?;
        if let BrowserPaneAction::Quote { url } | BrowserPaneAction::LinkAt { url, .. } = &action
            && (url.is_empty()
                || url.len() > 8192
                || self.assistant_browser_pane(chat).and_then(|p| p.frame.as_ref()).and_then(|frame| frame["url"].as_str()) != Some(url))
        {
            return Err(CmdError::Params("the displayed page changed".into()));
        }
        if let BrowserPaneAction::Navigate { url } = &action {
            let host = ScriptHttp::https_host(url)
                .filter(|_| url.len() <= 8192 && !url.bytes().any(|b| b.is_ascii_control() || b == b'\\'))
                .ok_or_else(|| CmdError::Params("give a valid HTTPS browser URL".into()))?;
            if ScriptHttp::host_blocked(host, &self.prefs.ai.script_blocked_hosts) {
                return Err(CmdError::Disabled("browser domain is blocked".into()));
            }
        }
        if new_tab || active.is_none() {
            if !new_tab && !matches!(action, BrowserPaneAction::Open) {
                return Err(CmdError::Disabled("open this chat's browser first".into()));
            }
            if self.ai.assistant.panes.len() >= mailcraft_model::job::BROWSER_RUNS_MOST {
                return Err(CmdError::Disabled("close another browser pane first".into()));
            }
            let current = self.assistant_chat(chat)?;
            if current.started_by_mail {
                return Err(CmdError::Disabled("mail-triggered chats cannot browse".into()));
            }
            let (alternate, pinned) = (current.alternate_browser, current.browser_override.clone());
            let active = if new_tab { None } else { self.active_script_browser(chat) };
            let (run, target, script_name, agent_request) = match active {
                Some((run, target, name, request)) => (run, target, Some(name), request),
                None => {
                    let configured =
                        self.prefs.ai.browser_for_selection(alternate, pinned).ok_or_else(|| {
                            CmdError::Disabled("the selected browser is unavailable; choose a configured browser for this chat".into())
                        })?;
                    if configured == BrowserTarget::ChromeTab {
                        return Err(CmdError::Disabled("Chrome shows its own pages.".into()));
                    }
                    if let BrowserTarget::Mcp(name) = configured {
                        return Err(CmdError::Disabled(format!(
                            "MCP server {name} provides tools only. Choose CEF or agent-browser for a private page."
                        )));
                    }
                    (self.ai.next_id(), configured, None, None)
                }
            };
            let mut pane = BrowserPane::new(run, target, script_name, false);
            pane.agent_request = agent_request;
            self.ai.assistant.panes.insert(chat, pane, true);
        }
        if let Some(pane) = self.ai.assistant.panes.get_mut(chat)
            && changes_page(&action)
            && pane.script
        {
            if !pane.manual_ready() {
                return Err(CmdError::Disabled("Take control and wait for the current browser action to finish.".into()));
            }
            pane.changed = true;
        }
        if let Some(pane) = self.ai.assistant.panes.get_mut(chat)
            && pane.pending()
        {
            if !matches!(action, BrowserPaneAction::Open | BrowserPaneAction::Frame) {
                if pane.queued.len() >= 32 {
                    return Err(CmdError::Disabled("browser is busy".into()));
                }
                pane.queued.push_back(action);
            }
        } else {
            if let Some(run) = self.ai.assistant.panes.active(chat) {
                self.send_pane_action(chat, run, action);
            }
        }
        Ok(json!({"open":true,"pending":true,"page":self.ai.assistant.panes.active(chat)}))
    }

    pub(in crate::session::ai) fn dispatch_script_browser(&mut self, chat: &str, run: u64, id: u64, work: AiWork) {
        if let Some(pane) = self.ai.assistant.panes.by_id_mut(chat, run) {
            if pane.manual {
                pane.held = Some(Held::Deferred(id, Box::new(work)));
                return;
            }
            pane.agent_request = Some(id);
        }
        self.jobs.push(Job::Ai { work });
    }

    pub(in crate::session::ai) fn hold_browser_reply(&mut self, id: u64, result: Result<Value, String>) -> Option<Result<Value, String>> {
        if let Some(pane) = self.ai.assistant.panes.values_mut().find(|p| p.agent_request == Some(id)) {
            pane.agent_request = None;
            if pane.manual && result.is_ok() {
                pane.held = Some(Held::Dispatched(id, result));
                return None;
            }
        }
        Some(result)
    }

    pub(in crate::session::ai) fn browser_handoff(&mut self, id: u64) {
        self.hand_over_browser_step(id);
        let Some((chat, run, target, name)) = self.browser_handoff_owner(id) else { return };
        if !self.ai.assistant.browser_ui_attached {
            // An opted-in session can own a page even on a headless host. Drop its pane
            // so settling the waiting script also closes the worker and its private profile.
            if self.ai.assistant.panes.by_id(&chat, run).is_some() {
                self.ai.assistant.panes.remove(&chat, run);
            }
        } else if self.ai.assistant.panes.by_id(&chat, run).is_none() {
            // A scheduled script may first need its person while the main window shows mail.
            self.show_browser_script(&chat, run, target, true, &name, true);
        }
        if let Some(pane) = self.ai.assistant.panes.by_id_mut(&chat, run).filter(|pane| pane.script) {
            pane.agent_request = None;
            if !pane.manual {
                pane.manual_since = self.clock.now;
            }
            pane.manual = true;
            pane.reveal = true;
            pane.held = Some(Held::Handoff(id));
        } else {
            // Headless runs and a chat at the pane limit cannot wait on an invisible prompt.
            self.script_browser_came(id, Err("User action required. Run this script with its browser pane available.".into()));
        }
    }

    fn browser_control(&mut self, chat: &str, resume: bool) -> CmdResult {
        let pane = self.ai.assistant.panes.get_mut(chat).ok_or_else(|| CmdError::Disabled("This chat has no browser page.".into()))?;
        if !pane.script {
            return Err(CmdError::Disabled("No script is using this page.".into()));
        }
        if !resume {
            if !pane.manual {
                pane.manual_since = self.clock.now;
            }
            pane.manual = true;
            return Ok(json!({"paused":true,"ready":pane.manual_ready()}));
        }
        if !pane.resume_ready() {
            return Err(CmdError::Disabled("Wait for manual browser actions to finish before resuming.".into()));
        }
        pane.manual = false;
        let elapsed = self.clock.now.saturating_sub(pane.manual_since).max(0);
        let run = pane.run;
        let changed = std::mem::take(&mut pane.changed);
        let held = pane.held.take();
        if let Some(Held::Deferred(id, _)) = &held
            && !changed
        {
            pane.agent_request = Some(*id);
        }
        self.extend_browser_pause(run, elapsed);
        match held {
            Some(Held::Handoff(id)) => self.script_browser_came(id, Ok(Value::Null)),
            Some(Held::Dispatched(id, result)) => self.script_browser_came(id, result),
            Some(Held::Deferred(id, _)) if changed => {
                self.script_browser_came(id, Err("The page changed during manual control. The pending script action was cancelled.".into()))
            }
            Some(Held::Deferred(_, work)) => {
                self.jobs.push(Job::Ai { work: *work });
            }
            None => {}
        }
        Ok(json!({"paused":false}))
    }

    fn open_page_link(&mut self, chat: &str, source: u64, url: &str) -> CmdResult {
        let host = ScriptHttp::https_host(url)
            .filter(|_| url.len() <= 8192 && !url.bytes().any(|b| b.is_ascii_control() || b == b'\\'))
            .ok_or_else(|| CmdError::Params("Choose a valid HTTPS link.".into()))?;
        let grant = self.ai.assistant.browser_grants.get(&source).cloned();
        let policy = mailcraft_model::job::BrowserNetworkPolicy {
            blocked: self.prefs.ai.script_blocked_hosts.clone(),
            allowed: grant.as_ref().map(|(_, hosts)| hosts.clone()),
        };
        if !self.prefs.ai.script_web_enabled || policy.denies(host) {
            return Err(CmdError::Disabled("This browser link is blocked.".into()));
        }
        if self.ai.assistant.panes.len() >= mailcraft_model::job::BROWSER_RUNS_MOST {
            return Err(CmdError::Disabled("Close another browser tab first.".into()));
        }
        let source_page = self.ai.assistant.panes.by_id(chat, source).ok_or_else(|| CmdError::Disabled("This tab is closed.".into()))?;
        let target = source_page.target.clone();
        let sharing = source_page.sharing.clone();
        let script_name = source_page.script_name.clone();
        let active = self.ai.assistant.panes.active(chat) == Some(source);
        let run = self.ai.next_id();
        if let Some(grant) = grant {
            self.ai.assistant.browser_grants.insert(run, grant);
        }
        let mut link_page = BrowserPane::new(run, target, None, false);
        link_page.sharing = sharing;
        link_page.script_name = script_name;
        self.ai.assistant.panes.insert(chat, link_page, active);
        self.send_pane_action(chat, run, BrowserPaneAction::Navigate { url: url.to_owned() });
        Ok(json!({"page":run}))
    }

    fn send_pane_action(&mut self, chat: &str, run: u64, input: BrowserPaneAction) {
        let id = self.ai.next_id();
        if let Some(pane) = self.ai.assistant.panes.by_id_mut(chat, run) {
            pane.attempted_url = if let BrowserPaneAction::Navigate { url } = &input { Some(url.clone()) } else { None };
            pane.link_url = if let BrowserPaneAction::LinkAt { url, .. } = &input { Some(url.clone()) } else { None };
            pane.quote_url = if let BrowserPaneAction::Quote { url } = &input { Some(url.clone()) } else { None };
            if !matches!(input, BrowserPaneAction::Frame | BrowserPaneAction::Resize { .. }) {
                pane.quote_error = None;
            }
            if matches!(input, BrowserPaneAction::Inspect { .. }) {
                pane.internals.asking(id);
            }
            pane.waiting = Some((id, changes_page(&input)));
            pane.error = None;
            self.jobs.push(Job::Ai {
                work: AiWork::Browser {
                    id,
                    run: pane.run,
                    endpoint: pane.target.clone(),
                    allowed: self.ai.assistant.browser_grants.get(&pane.run).map(|(_, hosts)| hosts.clone()),
                    blocked: self.prefs.ai.script_blocked_hosts.clone(),
                    keep_open: true,
                    action: BrowserAction::Pane { input },
                    remaining_ms: 30_000,
                },
            });
        }
    }

    pub(crate) fn browser_pane_reply(&mut self, id: u64, mut result: Result<Value, String>) -> Result<(), Result<Value, String>> {
        let Some((chat, pane)) = self.ai.assistant.panes.iter_mut().find(|(_, p)| p.waiting.is_some_and(|(pending, _)| pending == id)) else {
            return Err(result);
        };
        pane.waiting = None;
        // What the browser watched for the internals panel stays there, out of the frame.
        pane.internals.came(id, result.as_mut().ok());
        if !matches!(&result,Err(why) if why==mailcraft_model::job::BrowserResult::AT_CAPACITY) {
            pane.attempted_url = None;
        }
        if matches!(&result, Err(why) if why == mailcraft_model::job::BrowserResult::SESSION_CLOSED) {
            pane.sharing = None;
        }
        let chat = chat.clone();
        let run = pane.run;
        let expected = pane.quote_url.take();
        let mut href = None;
        if let Some(source) = pane.link_url.take() {
            match result {
                Ok(value) if value["source"].as_str() == Some(&source) => {
                    href = value["href"].as_str().map(str::to_owned);
                }
                Err(why) => pane.quote_error = Some(why.chars().take(512).collect()),
                _ => pane.quote_error = Some("The displayed page changed.".into()),
            }
        } else {
            match (expected, result) {
                (Some(url), Ok(value)) => {
                    let text = value["text"].as_str().filter(|s| !s.trim().is_empty() && s.len() <= 16384 && s.encode_utf16().count() <= 4096);
                    let title = value["title"].as_str().filter(|s| s.len() <= 1024);
                    if let (Some(text), Some(title)) = (text, title)
                        && value["url"].as_str() == Some(url.as_str())
                    {
                        let lines = text.trim().lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n");
                        pane.quote = Some(format!("{lines}\n\n{}\n{url}", title.replace(['\n', '\r'], " ")));
                    } else {
                        pane.quote_error = Some("The browser could not return this selection.".into());
                    }
                }
                (Some(_), Err(error)) => pane.quote_error = Some(error.chars().take(512).collect()),
                (None, Ok(frame)) if frame.get("image").and_then(Value::as_str).is_some_and(|s| s.len() <= 8 << 20) => {
                    if pane.retrying {
                        pane.recovered_page = frame["title"]
                            .as_str()
                            .zip(
                                frame["url"]
                                    .as_str()
                                    .filter(|url| ScriptHttp::https_host(url).is_some())
                                    .and_then(|url| url.split(['?', '#']).next()),
                            )
                            .map(|(title, url)| (title.to_owned(), url.to_owned()));
                        if pane.recovered_page.is_some() {
                            pane.failed_navigation = None;
                        }
                    }
                    pane.frame = Some(frame);
                }
                (None, Ok(_)) => pane.error = Some("the browser returned an invalid frame".into()),
                (None, Err(error)) => pane.error = Some(error.chars().take(512).collect()),
            }
        }
        pane.retrying = false;
        if pane.error.is_some() {
            // Input meant for the page that failed is dropped. The panel's switch isn't input:
            // its capture state is already set, and dropped it would spin, or watch, for good.
            pane.queued.retain(|queued| matches!(queued, BrowserPaneAction::Inspect { .. }));
        }
        if let Some(action) = pane.queued.pop_front() {
            self.send_pane_action(&chat, run, action);
        }
        if let Some(url) = href
            && let Err(error) = self.open_page_link(&chat, run, &url)
            && let Some(source) = self.ai.assistant.panes.by_id_mut(&chat, run)
        {
            source.quote_error = Some(error.to_string());
        }
        Ok(())
    }
}
