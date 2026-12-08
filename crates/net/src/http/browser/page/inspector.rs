//! The page's requests and console for the internals panel, watched only while it is open.
//! What the page sends here is hostile: every field is capped and nothing is trusted to be
//! well formed. Entries stay in this process's memory: never logged, saved or given to a model.
use std::collections::VecDeque;

use mailcraft_model::job::BrowserNetworkPolicy;
use serde_json::{Value, json};

/// The most requests and console messages kept for a page.
pub(crate) const ENTRIES_MOST: usize = 200;
/// The longest method, host, path or level, in characters.
const FIELD_MOST: usize = 512;
/// The longest console message, in characters.
const TEXT_MOST: usize = 2_000;
/// The longest request ID Chromium gives that is matched against later events.
const ID_MOST: usize = 128;
/// The most console arguments joined into one message.
const ARGS_MOST: usize = 16;

struct Request {
    seq: u64,
    id: String,
    method: String,
    host: String,
    path: String,
    status: Option<u16>,
    size: Option<u64>,
    failed: bool,
    blocked: bool,
    changed: bool,
}

impl Request {
    fn json(&self) -> Value {
        json!({"seq":self.seq,"method":self.method,"host":self.host,"path":self.path,"status":self.status,
               "size":self.size,"failed":self.failed,"blocked":self.blocked})
    }
}

pub(super) struct Inspector {
    on: bool,
    policy: BrowserNetworkPolicy,
    next: u64,
    requests: VecDeque<Request>,
    console: VecDeque<Value>,
}

impl Inspector {
    pub(super) fn new(policy: BrowserNetworkPolicy) -> Self {
        Self { on: false, policy, next: 0, requests: VecDeque::new(), console: VecDeque::new() }
    }

    pub(super) fn is_on(&self) -> bool {
        self.on
    }

    /// Turning it off forgets what was watched; turning it on starts again from nothing.
    pub(super) fn set(&mut self, on: bool) {
        self.on = on;
        self.requests.clear();
        self.console.clear();
    }

    /// Take what changed since the last frame. `None` while the panel is closed.
    pub(super) fn take(&mut self) -> Option<Value> {
        if !self.on {
            return None;
        }
        let network: Vec<Value> = self.requests.iter_mut().filter_map(|r| std::mem::take(&mut r.changed).then(|| r.json())).collect();
        let console: Vec<Value> = self.console.drain(..).collect();
        Some(json!({"on":true,"network":network,"console":console}))
    }

    pub(super) fn observe(&mut self, event: &Value, session: &str) {
        if !self.on || event["sessionId"].as_str() != Some(session) {
            return;
        }
        let params = &event["params"];
        match event["method"].as_str() {
            Some("Network.requestWillBeSent") => self.request(params),
            Some("Network.responseReceived") => {
                let status = status(&params["response"]["status"]);
                if let Some(request) = find(&mut self.requests, params) {
                    request.status = status;
                    request.changed = true;
                }
            }
            Some("Network.loadingFinished") => {
                let size = params["encodedDataLength"].as_f64().filter(|n| n.is_finite() && *n >= 0.0).map(|n| n.min(u64::MAX as f64) as u64);
                if let Some(request) = find(&mut self.requests, params) {
                    request.size = size;
                    request.changed = true;
                }
            }
            Some("Network.loadingFailed") => {
                // Blocked: by the browser itself, or by the sites the page may reach, which
                // MailCraft's proxy refuses (a failure elsewhere, say a name that doesn't
                // resolve, is only failed).
                let by_browser = params["blockedReason"].as_str().is_some_and(|r| !r.is_empty());
                if let Some(request) = find(&mut self.requests, params) {
                    request.failed = true;
                    request.blocked = by_browser || refused_by_proxy(&self.policy, &request.host);
                    request.changed = true;
                }
            }
            Some("Runtime.consoleAPICalled") => {
                let args = params["args"].as_array().map(Vec::as_slice).unwrap_or_default();
                let text = args.iter().take(ARGS_MOST).map(argument).collect::<Vec<_>>().join(" ");
                self.say(params["type"].as_str().unwrap_or("log"), &text);
            }
            Some("Runtime.exceptionThrown") => {
                let details = &params["exceptionDetails"];
                let text = details["exception"]["description"].as_str().or(details["text"].as_str()).unwrap_or_default();
                self.say("error", text);
            }
            Some("Log.entryAdded") => {
                let entry = &params["entry"];
                self.say(entry["level"].as_str().unwrap_or("info"), entry["text"].as_str().unwrap_or_default());
            }
            _ => {}
        }
    }

