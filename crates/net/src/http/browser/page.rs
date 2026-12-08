//! A private Chromium context owned by one debugging connection.
use std::net::{SocketAddr, TcpStream};
mod inspector;
mod interaction;
mod pane;
mod selection;
mod semantic;
#[cfg(test)]
mod tests;
mod verification;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

use crate::{NetError, Result};

fn invalid() -> NetError {
    NetError::Protocol("invalid reply from the local browser".into())
}

/// Closing the connection also disposes the context if setup or an action fails.
pub struct Page {
    socket: WebSocket<TcpStream>,
    _proxy: super::proxy::Proxy,
    context: String,
    pub(super) target: String,
    session: String,
    main_frame: String,
    next_id: u64,
    viewport_size: Option<(u32, u32)>,
    inspector: inspector::Inspector,
}

/// What watching the network asks of Chromium: no bodies are kept.
fn network_watch() -> Value {
    json!({"maxTotalBufferSize":0,"maxResourceBufferSize":0,"maxPostDataSize":0})
}

impl Page {
    pub fn open(endpoint: Option<SocketAddr>, blocked: Vec<String>, timeout: Duration) -> Result<Self> {
        Self::open_stoppable(endpoint, blocked.into(), timeout, &crate::stream::stop::Stop::default())
    }

    pub(super) fn open_stoppable(
        endpoint: Option<SocketAddr>,
        blocked: mailcraft_model::job::BrowserNetworkPolicy,
        timeout: Duration,
        stop: &crate::stream::stop::Stop,
    ) -> Result<Self> {
        let inspector = inspector::Inspector::new(blocked.clone());
        let proxy = super::proxy::Proxy::start_with_policy(blocked)?;
        let address = proxy.address();
        let deadline = Instant::now().checked_add(timeout).ok_or_else(invalid)?;
        let mut page = Self {
            socket: super::connect_stoppable(endpoint, timeout, stop)?,
            _proxy: proxy,
            context: String::new(),
            target: String::new(),
            session: String::new(),
            main_frame: String::new(),
            next_id: 0,
            viewport_size: None,
            inspector,
        };
        let context = page.call(
            "Target.createBrowserContext",
            json!({"disposeOnDetach":true, "proxyServer":format!("http://{address}"), "proxyBypassList":"<-loopback>"}),
            deadline,
        )?;
        let context = context["browserContextId"].as_str().filter(|id| !id.is_empty()).ok_or_else(invalid)?;
        let target = page.call("Target.createTarget", json!({"url":"about:blank","browserContextId":context,"background":true}), deadline)?;
        let target = target["targetId"].as_str().ok_or_else(invalid)?;
        let attached = page.call("Target.attachToTarget", json!({"targetId":target,"flatten":true}), deadline)?;
        page.session = attached["sessionId"].as_str().filter(|id| !id.is_empty()).ok_or_else(invalid)?.to_owned();
        page.context = context.to_owned();
        page.target = target.to_owned();
        Ok(page)
    }

    pub(super) fn navigate(&mut self, url: &str, deadline: Instant) -> Result<()> {
        let previous = self.document_loader(deadline)?;
        if self.navigate_request(url, deadline)? {
            self.wait_for_document(&previous, deadline)?;
        }
        Ok(())
    }

    pub(super) fn watch_navigation(&mut self, deadline: Instant) -> Result<()> {
        let tree = self.call("Page.getFrameTree", json!({}), deadline)?;
        self.main_frame = tree["frameTree"]["frame"]["id"].as_str().ok_or_else(invalid)?.to_owned();
        self.call("Network.enable", network_watch(), deadline)?;
        Ok(())
    }

    pub(super) fn finish_navigation(&mut self, deadline: Instant) -> Result<()> {
        // The agent-browser CLI uses a separate debugger connection. Drain this
        // connection's queued header events while the host's navigation permit is held.
        // An open internals panel keeps watching the network after the navigation.
        if self.inspector.is_on() {
            return self.call("Network.enable", network_watch(), deadline).map(|_| ());
        }
        self.call("Network.disable", json!({}), deadline).map(|_| ())
    }

