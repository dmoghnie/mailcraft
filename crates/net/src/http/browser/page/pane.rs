//! Browser UI input and frames for the page owned by this session.
use super::*;
use mailcraft_model::job::BrowserPaneAction;

impl Page {
    pub(in crate::http::browser) fn pane(&mut self, input: &BrowserPaneAction, deadline: Instant) -> Result<Value> {
        use BrowserPaneAction::*;
        match input {
            Open => self.viewport(1024, 640, deadline)?,
            Frame => {}
            Resize { width, height } => self.viewport(*width, *height, deadline)?,
            Navigate { url } => self.navigate(url, deadline)?,
            Back | Forward => {
                let history = self.call("Page.getNavigationHistory", json!({}), deadline)?;
                let index = history["currentIndex"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(invalid)?;
                let next = if matches!(input, Back) { index.checked_sub(1) } else { index.checked_add(1) };
                if let Some(id) = next.and_then(|i| history["entries"].get(i)).and_then(|e| e["id"].as_i64()) {
                    // Chromium can commit the history move, then report its old renderer is
                    // gone. Check the destination entry without repeating the navigation.
                    self.call_once("Page.navigateToHistoryEntry", &json!({"entryId":id}), deadline)?;
                    self.wait_for_history_entry(id, deadline)?;
                }
            }
            Reload => {
                let previous = self.document_loader(deadline)?;
                self.call("Page.reload", json!({}), deadline)?;
                self.wait_for_document(&previous, deadline)?;
            }
            LinkAt { x, y, url } => return self.link_at(*x, *y, url, deadline),
            Quote { url } => return self.quote_selection(url, deadline),
            ExtendSelection { forward } => self.extend_selection(*forward, deadline)?,
            Drag { x, y, to_x, to_y } => {
                for (kind, x, y, buttons) in [("mousePressed", x, y, 1), ("mouseMoved", to_x, to_y, 1), ("mouseReleased", to_x, to_y, 0)] {
                    self.call(
                        "Input.dispatchMouseEvent",
                        json!({"type":kind,"x":x,"y":y,"button":"left","buttons":buttons,"clickCount":1}),
                        deadline,
                    )?;
                }
            }
            Click { x, y } => {
                for kind in ["mousePressed", "mouseReleased"] {
                    self.call("Input.dispatchMouseEvent", json!({"type":kind,"x":x,"y":y,"button":"left","clickCount":1}), deadline)?;
                }
            }
            Wheel { x, y, dx, dy } => {
                self.call("Input.dispatchMouseEvent", json!({"type":"mouseWheel","x":x,"y":y,"deltaX":dx,"deltaY":dy}), deadline)?;
            }
            Type { text } => {
                if text.len() > 64 * 1024 {
                    return Err(invalid());
                }
                self.call("Input.insertText", json!({"text":text}), deadline)?;
            }
            Key { key } => self.press_key(key, deadline)?,
            Inspect { on } => self.inspect(*on, deadline)?,
        }
        let history = self.call("Page.getNavigationHistory", json!({}), deadline)?;
        let entries = history["entries"].as_array().ok_or_else(invalid)?;
        let index = history["currentIndex"].as_u64().and_then(|v| usize::try_from(v).ok()).ok_or_else(invalid)?;
        let current = entries.get(index).ok_or_else(invalid)?;
        // CSS layout metrics can exclude the scrollbar, whereas the captured frame includes it.
        if self.viewport_size.is_none() {
            self.viewport(1024, 640, deadline)?;
        }
        let (width, height) = self.viewport_size.ok_or_else(invalid)?;
        let mut screenshot = self.call("Page.captureScreenshot", json!({"format":"jpeg","quality":65,"captureBeyondViewport":false}), deadline)?;
        let image = screenshot.get_mut("data").map(Value::take).filter(|v| v.as_str().is_some_and(|s| s.starts_with("/9j/"))).ok_or_else(invalid)?;
        let mut frame = json!({"image":image,"url":current["url"],"title":current["title"],"width":width,
                  "height":height,"canBack":index>0,"canForward":index.saturating_add(1)<entries.len()});
        // Only the pane's own frames carry what the internals panel shows; a script's results never do.
        if let Some(inspect) = self.inspector.take() {
            frame["inspect"] = inspect;
        }
        Ok(frame)
    }

    pub(in crate::http::browser) fn history_url(&mut self, offset: i64, deadline: Instant) -> Result<Option<String>> {
        let history = self.call("Page.getNavigationHistory", json!({}), deadline)?;
        let index = history["currentIndex"].as_i64().ok_or_else(invalid)?.checked_add(offset);
        Ok(index
            .and_then(|n| usize::try_from(n).ok())
            .and_then(|i| history["entries"].get(i))
            .and_then(|entry| entry["url"].as_str())
            .map(str::to_owned))
    }

    fn wait_for_history_entry(&mut self, id: i64, deadline: Instant) -> Result<()> {
        loop {
            let state = self.call("Page.getNavigationHistory", json!({}), deadline)?;
            let current = state["currentIndex"].as_u64().and_then(|v| usize::try_from(v).ok());
            let entry = current.and_then(|i| state["entries"].get(i));
            if entry.and_then(|entry| entry["id"].as_i64()) == Some(id) && self.document_ready(deadline)? {
                return Ok(());
            }
            Self::pause_for_document(deadline)?;
        }
    }

    fn document_ready(&mut self, deadline: Instant) -> Result<bool> {
        let ready = self.call_once("Runtime.evaluate", &json!({"expression":"document.readyState","returnByValue":true}), deadline)?;
        Ok(ready.as_ref().is_some_and(|value| matches!(value["result"]["value"].as_str(), Some("interactive" | "complete"))))
    }

    fn pause_for_document(deadline: Instant) -> Result<()> {
        let wait = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(40));
        if wait.is_zero() {
            return Err(NetError::Protocol("the browser document did not load before the deadline".into()));
        }
        std::thread::sleep(wait);
        Ok(())
    }

    pub(super) fn document_loader(&mut self, deadline: Instant) -> Result<String> {
        let tree = self.call("Page.getFrameTree", json!({}), deadline)?;
        tree["frameTree"]["frame"]["loaderId"].as_str().map(str::to_owned).ok_or_else(invalid)
    }

    pub(super) fn wait_for_document(&mut self, previous: &str, deadline: Instant) -> Result<()> {
        // Capturing the previous compositor surface during a reload may never return.
        // Wait for the new document's DOM before asking Chromium to render the frame.
        loop {
            if self.document_loader(deadline)? != previous && self.document_ready(deadline)? {
                return Ok(());
            }
            Self::pause_for_document(deadline)?;
        }
    }

    fn viewport(&mut self, width: u32, height: u32, deadline: Instant) -> Result<()> {
        let (width, height) = (width.clamp(240, 1600), height.clamp(160, 1200));
        self.call("Emulation.setDeviceMetricsOverride", json!({"width":width,"height":height,"deviceScaleFactor":1,"mobile":false}), deadline)?;
        self.viewport_size = Some((width, height));
        Ok(())
    }
}