    fn request(&mut self, params: &Value) {
        let Some(id) = params["requestId"].as_str().filter(|id| !id.is_empty() && id.len() <= ID_MOST) else { return };
        // A redirect reuses the request ID: the hop before it ends with the redirect's status.
        let redirect = status(&params["redirectResponse"]["status"]);
        if let Some(previous) = find(&mut self.requests, params) {
            if redirect.is_some() {
                previous.status = redirect;
                previous.changed = true;
            }
            previous.id.clear();
        }
        let url = params["request"]["url"].as_str().unwrap_or_default();
        let (host, path) = split_url(url);
        let method = clean(params["request"]["method"].as_str().unwrap_or_default(), FIELD_MOST);
        self.next = self.next.saturating_add(1);
        if self.requests.len() >= ENTRIES_MOST {
            self.requests.pop_front();
        }
        self.requests.push_back(Request {
            seq: self.next,
            id: id.to_owned(),
            method,
            host,
            path,
            status: None,
            size: None,
            failed: false,
            blocked: false,
            changed: true,
        });
    }

    fn say(&mut self, level: &str, text: &str) {
        if self.console.len() >= ENTRIES_MOST {
            self.console.pop_front();
        }
        self.console.push_back(json!({"level":clean(level, FIELD_MOST),"text":clean(text, TEXT_MOST)}));
    }
}

fn find<'a>(requests: &'a mut VecDeque<Request>, params: &Value) -> Option<&'a mut Request> {
    let id = params["requestId"].as_str().filter(|id| !id.is_empty())?;
    requests.iter_mut().rev().find(|r| r.id == id)
}

/// Whether the proxy refuses `host`: a site the policy blocks, or an address not on the internet.
fn refused_by_proxy(policy: &BrowserNetworkPolicy, host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    let literal = host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>();
    policy.denies(host) || literal.is_ok_and(|ip| !crate::stream::is_public(ip))
}

fn status(value: &Value) -> Option<u16> {
    value.as_f64().filter(|n| (0.0..=999.0).contains(n)).map(|n| n as u16)
}

/// One console argument as a person reads it: a string as it is, anything else described.
fn argument(value: &Value) -> String {
    match &value["value"] {
        Value::String(text) => clean(text, TEXT_MOST),
        Value::Null => clean(value["description"].as_str().or(value["type"].as_str()).unwrap_or_default(), TEXT_MOST),
        other => clean(&other.to_string(), TEXT_MOST),
    }
}

