//! Browser state for a script or retained chat tab.
use super::page::Page;
use crate::{NetError, Result};
use mailcraft_model::{
    ScriptHttp,
    job::{BrowserAction, BrowserTarget},
};
use serde_json::{Value, json};
use std::{net::SocketAddr, time::Instant};

pub struct BrowserRun {
    endpoint: BrowserTarget,
    owned: Option<super::owned::OwnedCef>,
    agent: Option<super::agent::AgentBrowser>,
    blocked: mailcraft_model::job::BrowserNetworkPolicy,
    page: Option<Page>,
    kept_open: bool,
    stop: crate::stream::stop::Stop,
}
impl BrowserRun {
    pub fn new(endpoint: SocketAddr, blocked: Vec<String>) -> Self {
        Self::stoppable(BrowserTarget::Endpoint(endpoint), blocked, crate::stream::stop::Stop::default())
    }

    pub(crate) fn stoppable(
        endpoint: BrowserTarget,
        blocked: impl Into<mailcraft_model::job::BrowserNetworkPolicy>,
        stop: crate::stream::stop::Stop,
    ) -> Self {
        Self { endpoint, blocked: blocked.into(), page: None, kept_open: false, owned: None, agent: None, stop }
    }
    pub(crate) fn keep_open(&mut self) {
        self.kept_open = true;
    }

    pub(crate) fn is_kept_open(&self) -> bool {
        self.kept_open
    }

    pub fn perform(&mut self, action: &BrowserAction, deadline: Instant) -> Result<Value> {
        if self.stop.stopped() {
            return Err(NetError::Refused("browser run stopped".into()));
        }
        self.kept_open |= matches!(action, BrowserAction::Pane { .. });
        let result = self.action(action, deadline);
        if result.is_err() && (!self.kept_open || matches!(result, Err(NetError::Closed(_)))) {
            self.page.take();
            self.owned.take();
            self.agent.take();
        }
        result
    }
    fn action(&mut self, action: &BrowserAction, deadline: Instant) -> Result<Value> {
        if matches!(action, BrowserAction::Close {}) {
            self.page.take();
            self.owned.take();
            self.agent.take();
            return Ok(Value::Null);
        }
        if let BrowserAction::Navigate { url } | BrowserAction::Pane { input: mailcraft_model::job::BrowserPaneAction::Navigate { url } } = action {
            let host = ScriptHttp::https_host(url).ok_or_else(|| NetError::Protocol("give a valid HTTPS browser URL".into()))?;
            if self.blocked.denies(host) {
                return Err(NetError::Protocol("this domain is blocked for scripts in AI settings".into()));
            }
        }
        if self.page.is_none() {
            let address = match self.endpoint {
                BrowserTarget::ChromeTab => return Err(NetError::Protocol("Chrome is used only through its chat's connection".into())),
                BrowserTarget::Mcp(_) => return Err(NetError::Protocol("MCP browser tools do not provide a private browser pane".into())),
                BrowserTarget::Endpoint(address) => address,
                BrowserTarget::AgentBrowser => {
                    let agent = super::agent::AgentBrowser::start(self.blocked.clone(), deadline, &self.stop)?;
                    let address = agent.address;
                    self.agent = Some(agent);
                    address
                }
                BrowserTarget::Cef => {
                    let browser = super::owned::OwnedCef::start(deadline, &self.stop)?;
                    let address = browser.address;
                    self.owned = Some(browser);
                    address
                }
            };
            let remaining = deadline.checked_duration_since(Instant::now()).ok_or_else(|| NetError::Protocol("browser action timed out".into()))?;
            let page = Page::open_stoppable(Some(address), self.blocked.clone(), remaining, &self.stop)?;
            if let Some(agent) = &self.agent {
                agent.action(&["tab", &page.target], deadline, &self.stop)?;
            }
            self.page = Some(page);
        }
        let page = self.page.as_mut().ok_or_else(|| NetError::Protocol("browser page unavailable".into()))?;
        let navigation_url = match action {
            BrowserAction::Navigate { url } | BrowserAction::Pane { input: mailcraft_model::job::BrowserPaneAction::Navigate { url } } => {
                Some(url.clone())
            }
            BrowserAction::Pane { input: mailcraft_model::job::BrowserPaneAction::Reload } => page.history_url(0, deadline)?,
            BrowserAction::Pane { input: mailcraft_model::job::BrowserPaneAction::Back } => page.history_url(-1, deadline)?,
            BrowserAction::Pane { input: mailcraft_model::job::BrowserPaneAction::Forward } => page.history_url(1, deadline)?,
            _ => None,
        };
        let navigation = match navigation_url {
            Some(url) => super::pacing::enter(&url, deadline, &self.stop)?,
            None => None,
        };
        if navigation.is_some() {
            page.watch_navigation(deadline)?;
        }
        let result = Self::dispatch(page, self.agent.as_ref(), &self.stop, action, deadline);
        if navigation.is_some() {
            let finished = page.finish_navigation(deadline);
            return result.and_then(|value| finished.map(|()| value));
        }
        result
    }

