//! A local CDP fixture supplies a redirect and document before either request hits the network.
use super::*;
use mailcraft_model::base64;
use mailcraft_model::job::BrowserPaneAction;
use std::{net::TcpStream, thread, time::Duration};
use tungstenite::{Message, WebSocket};

const START: &str = "https://recovery.invalid/start";
const FINAL: &str = "https://recovery.invalid/done";

struct Fixture(WebSocket<TcpStream>);

impl Fixture {
    fn send(&mut self, request: Value) {
        self.0.send(Message::Text(request.to_string().into())).unwrap();
    }

    fn next(&mut self) -> Value {
        loop {
            let message = self.0.read().unwrap();
            if message.is_text() {
                return serde_json::from_str(message.to_text().unwrap()).unwrap();
            }
        }
    }

    fn reply(&mut self, id: u32) -> Value {
        loop {
            let event = self.next();
            if event["id"] == id {
                assert!(event.get("error").is_none(), "{event}");
                return event["result"].clone();
            }
        }
    }

    fn start(run: &BrowserRun) -> thread::JoinHandle<()> {
        Self::document(run, b"<title>Recovered fixture</title><p>Verified page content</p>")
    }

    fn attach(run: &BrowserRun, pattern: &str) -> (Self, String) {
        let address = run.owned.as_ref().map(|p| p.address).or_else(|| run.agent.as_ref().map(|a| a.address)).unwrap();
        let mut fixture = Self(super::super::connect(Some(address), Duration::from_secs(25)).unwrap());
        fixture.0.get_mut().set_read_timeout(Some(Duration::from_secs(25))).unwrap();
        let target = &run.page.as_ref().unwrap().target;
        fixture.send(json!({"id":1,"method":"Target.attachToTarget","params":{"targetId":target,"flatten":true}}));
        let session = fixture.reply(1)["sessionId"].as_str().unwrap().to_owned();
        fixture.send(
            json!({"id":2,"sessionId":session,"method":"Fetch.enable","params":{"patterns":[{"urlPattern":pattern,"resourceType":"Document"}]}}),
        );
        fixture.reply(2);
        (fixture, session)
    }

    fn document(run: &BrowserRun, document: &'static [u8]) -> thread::JoinHandle<()> {
        Self::redirect_to(run, FINAL, document)
    }

    fn redirect_to(run: &BrowserRun, destination: &'static str, document: &'static [u8]) -> thread::JoinHandle<()> {
        // Intercept both documents on this test target, including cross-origin redirects.
        let (mut fixture, session) = Self::attach(run, "*");
        thread::spawn(move || {
            for (id, url) in [(3, START), (4, destination)] {
                loop {
                    let event = fixture.next();
                    if event["method"] == "Fetch.requestPaused" {
                        assert_eq!(event["params"]["request"]["url"], url);
                        let mut params = if url == START {
                            json!({"responseCode":302,"responseHeaders":[{"name":"location","value":destination}]})
                        } else {
                            json!({"responseCode":200,"responseHeaders":[{"name":"content-type","value":"text/html"}],
                                "body":base64::encode(document)})
                        };
                        params["requestId"] = event["params"]["requestId"].clone();
                        fixture.send(json!({"id":id,"sessionId":session,"method":"Fetch.fulfillRequest","params":params}));
                        break;
                    }
                }
            }
            fixture.reply(4);
        })
    }
}

#[test]
#[ignore = "requires packaged FFmpeg-free CEF and the installed agent-browser CLI"]
fn restored_providers_recover_the_redirected_fixture_after_failed_navigation() {
    let deadline = || Instant::now() + Duration::from_secs(25);
    for target in [BrowserTarget::Cef, BrowserTarget::AgentBrowser] {
        let mut run = BrowserRun::stoppable(target, Vec::new(), Default::default());
        let nav = BrowserAction::Pane { input: BrowserPaneAction::Navigate { url: START.into() } };
        assert!(run.perform(&nav, Instant::now()).is_err());
        assert!(run.page.is_none());
        run.perform(&BrowserAction::Pane { input: BrowserPaneAction::Open }, deadline()).unwrap();
        let fixture = Fixture::start(&run);
        let recovered = run.perform(&nav, deadline()).unwrap();
        fixture.join().unwrap();
        assert_eq!(recovered["url"], FINAL);
        assert_eq!(recovered["title"], "Recovered fixture");
        let body = run.perform(&BrowserAction::Evaluate { expression: "document.body.innerText".into() }, deadline()).unwrap();
        assert_eq!(body, "Verified page content");
    }
}