/// The host and path of a request, never its query, fragment or credentials.
pub(super) fn split_url(url: &str) -> (String, String) {
    let Some((scheme, rest)) = url.split_once("://") else {
        // data:, blob: and the like: their scheme alone says what they are.
        let scheme = url.split(':').next().unwrap_or_default();
        return (String::new(), clean(&format!("{scheme}:"), FIELD_MOST));
    };
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = rest.find('/').map_or((rest, "/"), |at| rest.split_at(at));
    let authority = authority.rsplit('@').next().unwrap_or_default();
    let host = if authority.starts_with('[') {
        authority.split_inclusive(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    let path = if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") { path.to_owned() } else { format!("{scheme}:{path}") };
    (clean(&host.to_ascii_lowercase(), FIELD_MOST), clean(&path, FIELD_MOST))
}

/// At most `most` characters, with control characters as spaces.
fn clean(text: &str, most: usize) -> String {
    text.chars().take(most).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watching() -> Inspector {
        let mut inspector = Inspector::new(vec!["blocked.example".to_owned()].into());
        inspector.set(true);
        inspector
    }

    fn event(method: &str, params: Value) -> Value {
        json!({"sessionId":"page","method":method,"params":params})
    }

    #[test]
    fn requests_keep_host_and_path_and_drop_queries_and_credentials() {
        assert_eq!(split_url("https://user:secret@Example.TEST:8443/a/b?token=private#frag"), ("example.test".into(), "/a/b".into()));
        assert_eq!(split_url("https://example.test"), ("example.test".into(), "/".into()));
        assert_eq!(split_url("data:text/plain,private"), (String::new(), "data:".into()));
        assert_eq!(split_url("https://[::1]:443/x"), ("[::1]".into(), "/x".into()));
        assert_eq!(split_url(""), (String::new(), ":".into()));
    }

    #[test]
    fn a_request_follows_its_events_and_a_blocked_host_is_marked() {
        let mut inspector = watching();
        let sent = |id: &str, url: &str| event("Network.requestWillBeSent", json!({"requestId":id,"request":{"url":url,"method":"GET"}}));
        inspector.observe(&sent("1", "https://site.example/page?q=private"), "page");
        inspector.observe(&event("Network.responseReceived", json!({"requestId":"1","response":{"status":200}})), "page");
        inspector.observe(&event("Network.loadingFinished", json!({"requestId":"1","encodedDataLength":1234.0})), "page");
        inspector.observe(&sent("2", "https://blocked.example/x"), "page");
        inspector.observe(&event("Network.loadingFailed", json!({"requestId":"2","errorText":"net::ERR_FAILED"})), "page");
        inspector.observe(&sent("3", "https://elsewhere.example/"), "other-session");
        let failed = |id: &str| event("Network.loadingFailed", json!({"requestId":id,"errorText":"net::ERR_TUNNEL_CONNECTION_FAILED"}));
        inspector.observe(&sent("4", "http://127.0.0.1:8080/local"), "page");
        inspector.observe(&failed("4"), "page");
        inspector.observe(&sent("5", "https://unresolved.example/"), "page");
        inspector.observe(&failed("5"), "page");
        let delta = inspector.take().unwrap();
        let network = delta["network"].as_array().unwrap();
        assert_eq!(network.len(), 4);
        assert_eq!(
            network[0],
            json!({"seq":1,"method":"GET","host":"site.example","path":"/page","status":200,"size":1234,"failed":false,"blocked":false})
        );
        let marks = |n: usize| (network[n]["blocked"].as_bool(), network[n]["failed"].as_bool());
        assert_eq!(marks(1), (Some(true), Some(true)));
        assert_eq!(marks(2), (Some(true), Some(true)), "the proxy refuses an address off the internet");
        assert_eq!(marks(3), (Some(false), Some(true)), "a name that doesn't resolve only failed");
        assert!(!delta.to_string().contains("private"));
        // Only what changed comes again.
        inspector.observe(&event("Network.loadingFinished", json!({"requestId":"2","encodedDataLength":-5})), "page");
        let again = inspector.take().unwrap();
        assert_eq!(again["network"].as_array().unwrap().len(), 1);
        assert_eq!(again["network"][0]["size"], Value::Null);
    }

    #[test]
    fn lists_are_bounded_fields_capped_and_nothing_is_kept_while_closed() {
        let mut inspector = Inspector::new(BrowserNetworkPolicy::default());
        inspector.observe(&event("Runtime.consoleAPICalled", json!({"type":"log","args":[{"type":"string","value":"early"}]})), "page");
        assert!(inspector.take().is_none());
        inspector.set(true);
        let long = "x".repeat(100_000);
        for i in 0..(ENTRIES_MOST + 50) {
            let url = format!("https://site.example/{long}{i}");
            inspector.observe(&event("Network.requestWillBeSent", json!({"requestId":i.to_string(),"request":{"url":url,"method":long}})), "page");
            inspector.observe(
                &event("Runtime.consoleAPICalled", json!({"type":long,"args":[{"type":"string","value":long},{"type":"number","value":i}]})),
                "page",
            );
        }
        inspector.observe(&event("Log.entryAdded", json!({"entry":{"level":"warning","text":"line\nbreak\u{0}"}})), "page");
        inspector.observe(&event("Runtime.consoleAPICalled", json!({"type":"log","args":"not a list"})), "page");
        inspector.observe(&json!({"sessionId":"page","method":"Network.requestWillBeSent","params":null}), "page");
        let delta = inspector.take().unwrap();
        let (network, console) = (delta["network"].as_array().unwrap(), delta["console"].as_array().unwrap());
        assert_eq!((network.len(), console.len()), (ENTRIES_MOST, ENTRIES_MOST));
        assert!(network.iter().all(|r| r["path"].as_str().unwrap().chars().count() <= FIELD_MOST));
        assert!(network.iter().all(|r| r["method"].as_str().unwrap().chars().count() <= FIELD_MOST));
        assert!(console.iter().all(|c| c["text"].as_str().unwrap().chars().count() <= TEXT_MOST));
        assert!(console.iter().any(|c| c["level"] == "warning" && c["text"] == "line break "));
        assert!(console.iter().any(|c| c["text"] == ""));
        inspector.set(false);
        assert!(inspector.take().is_none());
        inspector.set(true);
        assert_eq!(inspector.take().unwrap()["console"].as_array().unwrap().len(), 0);
    }
}