    /// Watch the page's requests and console for the internals panel, or stop. Chromium is
    /// asked only while the panel is open, so a page sees a debugger's console only then.
    pub(super) fn inspect(&mut self, on: bool, deadline: Instant) -> Result<()> {
        if on == self.inspector.is_on() {
            return Ok(());
        }
        // Set first: enabling replays the console messages already logged.
        self.inspector.set(on);
        let domains = if on {
            [("Network.enable", network_watch()), ("Runtime.enable", json!({})), ("Log.enable", json!({}))]
        } else {
            [("Network.disable", json!({})), ("Runtime.disable", json!({})), ("Log.disable", json!({}))]
        };
        for (method, params) in domains {
            if let Err(error) = self.call(method, params, deadline) {
                self.inspector.set(false);
                return Err(error);
            }
        }
        Ok(())
    }

    fn navigate_request(&mut self, url: &str, deadline: Instant) -> Result<bool> {
        let result = self.call("Page.navigate", json!({"url":url}), deadline)?;
        if result.get("errorText").is_some() || result["isDownload"] == true || !result["frameId"].is_string() {
            return Err(NetError::Protocol("browser navigation failed".into()));
        }
        Ok(result["loaderId"].is_string())
    }

    /// Only ordinary pages in this script's context are visible to its caller.
    pub fn tabs(&mut self, deadline: Instant) -> Result<Vec<Value>> {
        let result = self.call("Target.getTargets", json!({"filter":[{"type":"page"}]}), deadline)?;
        let targets = result["targetInfos"].as_array().ok_or_else(invalid)?;
        Ok(targets
            .iter()
            .filter(|target| target["type"] == "page" && target["browserContextId"].as_str() == Some(self.context.as_str()))
            .map(|target| json!({"id":target["targetId"], "title":target["title"], "url":target["url"]}))
            .collect())
    }

    /// Return a JSON value from this page. Chromium exceptions can contain page contents.
    pub fn evaluate(&mut self, expression: &str, deadline: Instant) -> Result<Value> {
        let millis = deadline.saturating_duration_since(Instant::now()).as_millis().clamp(1, 120_000) as u64;
        let mut reply = self.call(
            "Runtime.evaluate",
            json!({
                "expression": expression, "returnByValue":true, "awaitPromise":true, "timeout":millis
            }),
            deadline,
        )?;
        if reply.get("exceptionDetails").is_some() {
            return Err(NetError::Protocol("the browser expression raised an exception".into()));
        }
        let result = reply.get_mut("result").ok_or_else(invalid)?;
        if result["type"] == "undefined" {
            return Ok(Value::Null);
        }
        result.get_mut("value").map(Value::take).ok_or_else(|| NetError::Protocol("the browser expression did not return a JSON value".into()))
    }

    /// Capture the visible viewport as base64 PNG, within the transport's response limit.
    pub fn screenshot(&mut self, deadline: Instant) -> Result<String> {
        let mut reply = self.call("Page.captureScreenshot", json!({"format":"png","captureBeyondViewport":false}), deadline)?;
        match reply.get_mut("data").map(Value::take) {
            Some(Value::String(image)) if image.starts_with("iVBORw0KGgo") => Ok(image),
            _ => Err(invalid()),
        }
    }