/// Use the same HTTPS origin in both chats without contacting a public website.
#[test]
#[ignore = "requires packaged FFmpeg-free CEF and the installed agent-browser CLI"]
fn two_chats_retain_only_their_own_verification_cookie() {
    let deadline = || Instant::now() + Duration::from_secs(25);
    for provider in [BrowserTarget::Cef, BrowserTarget::AgentBrowser] {
        let open = || {
            let mut run = BrowserRun::stoppable(provider.clone(), vec!["blocked.invalid".to_owned()], Default::default());
            // This script opted in without ever opening a frame in the UI.
            run.keep_open();
            run.perform(&BrowserAction::Tabs {}, deadline()).unwrap();
            let fixture = Fixture::start(&run);
            run.perform(&BrowserAction::Navigate { url: START.into() }, deadline()).unwrap();
            fixture.join().unwrap();
            run
        };
        let evaluate =
            |run: &mut BrowserRun, expression: &str| run.perform(&BrowserAction::Evaluate { expression: expression.into() }, deadline()).unwrap();
        let mut original = open();
        evaluate(&mut original, "document.cookie='verification=first; Secure; SameSite=Strict; Path=/'");
        let refused = original.perform(&BrowserAction::Navigate { url: "https://blocked.invalid/".into() }, deadline()).unwrap_err();
        assert!(refused.to_string().contains("blocked"));
        assert_eq!(evaluate(&mut original, "document.cookie"), "verification=first");
        let mut other = open();
        assert_eq!(evaluate(&mut other, "document.cookie"), "");
        evaluate(&mut other, "document.cookie='verification=second; Secure; SameSite=Strict; Path=/'");
        assert_eq!(evaluate(&mut original, "document.cookie"), "verification=first");
        original.perform(&BrowserAction::Close {}, deadline()).unwrap();
        assert_eq!(evaluate(&mut other, "document.cookie"), "verification=second");
    }
}

#[test]
#[ignore = "requires packaged FFmpeg-free CEF and the installed agent-browser CLI"]
fn verification_handoff_checks_the_live_page_on_both_drivers() {
    let deadline = || Instant::now() + Duration::from_secs(25);
    for target in [BrowserTarget::Cef, BrowserTarget::AgentBrowser] {
        let mut run = BrowserRun::stoppable(target, Vec::new(), Default::default());
        run.perform(&BrowserAction::Evaluate { expression: "document.body.innerHTML='<p>Verify you are human</p>';true".into() }, deadline())
            .unwrap();
        assert!(run.perform(&BrowserAction::CheckVerification {}, deadline()).unwrap().is_null());
        let fixture = Fixture::document(
            &run,
            br#"<h1></h1><script>
            document.addEventListener('DOMContentLoaded', () => document.querySelector('h1').textContent = 'Please verify you are human.');
        </script>"#,
        );
        assert_eq!(run.perform(&BrowserAction::Navigate { url: START.into() }, deadline()).unwrap(), true);
        fixture.join().unwrap();
        let gate = Fixture::redirect_to(&run, "https://www.google.com/sorry/index?continue=fixture", b"<title>Search</title>");
        assert_eq!(run.perform(&BrowserAction::Navigate { url: START.into() }, deadline()).unwrap(), true);
        gate.join().unwrap();
        assert_eq!(run.perform(&BrowserAction::CheckVerification {}, deadline()).unwrap(), true);
        assert_eq!(run.perform(&BrowserAction::RequestHandoff {}, deadline()).unwrap(), true);
    }
}

#[test]
#[ignore = "requires packaged FFmpeg-free CEF and the installed agent-browser CLI"]
fn both_drivers_honor_the_response_backoff_before_another_chat_navigates() {
    let deadline = || Instant::now() + Duration::from_secs(25);
    for (target, url) in [(BrowserTarget::Cef, "https://pace-cef.invalid/"), (BrowserTarget::AgentBrowser, "https://pace-agent.invalid/")] {
        let mut first = BrowserRun::stoppable(target.clone(), Vec::new(), Default::default());
        let mut second = BrowserRun::stoppable(target, Vec::new(), Default::default());
        let open = BrowserAction::Pane { input: BrowserPaneAction::Open };
        first.perform(&open, deadline()).unwrap();
        second.perform(&open, deadline()).unwrap();
        let (mut fixture, session) = Fixture::attach(&first, url);
        let serve = thread::spawn(move || {
            loop {
                let event = fixture.next();
                if event["method"] == "Fetch.requestPaused" {
                    fixture.send(json!({"id":3,"sessionId":session,"method":"Fetch.fulfillRequest","params":{
                        "requestId":event["params"]["requestId"],"responseCode":429,"responseHeaders":[
                         {"name":"Retry-After","value":"30"},{"name":"Content-Type","value":"text/html"}],
                         "body":base64::encode(b"<title>Later</title>")}}));
                    fixture.reply(3);
                    break;
                }
            }
        });
        let nav = BrowserAction::Navigate { url: url.into() };
        let _result = first.perform(&nav, deadline());
        serve.join().unwrap();
        let refused = second.perform(&nav, Instant::now() + Duration::from_secs(1)).unwrap_err();
        assert!(refused.to_string().contains("backoff"), "{refused}");
    }
}

