//! Native WebViews render each run in a separate profile. Their HTTPS traffic goes through
//! the same checked CONNECT proxy as the desktop browser. Android sets its proxy app-wide,
//! so simultaneous runs must share a policy. Closing the last run closes all tunnels.
use crate::outbox::Outbox;
use mailcraft_engine::model::{
    AiDone, Event, ScriptHttp,
    job::{BrowserAction, BrowserResult},
};
use mailcraft_net::http::browser::proxy::Proxy;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const MAX_RUNS: usize = 8;
pub(crate) const RESULT_BYTES: usize = 4 * 1024 * 1024;
const TIMEOUT: &str = "the phone browser run timed out";

struct Page {
    pending: Option<u64>,
    until: Instant,
}
#[derive(Default)]
pub(crate) struct Browsers {
    relay: Option<(mailcraft_engine::model::job::BrowserNetworkPolicy, Proxy)>,
    pages: BTreeMap<u64, Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reply {
    pub id: u64,
    pub run: u64,
    pub ok: bool,
    pub value: Value,
}

fn done(id: u64, result: Result<Value, String>) -> Event {
    Event::Ai { done: AiDone::Browser { id, result: BrowserResult(result) } }
}

impl Browsers {
    /// The Android proxy setting covers all profiles. Drop the old listener and native views
    /// before accepting an action under a different blocklist.
    pub fn apply_policy(&mut self, blocked: &[String], out: &Outbox) -> Vec<Event> {
        if self.relay.as_ref().is_some_and(|(active, _)| active.blocked != blocked) {
            self.drain(out, Some("the browser network policy changed"))
        } else {
            Vec::new()
        }
    }

    pub fn action(
        &mut self,
        id: u64,
        run: u64,
        blocked: impl Into<mailcraft_engine::model::job::BrowserNetworkPolicy>,
        action: BrowserAction,
        ms: u64,
        out: &Outbox,
    ) -> Option<Event> {
        let blocked = blocked.into();
        if matches!(action, BrowserAction::Close {}) {
            self.close(run, out);
            return Some(done(id, Ok(Value::Null)));
        }
        match self.dispatch(id, run, blocked, &action, ms, out) {
            Ok(()) => None,
            Err(e) => {
                self.close(run, out);
                Some(done(id, Err(e.into())))
            }
        }
    }

    fn dispatch(
        &mut self,
        id: u64,
        run: u64,
        blocked: mailcraft_engine::model::job::BrowserNetworkPolicy,
        action: &BrowserAction,
        ms: u64,
        out: &Outbox,
    ) -> Result<(), &'static str> {
        if ms == 0 {
            return Err(TIMEOUT);
        }
        if let BrowserAction::Navigate { url } = action {
            let host = ScriptHttp::https_host(url).ok_or("give a valid HTTPS browser URL")?;
            if blocked.denies(host) {
                return Err("this domain is blocked for scripts");
            }
        }
        if self.pages.len() >= MAX_RUNS && !self.pages.contains_key(&run) {
            return Err("too many active phone browsers");
        }
        if self.relay.is_none() {
            let proxy = Proxy::start_with_policy(blocked.clone()).map_err(|_| "could not start the browser network proxy")?;
            self.relay = Some((blocked.clone(), proxy));
        }
        let Some((policy, proxy)) = &self.relay else { return Err("phone browser proxy unavailable") };
        if policy != &blocked {
            return Err("the browser network policy changed");
        }
        let until = Instant::now() + Duration::from_millis(ms.min(120_000));
        let page = self.pages.entry(run).or_insert(Page { pending: None, until });
        if page.pending.is_some() {
            return Err("the phone browser is busy");
        }
        page.until = page.until.min(until);
        if page.until <= Instant::now() {
            return Err(TIMEOUT);
        }
        page.pending = Some(id);
        out.push(
            json!({"kind":"browser","id":id,"run":run,"proxyPort":proxy.address().port(),"action":action,"remainingMs":ms.min(120_000)}).to_string(),
        );
        Ok(())
    }

    pub fn close(&mut self, run: u64, out: &Outbox) {
        if self.pages.remove(&run).is_some() {
            out.push(json!({"kind":"closeBrowser","run":run}).to_string());
        }
        if self.pages.is_empty() {
            self.relay = None;
        }
    }

    pub fn reply(&mut self, r: Reply, out: &Outbox) -> Option<Event> {
        let page = self.pages.get_mut(&r.run)?;
        if page.pending != Some(r.id) {
            return None;
        }
        page.pending = None;
        let result = if page.until <= Instant::now() {
            Err(TIMEOUT.into())
        } else if r.ok {
            Ok(r.value)
        } else {
            Err("the native browser could not complete this action".into())
        };
        if result.is_err() {
            self.close(r.run, out);
        }
        Some(done(r.id, result))
    }

    pub fn revoke(&mut self, out: &Outbox) -> Vec<Event> {
        self.drain(out, Some("phone browser access was turned off"))
    }

    pub fn expire(&mut self, out: &Outbox, background: bool) -> Vec<Event> {
        self.drain(out, background.then_some("the phone browser closed in the background"))
    }

    fn drain(&mut self, out: &Outbox, reason: Option<&str>) -> Vec<Event> {
        let now = Instant::now();
        let due = self.pages.iter().filter(|(_, p)| reason.is_some() || p.until <= now).map(|(&run, p)| (run, p.pending)).collect::<Vec<_>>();
        let mut events = Vec::new();
        for (run, pending) in due {
            self.close(run, out);
            if let Some(id) = pending {
                events.push(done(id, Err(reason.unwrap_or(TIMEOUT).into())));
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_actions_belong_to_their_run_and_background_closes_all_pages() {
        let mut browsers = Browsers::default();
        let out = Outbox::default();
        for (id, run) in [(11, 1), (22, 2)] {
            assert!(browsers.action(id, run, vec![], BrowserAction::Tabs {}, 10_000, &out).is_none());
        }
        let reply = |id, run| Reply { id, run, ok: true, value: Value::Null };
        assert!(browsers.reply(reply(11, 2), &out).is_none());
        assert!(browsers.reply(reply(11, 1), &out).is_some());
        assert_eq!(browsers.expire(&out, true).len(), 1);
        assert!(browsers.relay.is_none());
        assert!(browsers.pages.is_empty());
        assert!(browsers.reply(reply(22, 2), &out).is_none());
    }

    #[test]
    fn a_new_blocklist_closes_existing_views_before_another_request() {
        let mut browsers = Browsers::default();
        let out = Outbox::default();
        assert!(browsers.action(3, 1, vec![], BrowserAction::Tabs {}, 10_000, &out).is_none());
        let stopped = browsers.apply_policy(&["example.org".into()], &out);
        assert_eq!(stopped.len(), 1);
        assert!(browsers.pages.is_empty());
        assert!(browsers.relay.is_none());
    }

    #[test]
    fn denied_domain_never_reaches_the_native_view() {
        let mut browsers = Browsers::default();
        let out = Outbox::default();
        let action = BrowserAction::Navigate { url: "https://mail.example.org/".into() };
        assert!(browsers.action(1, 1, vec!["example.org".into()], action, 1_000, &out).is_some());
        assert!(out.next(Duration::ZERO).is_none());
        assert!(browsers.relay.is_none());
    }
}
