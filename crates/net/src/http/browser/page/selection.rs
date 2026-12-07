//! Read an explicit selection in the displayed document without using page-defined functions.
use super::*;

impl Page {
    fn selection_value(&mut self, script: &str, deadline: Instant) -> Result<Value> {
        let tree = self.call("Page.getFrameTree", json!({}), deadline)?;
        let frame = tree["frameTree"]["frame"]["id"].as_str().ok_or_else(invalid)?;
        let world = self.call("Page.createIsolatedWorld", json!({"frameId":frame,"worldName":"MailCraft selection"}), deadline)?;
        let context = world["executionContextId"].as_u64().ok_or_else(invalid)?;
        let mut reply =
            self.call("Runtime.evaluate", json!({"contextId":context,"expression":script,"returnByValue":true,"timeout":1000}), deadline)?;
        if reply.get("exceptionDetails").is_some() {
            return Err(NetError::Protocol("This page cannot share its selected text.".into()));
        }
        reply["result"].get_mut("value").map(Value::take).ok_or_else(invalid)
    }

    pub(super) fn link_at(&mut self, x: u32, y: u32, url: &str, deadline: Instant) -> Result<Value> {
        let script = format!(
            "(() => {{ const a=document.elementFromPoint({x},{y})?.closest('a[href],area[href]'); return {{source:location.href,href:a?.href?.slice(0,8193) ?? ''}}; }})()"
        );
        let value = self.selection_value(&script, deadline)?;
        if value["source"].as_str() != Some(url)
            || value["href"].as_str().is_none_or(|href| href.len() > 8192 || mailcraft_model::ScriptHttp::https_host(href).is_none())
        {
            return Err(NetError::Protocol("Choose an HTTPS link on the displayed page.".into()));
        }
        Ok(value)
    }

    pub(super) fn extend_selection(&mut self, forward: bool, deadline: Instant) -> Result<()> {
        let direction = if forward { "forward" } else { "backward" };
        self.selection_value(&format!("(() => {{ const s = window.getSelection(); if (!s.rangeCount) s.collapse(document.body,0); s.modify('extend','{direction}','word'); return true; }})()"), deadline)?;
        Ok(())
    }

    pub(super) fn quote_selection(&mut self, expected_url: &str, deadline: Instant) -> Result<Value> {
        let value = self.selection_value(
            r#"(() => {
                const focused = document.activeElement;
                const selected = focused && focused.matches('input,textarea,iframe') ? '' : window.getSelection().toString();
                return {text:selected.slice(0,4097),title:document.title.slice(0,256),url:location.href.slice(0,8193)};
            })()"#,
            deadline,
        )?;
        let text = value["text"].as_str().unwrap_or_default().trim();
        let url = value["url"].as_str().unwrap_or_default();
        if url != expected_url || url.len() > 8192 {
            return Err(NetError::Protocol("The page address changed or is too long to quote.".into()));
        }
        if text.is_empty() {
            return Err(NetError::Protocol("Select text on the page first. Embedded frames and form fields may not share a selection.".into()));
        }
        if value["text"].as_str().is_none_or(|s| s.encode_utf16().count() > 4096) {
            return Err(NetError::Protocol("Select a shorter passage (at most 4096 characters).".into()));
        }
        Ok(value)
    }
}