#[test]
#[ignore = "requires packaged FFmpeg-free CEF and the installed agent-browser CLI"]
fn both_drivers_submit_a_search_form_with_the_focused_enter_key() {
    for provider in [BrowserTarget::Cef, BrowserTarget::AgentBrowser] {
        let mut run = BrowserRun::stoppable(provider, Vec::new(), Default::default());
        let mut call = |args| {
            let action = BrowserAction::parse(&args).unwrap();
            run.perform(&action, Instant::now() + Duration::from_secs(25)).unwrap()
        };
        call(json!({"action":"evaluate","expression":r#"
            document.body.innerHTML='<form><label>Search <input id="query" type="search"></label></form><output></output>';
            const q = document.querySelector('input');
            window.observed = [];
            for (const kind of ['focus','click','input','keydown','keyup']) {
                q.addEventListener(kind, e => observed.push([e.type, e.key || '', e.isTrusted]));
            }
            q.form.addEventListener('submit', e => {e.preventDefault(); document.querySelector('output').textContent=q.value;});
            true"#}));
        call(json!({"action":"click","selector":"#query"}));
        assert_eq!(call(json!({"action":"evaluate","expression":"document.activeElement.id"})), "query");
        call(json!({"action":"type","selector":"#query","text":"fixture query"}));
        call(json!({"action":"press_key","key":"Enter"}));
        let result =
            call(json!({"action":"evaluate","expression":"[document.querySelector('output').textContent,document.activeElement.id,observed]"}));
        assert_eq!(
            result,
            json!([
                "fixture query",
                "query",
                [["focus", "", true], ["click", "", true], ["input", "", true], ["keydown", "Enter", true], ["keyup", "Enter", true]]
            ])
        );
    }
}

#[test]
#[ignore = "requires packaged FFmpeg-free CEF and the installed agent-browser CLI"]
fn five_fresh_sessions_per_driver_submit_each_delayed_search_once() {
    const ORIGIN: &str = "https://search-fixture.invalid";
    const FORM: &[u8] = br#"<title>Search form fixture</title><form action="/search"><label>Search <input name="q" disabled></label></form>
        <div id="cover" style="position:fixed;inset:0;background:white">Loading</div><script>
        setTimeout(()=>{const old=document.querySelector('input'); const input=old.cloneNode(); input.disabled=false; old.replaceWith(input);},60);
        setTimeout(()=>document.getElementById('cover').remove(),200);</script>"#;
    for (name, provider) in [("CEF", BrowserTarget::Cef), ("agent-browser", BrowserTarget::AgentBrowser)] {
        for i in 1..=5 {
            let mut run = BrowserRun::stoppable(provider.clone(), Vec::new(), Default::default());
            let deadline = || Instant::now() + Duration::from_secs(25);
            run.perform(&BrowserAction::Tabs {}, deadline()).unwrap();
            let (mut fixture, session) = Fixture::attach(&run, "*");
            let served = thread::spawn(move || {
                let mut queries = Vec::new();
                for id in 3..10 {
                    let event = loop {
                        let event = fixture.next();
                        if event["method"] == "Fetch.requestPaused" {
                            break event;
                        }
                    };
                    let request = &event["params"]["request"];
                    assert_eq!(request["method"], "GET");
                    let path = request["url"].as_str().unwrap().strip_prefix(ORIGIN).unwrap();
                    let body: &[u8] = match path {
                        "/" => FORM,
                        "/finished" => b"<title>Fixture finished</title>",
                        _ => {
                            queries.push(path.strip_prefix("/search?q=").unwrap().to_owned());
                            b"<title>Results</title><h1>Results</h1>"
                        }
                    };
                    fixture.send(json!({"id":id,"sessionId":session,"method":"Fetch.fulfillRequest","params":{
                        "requestId":event["params"]["requestId"],"responseCode":200,
                        "responseHeaders":[{"name":"content-type","value":"text/html"}],"body":base64::encode(body)}}));
                    if path == "/finished" {
                        fixture.reply(id);
                        return queries;
                    }
                }
                panic!("the search submitted too many requests");
            });
            let mut call = |args: Value| run.perform(&BrowserAction::parse(&args).unwrap(), deadline()).unwrap();
            let query = format!("fixture search {i}");
            call(json!({"action":"navigate","url":format!("{ORIGIN}/")}));
            call(json!({"action":"click","selector":"label input[name=q]"}));
            call(json!({"action":"type","selector":"label input[name=q]","text":query}));
            assert_eq!(call(json!({"action":"evaluate","expression":"document.activeElement.value"})), query);
            call(json!({"action":"press_key","key":"Enter"}));
            call(json!({"action":"wait_for","selector":"h1"}));
            assert_eq!(call(json!({"action":"evaluate","expression":"document.querySelector('h1').textContent"})), "Results");
            assert_eq!(call(json!({"action":"evaluate","expression":"new URL(location.href).searchParams.get('q')"})), query);
            // Observe all document requests through a final acknowledged navigation.
            call(json!({"action":"navigate","url":format!("{ORIGIN}/finished")}));
            assert_eq!(served.join().unwrap(), [format!("fixture+search+{i}")]);
            eprintln!("{name} fresh session {i} passed");
        }
    }
}