    fn call(&mut self, method: &str, params: Value, deadline: Instant) -> Result<Value> {
        let mut capture_attempts = 0;
        loop {
            // A renderer swap may discard an in-flight screenshot callback. Keep the
            // time budget for the whole action and allow at most two fresh captures.
            let attempt_deadline = if method == "Page.captureScreenshot" && capture_attempts < 2 {
                capture_attempts += 1;
                deadline.min(Instant::now() + Duration::from_secs(3))
            } else {
                deadline
            };
            if let Some(result) = self.exchange(method, &params, attempt_deadline, attempt_deadline < deadline)? {
                return Ok(result);
            }
            // A cross-document navigation briefly has no active renderer. Chromium's
            // response is retryable for frame reads; never replay a user's input.
            if !matches!(method, "Page.getNavigationHistory" | "Page.captureScreenshot" | "Page.getFrameTree") {
                return Err(NetError::Protocol("the browser page changed during this action".into()));
            }
            let wait = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(40));
            if wait.is_zero() {
                return Err(NetError::Protocol("the browser page did not finish changing before the deadline".into()));
            }
            std::thread::sleep(wait);
        }
    }

    fn call_once(&mut self, method: &str, params: &Value, deadline: Instant) -> Result<Option<Value>> {
        self.exchange(method, params, deadline, false)
    }

    fn exchange(&mut self, method: &str, params: &Value, deadline: Instant, retry_capture: bool) -> Result<Option<Value>> {
        let remaining = || {
            deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or_else(|| NetError::Protocol("browser action timed out".into()))
        };
        self.next_id = self.next_id.checked_add(1).ok_or_else(invalid)?;
        let mut request = json!({"id":self.next_id,"method":method,"params":params});
        if !self.session.is_empty() {
            request["sessionId"] = json!(self.session);
        }
        self.socket.get_ref().set_write_timeout(Some(remaining()?))?;
        self.socket.send(Message::text(request.to_string())).map_err(|_| NetError::Closed("local browser".into()))?;
        loop {
            self.socket.get_ref().set_read_timeout(Some(remaining()?))?;
            let message = match self.socket.read() {
                Ok(message) => message,
                Err(tungstenite::Error::Io(io)) if matches!(io.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {
                    if retry_capture {
                        return Ok(None);
                    }
                    return Err(NetError::Protocol(format!("the local browser timed out during {method}")));
                }
                Err(_) => return Err(NetError::Closed("local browser".into())),
            };
            match message {
                Message::Close(_) => return Err(NetError::Closed("local browser".into())),
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Text(text) => {
                    let mut reply: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
                    if reply.get("id").is_none() && reply["method"].is_string() {
                        if reply["method"] == "Target.detachedFromTarget" && reply["params"]["sessionId"].as_str() == Some(&self.session)
                            || reply["method"] == "Target.targetCrashed" && reply["params"]["targetId"].as_str() == Some(&self.target)
                        {
                            return Err(NetError::Closed("local browser tab".into()));
                        }
                        super::pacing::observe(&reply, &self.session, &self.main_frame);
                        self.inspector.observe(&reply, &self.session);
                        continue;
                    }
                    // A previous read may have timed out during a renderer change. Its
                    // delayed reply cannot satisfy a newer request on this socket.
                    if reply["id"].as_u64().is_some_and(|id| id < self.next_id) {
                        continue;
                    }
                    if reply["id"].as_u64() != Some(self.next_id)
                        || reply.get("sessionId").and_then(Value::as_str).unwrap_or_default() != self.session
                    {
                        return Err(invalid());
                    }
                    if reply["error"]["code"] == -32001 && reply["error"]["message"] == "Session with given id not found." {
                        return Err(NetError::Closed("local browser tab".into()));
                    }
                    if matches!(
                        reply["error"]["message"].as_str(),
                        Some("Not attached to an active page" | "Execution context was destroyed." | "Cannot find context with specified id")
                    ) {
                        return Ok(None);
                    }
                    return reply
                        .get_mut("result")
                        .map(Value::take)
                        .map(Some)
                        .ok_or_else(|| NetError::Protocol(format!("the local browser could not complete {method}")));
                }
                _ => return Err(invalid()),
            }
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // The run's cancellation handle may still hold a cloned socket after an explicit
        // close action. Shut down both descriptors so Chromium disposes this private context.
        let _ = self.socket.get_ref().shutdown(std::net::Shutdown::Both);
    }
}