    fn dispatch(
        page: &mut Page,
        agent: Option<&super::agent::AgentBrowser>,
        stop: &crate::stream::stop::Stop,
        action: &BrowserAction,
        deadline: Instant,
    ) -> Result<Value> {
        if let Some(agent) = agent {
            use mailcraft_model::job::BrowserPaneAction as Pane;
            let words = match action {
                BrowserAction::Pane { input: Pane::Navigate { url } } | BrowserAction::Navigate { url } => Some(vec!["open", url.as_str()]),
                BrowserAction::Pane { input: Pane::Reload } => Some(vec!["reload"]),
                BrowserAction::Click { selector } => {
                    page.actionable_point(selector, deadline)?;
                    Some(vec!["click", "--", selector.as_str()])
                }
                _ => None,
            };
            if let Some(words) = words {
                agent.action(&words, deadline, stop)?;
                if matches!(action, BrowserAction::Navigate { .. }) {
                    return page.verification_status(deadline);
                }
                return if matches!(action, BrowserAction::Pane { .. }) { page.pane(&Pane::Frame, deadline) } else { Ok(Value::Null) };
            }
        }
        match action {
            BrowserAction::Pane { input } => return page.pane(input, deadline),
            BrowserAction::Navigate { url } => {
                page.navigate(url, deadline)?;
                return page.verification_status(deadline);
            }
            BrowserAction::RequestHandoff {} => return Ok(json!(true)),
            BrowserAction::CheckVerification {} => return page.verification_status(deadline),
            BrowserAction::Evaluate { expression } => return page.evaluate(expression, deadline),
            BrowserAction::WaitOutcome { outcomes, timeout_ms } => return page.wait_outcome(outcomes, *timeout_ms, deadline),
            BrowserAction::Snapshot {} => return page.accessible_snapshot(deadline),
            BrowserAction::ClickLabel { label } => page.click_role(None, label, deadline)?,
            BrowserAction::ReplaceLabel { label, text } => page.replace_role(None, label, text, deadline)?,
            BrowserAction::ClickRole { role, name } => page.click_role(Some(role), name, deadline)?,
            BrowserAction::ReplaceRole { role, name, text } => page.replace_role(Some(role), name, text, deadline)?,
            BrowserAction::ReadTitle {} => return page.evaluate("document.title.slice(0, 65536)", deadline),
            BrowserAction::ReadUrl {} => return page.evaluate("location.href.slice(0, 65536)", deadline),
            BrowserAction::ReadText { selector } => return page.read_element(selector, false, deadline),
            BrowserAction::ReadValue { selector } => return page.read_element(selector, true, deadline),
            BrowserAction::Click { selector } => page.click(selector, deadline)?,
            BrowserAction::Type { selector, text } => page.type_text(selector, text, deadline)?,
            BrowserAction::PressKey { key } => page.press_key(key, deadline)?,
            BrowserAction::WaitActionable { selector } => {
                page.actionable_point(selector, deadline)?;
            }
            BrowserAction::WaitFor { selector } => page.wait_for(selector, deadline)?,
            BrowserAction::Screenshot {} => return Ok(json!(page.screenshot(deadline)?)),
            BrowserAction::Tabs {} => return Ok(Value::Array(page.tabs(deadline)?)),
            BrowserAction::Close {} => {}
        }
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailcraft_model::job::BrowserPaneAction as Input;
    use std::time::Duration;

    /// Manual test of document transitions. Point this at a public HTTPS fixture with a title.
    #[test]
    #[ignore = "requires installed providers, MAILCRAFT_TEST_CEF_HELPER and MAILCRAFT_TEST_BROWSER_URL"]
    fn real_providers_navigate_between_documents_and_reload() {
        let url = std::env::var("MAILCRAFT_TEST_BROWSER_URL").expect("set the public HTTPS fixture URL");
        for target in [BrowserTarget::Cef, BrowserTarget::AgentBrowser] {
            let mut run = BrowserRun::stoppable(target.clone(), Vec::new(), Default::default());
            let mut step = 0;
            let mut action = |input| {
                step += 1;
                run.perform(&BrowserAction::Pane { input }, Instant::now() + Duration::from_secs(25))
                    .unwrap_or_else(|e| panic!("{target:?} step {step}: {e}"))
            };
            assert_eq!(action(Input::Open)["url"], "about:blank");
            let page = action(Input::Navigate { url: url.clone() });
            assert_eq!(page["url"], url);
            let title = page["title"].as_str().filter(|t| !t.is_empty()).expect("fixture has a title").to_owned();
            assert!(page["image"].as_str().unwrap().starts_with("/9j/"));
            assert_eq!(action(Input::Back)["url"], "about:blank");
            assert_eq!(action(Input::Forward)["url"], url);
            let reloaded = action(Input::Reload);
            assert_eq!(reloaded["url"], url);
            assert_eq!(reloaded["title"], title);
        }
    }

    #[test]
    #[ignore = "requires MAILCRAFT_TEST_CEF_HELPER and the installed agent-browser CLI"]
    fn semantic_actions_resolve_again_and_guard_fields_on_both_providers() {
        for provider in [BrowserTarget::Cef, BrowserTarget::AgentBrowser] {
            let mut run = BrowserRun::stoppable(provider.clone(), vec!["blocked.example".to_owned()], Default::default());
            run.keep_open();
            watches_a_local_fixtures_requests_and_console(&mut run, &provider);
            let mut call = |value: Value| run.perform(&BrowserAction::parse(&value).unwrap(), Instant::now() + Duration::from_secs(10));
            let fixture = r#"document.body.innerHTML = '<input aria-label="Search" value="old"><input id="other"><input type="password" value="sensitive-fixture"><input type="file"><button>Submit</button><button>Duplicate</button><button>Duplicate</button>'; document.querySelector("button").onpointerdown=()=>document.body.dataset.count=String(1+Number(document.body.dataset.count||0)); true"#;
            call(json!({"action":"evaluate","expression":fixture})).unwrap();
            call(json!({"action":"evaluate","expression":"const transfer=new DataTransfer();transfer.items.add(new File(['fixture'],'sensitive-filename.txt'));document.querySelector('input[type=file]').files=transfer.files;true"})).unwrap();
            let tree = call(json!({"action":"snapshot"})).unwrap();
            assert!(!tree.to_string().contains("sensitive-filename"));
            assert!(!tree.to_string().contains("sensitive-fixture"));
            assert!(tree["nodes"].as_array().unwrap().iter().any(|n| n["role"] == "textbox" && n["name"] == "Search"));
            for selector in ["input[type=password]", "input[type=file]"] {
                assert!(call(json!({"action":"read_value","selector":selector})).is_err());
            }
            let field = json!({"action":"read_value","selector":"input[aria-label]"});
            call(json!({"action":"replace_label","label":"Search","text":"new"})).unwrap();
            assert_eq!(call(field.clone()).unwrap(), "new");
            call(json!({"action":"evaluate","expression":"const f=document.querySelector('input');f.replaceWith(f.cloneNode());true"})).unwrap();
            call(json!({"action":"replace_role","role":"textbox","name":"Search","text":""})).unwrap();
            assert_eq!(call(field).unwrap(), "");
            call(json!({"action":"evaluate","expression":"const field=document.querySelector('input');field.addEventListener('beforeinput',()=>document.querySelector('#other').focus());true"})).unwrap();
            assert!(call(json!({"action":"replace_label","label":"Search","text":"wrong target"})).is_err());
            assert_eq!(call(json!({"action":"read_value","selector":"#other"})).unwrap(), "");
            assert!(call(json!({"action":"click_role","role":"button","name":"Absent"})).unwrap_err().to_string().contains("missing"));
            assert!(call(json!({"action":"click_role","role":"button","name":"Duplicate"})).unwrap_err().to_string().contains("ambiguous"));
            call(json!({"action":"click_role","role":"button","name":"Submit"})).unwrap();
            let outcomes = json!({"action":"wait_outcome","outcomes":{"submitted":"body[data-count='1']"},"timeout_ms":300});
            assert_eq!(call(outcomes.clone()).unwrap()["outcome"], "submitted");
            call(json!({"action":"evaluate","expression":"document.title='Human verification';true"})).unwrap();
            assert_eq!(call(outcomes).unwrap()["outcome"], "verification");
        }
    }

    /// The internals panel's watching, on a local fixture: its one request goes to a blocked
    /// site, so the proxy refuses it and nothing leaves this computer.
    fn watches_a_local_fixtures_requests_and_console(run: &mut BrowserRun, provider: &BrowserTarget) {
        let deadline = || Instant::now() + Duration::from_secs(10);
        let pane = |run: &mut BrowserRun, input| run.perform(&BrowserAction::Pane { input }, deadline()).unwrap();
        pane(run, Input::Open);
        assert_eq!(pane(run, Input::Inspect { on: true })["inspect"]["on"], true, "{provider:?}");
        let fixture = "console.log('fixture console', 42); console.error('fixture error'); fetch('https://blocked.example/probe?secret=private').catch(() => 0); true";
        run.perform(&BrowserAction::Evaluate { expression: fixture.into() }, deadline()).unwrap();
        let (mut network, mut console) = (Vec::new(), Vec::new());
        for _ in 0..50 {
            let frame = pane(run, Input::Frame);
            network.extend(frame["inspect"]["network"].as_array().cloned().unwrap_or_default());
            console.extend(frame["inspect"]["console"].as_array().cloned().unwrap_or_default());
            if network.iter().any(|e| e["blocked"] == true) && console.len() >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let refused = |e: &Value| e["method"] == "GET" && e["host"] == "blocked.example" && e["path"] == "/probe" && e["blocked"] == true;
        assert!(network.iter().any(refused), "{provider:?}: {network:?}");
        assert!(!format!("{network:?}").contains("private"), "a request's query stays out");
        assert!(console.iter().any(|e| e["level"] == "log" && e["text"] == "fixture console 42"), "{provider:?}: {console:?}");
        assert!(console.iter().any(|e| e["level"] == "error" && e["text"] == "fixture error"), "{provider:?}: {console:?}");
        assert!(pane(run, Input::Inspect { on: false }).get("inspect").is_none(), "closed, the panel watches nothing");
        assert!(pane(run, Input::Frame).get("inspect").is_none());
    }

    /// Requires a real Chromium installation, agent-browser and a packaged FFmpeg-free CEF.
    #[test]
    #[ignore = "requires MAILCRAFT_TEST_CEF_HELPER and the installed agent-browser CLI"]
    fn real_providers_have_independent_frames_and_interactive_pages() {
        let deadline = || Instant::now() + Duration::from_secs(25);
        let mut cef = BrowserRun::stoppable(BrowserTarget::Cef, vec!["blocked.example".into()], Default::default());
        let mut agent = BrowserRun::stoppable(BrowserTarget::AgentBrowser, vec!["blocked.example".into()], Default::default());
        for (run, title) in [(&mut cef, "CEF fixture"), (&mut agent, "Agent fixture")] {
            let call = |run: &mut BrowserRun, action| run.perform(&action, deadline()).unwrap();
            let open = call(run, BrowserAction::Pane { input: Input::Open });
            assert_eq!(open["url"], "about:blank");
            assert!(open["image"].as_str().unwrap().starts_with("/9j/"));
            let fixture = format!(
                r#"document.body.innerHTML='<button id="proof" style="position:fixed;left:0;top:0;width:100px;height:80px">Click</button>';document.querySelector('#proof').onclick=()=>document.title={};true"#,
                json!(title)
            );
            call(run, BrowserAction::Evaluate { expression: fixture });
            call(run, BrowserAction::Click { selector: "#proof".into() });
            assert_eq!(call(run, BrowserAction::ReadTitle {}), title);
            assert_eq!(call(run, BrowserAction::ReadUrl {}), "about:blank");
            assert_eq!(call(run, BrowserAction::ReadText { selector: "#proof".into() }), "Click");
            call(run,BrowserAction::Evaluate{expression:r#"const a=document.createElement('a');a.id='next-doc';a.href='https://result.example/chapter';a.style='position:fixed;left:120px;top:0;width:100px;height:50px';a.textContent='Chapter';document.body.append(a);true"#.into()});
            let link = call(run, BrowserAction::Pane { input: Input::LinkAt { x: 130, y: 10, url: "about:blank".into() } });
            assert_eq!(link["href"], "https://result.example/chapter");
            assert_eq!(link["source"], "about:blank");
            assert_eq!(call(run, BrowserAction::ReadTitle {}), title);
            assert!(
                run.perform(&BrowserAction::Pane { input: Input::LinkAt { x: 130, y: 10, url: "https://different.example/".into() } }, deadline())
                    .is_err()
            );
            // The selector exists throughout. A click must wait while disabled or covered.
            call(
                run,
                BrowserAction::Evaluate {
                    expression: r#"(() => {
                const btn = document.querySelector('#proof');
                btn.disabled = true;
                const cover = document.createElement('div');
                cover.style.cssText='position:fixed;inset:0;z-index:10';
                document.body.append(cover);
                setTimeout(() => { btn.disabled=false; }, 120);
                setTimeout(() => { cover.remove(); }, 350);
                return true;
            })()"#
                        .into(),
                },
            );
            call(run, BrowserAction::WaitFor { selector: "#proof".into() });
            call(run, BrowserAction::WaitActionable { selector: "#proof".into() });
            assert_eq!(call(run, BrowserAction::Evaluate { expression: "document.elementFromPoint(50,40).id".into() }), "proof");
            call(
                run,
                BrowserAction::Evaluate {
                    expression: r#"(() => {
                const btn = document.querySelector('#proof');
                btn.disabled = true;
                btn.onclick = () => { btn.dataset.clicked = 'yes'; };
                setTimeout(() => { btn.disabled = false; }, 200);
                return true;
            })()"#
                        .into(),
                },
            );
            call(run, BrowserAction::Click { selector: "#proof".into() });
            assert_eq!(call(run, BrowserAction::Evaluate { expression: "document.querySelector('#proof').dataset.clicked".into() }), "yes");
            let name = call(run, BrowserAction::Evaluate { expression: "document.title".into() });
            assert_eq!(name, title);
            call(run,BrowserAction::Evaluate{expression:r#"document.body.style.height='3000px';const box=document.createElement('input');box.id='field';box.style='position:fixed;left:120px;top:0;width:200px;height:60px';document.body.append(box);true"#.into()});
            call(run, BrowserAction::Pane { input: Input::Click { x: 150, y: 20 } });
            call(run, BrowserAction::Pane { input: Input::Type { text: "pilot".into() } });
            call(run, BrowserAction::Pane { input: Input::Key { key: "Backspace".into() } });
            assert_eq!(call(run, BrowserAction::ReadValue { selector: "#field".into() }), "pilo");
            call(run, BrowserAction::Pane { input: Input::Wheel { x: 500, y: 300, dx: 0, dy: 400 } });
            assert_eq!(call(run,BrowserAction::Evaluate{
                expression:"new Promise(resolve=>{const end=performance.now()+2000;function check(){if(scrollY>0||performance.now()>end)resolve(scrollY>0);else setTimeout(check,30)}check()})".into()
            }),true);
            call(run,BrowserAction::Evaluate{expression:r#"document.body.innerHTML='<p style="position:fixed;left:8px;top:8px;margin:0;font:16px monospace">Select this passage</p>';location.hash='selection';true"#.into()});
            let drag = call(run, BrowserAction::Pane { input: Input::Drag { x: 8, y: 15, to_x: 80, to_y: 15 } });
            let address = drag["url"].as_str().unwrap().to_owned();
            let quote = call(run, BrowserAction::Pane { input: Input::Quote { url: address.clone() } });
            assert!(quote["text"].as_str().unwrap().starts_with("Select"));
            assert_eq!(quote["title"], title);
            assert_eq!(quote["url"], address);
            call(run, BrowserAction::Pane { input: Input::ExtendSelection { forward: true } });
            let extended = call(run, BrowserAction::Pane { input: Input::Quote { url: address } });
            assert!(extended["text"].as_str().unwrap().len() > quote["text"].as_str().unwrap().len());
            let sized = call(run, BrowserAction::Pane { input: Input::Resize { width: 640, height: 480 } });
            assert_eq!((sized["width"].as_u64(), sized["height"].as_u64()), (Some(640), Some(480)));
            call(run, BrowserAction::Evaluate { expression: "history.pushState({},'', '#second');true".into() });
            let frame = call(run, BrowserAction::Pane { input: Input::Frame });
            assert_eq!(frame["canBack"], true);
            call(run, BrowserAction::Pane { input: Input::Back });
            let frame = call(run, BrowserAction::Pane { input: Input::Frame });
            assert_eq!(frame["canForward"], true);
        }
        assert!(cef.perform(&BrowserAction::Pane { input: Input::Navigate { url: "https://blocked.example/".into() } }, deadline()).is_err());
        cef.perform(&BrowserAction::Close {}, deadline()).unwrap();
        assert_eq!(agent.perform(&BrowserAction::Evaluate { expression: "document.title".into() }, deadline()).unwrap(), "Agent fixture");
        agent.perform(&BrowserAction::Close {}, deadline()).unwrap();
    }
}

#[cfg(test)]
mod recovery;
