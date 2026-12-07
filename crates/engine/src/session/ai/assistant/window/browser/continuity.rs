//! A shared page stays inside the chat and authority which acquired it.
use super::*;
use crate::AiProfile;
use mailcraft_store::plugins::Permissions;

#[derive(Clone, PartialEq)]
pub(in crate::session::ai::assistant) struct BrowserScope {
    pub bundle: Option<String>,
    pub grant: Option<Permissions>,
    pub profile: AiProfile,
    pub readable_accounts: Vec<String>,
    pub blocked: Vec<String>,
}

impl Session {
    pub(in crate::session::ai::assistant) fn acquire_chat_browser(
        &mut self,
        chat: &str,
        run: u64,
        target: &BrowserTarget,
        name: &str,
        scope: BrowserScope,
        page_name: &str,
    ) -> Result<u64, &'static str> {
        if !matches!(target, BrowserTarget::Cef | BrowserTarget::AgentBrowser) {
            return Err("a shared chat browser needs CEF or agent-browser");
        }
        let old_run = self.browser_pages(chat).find(|pane| pane.name.as_deref() == Some(page_name)).map(BrowserPane::run_id);
        if let Some(old) = old_run
            && let Some(pane) = self.ai.assistant.panes.by_id_mut(chat, old)
        {
            if pane.script || pane.waiting.is_some_and(|(_, changes)| changes) || !pane.queued.is_empty() {
                return Err("this chat's browser is busy");
            }
            if pane.target == *target && pane.sharing.as_ref() == Some(&scope) {
                pane.script = true;
                pane.script_name = Some(name.to_owned());
                pane.manual = false;
                pane.changed = false;
                pane.failed_navigation = None;
                pane.recovered_page = None;
                return Ok(pane.run);
            }
            // A changed authority cannot reuse its predecessor's cookies, history or DOM.
            self.close_browser_page(chat, old);
        }
        if self.ai.assistant.panes.len() >= mailcraft_model::job::BROWSER_RUNS_MOST {
            return Err("close another browser pane first");
        }
        self.show_browser_script(chat, run, target.clone(), true, name, true);
        let pane = self.ai.assistant.panes.by_id_mut(chat, run).ok_or("could not acquire this chat's browser")?;
        pane.name = Some(page_name.to_owned());
        pane.sharing = Some(scope);
        Ok(run)
    }

    pub(in crate::session::ai::assistant) fn forget_browser_sharing(&mut self, run: u64) {
        if let Some(pane) = self.ai.assistant.panes.values_mut().find(|p| p.run == run) {
            pane.sharing = None;
        }
    }

    pub(crate) fn close_shared_browsers(&mut self, profile: Option<&str>) {
        let chats: Vec<_> = self
            .ai
            .assistant
            .panes
            .iter()
            .filter(|(_, p)| p.sharing.as_ref().is_some_and(|scope| profile.is_none_or(|id| id == scope.profile.id)))
            .map(|(chat, pane)| (chat.clone(), pane.run))
            .collect();
        for (chat, run) in chats {
            self.close_browser_page(&chat, run);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_browser_and_changed_authority_never_hand_over_a_live_session() {
        let mut session = Session::open(None, mailcraft_model::dates::Clock::default());
        let scope = |bundle: &str, hosts: &[&str]| BrowserScope {
            bundle: Some(bundle.into()),
            grant: Some(Permissions { browser_hosts: hosts.iter().map(|s| s.to_string()).collect(), ..Default::default() }),
            profile: Default::default(),
            readable_accounts: vec![],
            blocked: vec![],
        };
        let target = BrowserTarget::AgentBrowser;
        let acquired = session.acquire_chat_browser("chat", 1, &target, "one", scope("alpha", &["news.test", "other.test"]), "default").unwrap();
        assert_eq!(acquired, 1);
        assert!(session.acquire_chat_browser("chat", 2, &target, "two", scope("alpha", &["news.test", "other.test"]), "default").is_err());
        assert!(session.take_jobs().is_empty());
        session.pane_holds_finished_script(1);
        let other_grant = session.acquire_chat_browser("chat", 2, &target, "two", scope("alpha", &["other.test"]), "default").unwrap();
        assert_eq!(other_grant, 2);
        assert!(session.take_jobs().iter().any(|job| matches!(job, Job::Ai { work: AiWork::CloseBrowser { run: 1 } })));
        session.pane_holds_finished_script(2);
        let other_owner = session.acquire_chat_browser("chat", 3, &target, "three", scope("beta", &["other.test"]), "default").unwrap();
        assert_eq!(other_owner, 3);
        assert!(session.take_jobs().iter().any(|job| matches!(job, Job::Ai { work: AiWork::CloseBrowser { run: 2 } })));
    }
    #[test]
    fn opening_a_result_inherits_the_source_grant_and_revocation() {
        let mut s = Session::open(None, mailcraft_model::dates::Clock::default());
        s.prefs.ai.script_web_enabled = true;
        let scope = BrowserScope {
            bundle: Some("lookup".into()),
            grant: None,
            profile: AiProfile { id: "model".into(), ..Default::default() },
            readable_accounts: vec![],
            blocked: vec![],
        };
        let source = s.ai.next_id();
        s.acquire_chat_browser("chat", source, &BrowserTarget::Cef, "lookup", scope, "source").unwrap();
        s.ai.assistant.browser_grants.insert(source, ("lookup".into(), vec!["source.example".into()]));
        assert!(s.open_page_link("chat", source, "https://elsewhere.example/file").is_err());
        let manual = s.ai.next_id();
        s.ai.assistant.panes.insert("chat", BrowserPane::new(manual, BrowserTarget::AgentBrowser, None, false), true);
        let link = s.open_page_link("chat", source, "https://source.example/file").unwrap()["page"].as_u64().unwrap();
        assert_ne!(link, source);
        assert_eq!(s.assistant_browser_pane("chat").unwrap().run_id(), manual);
        assert!(
            matches!(s.take_jobs().as_slice(),[Job::Ai{work:AiWork::Browser{run,endpoint:BrowserTarget::Cef,allowed:Some(hosts),..}}] if *run==link && hosts==&["source.example"])
        );
        s.close_shared_browsers(Some("model"));
        assert_eq!(s.browser_pages("chat").map(BrowserPane::run_id).collect::<Vec<_>>(), vec![manual]);
    }
}
