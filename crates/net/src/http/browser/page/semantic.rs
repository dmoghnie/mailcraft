//! Accessible names and roles are computed by Chromium for the current document.
use super::*;

impl Page {
    pub(in crate::http::browser) fn wait_outcome(
        &mut self,
        outcomes: &std::collections::BTreeMap<String, String>,
        timeout_ms: u32,
        deadline: Instant,
    ) -> Result<Value> {
        let end = deadline.min(Instant::now() + Duration::from_millis(timeout_ms.into()));
        let expression = format!(
            r#"(() => {{
            for (const [key, selector] of {}) {{
                const visible = Array.from(document.querySelectorAll(selector)).some(el => el.checkVisibility({{checkOpacity:true,checkVisibilityCSS:true}}));
                if (visible) return key;
            }}
            return null;
        }})()"#,
            json!(outcomes.iter().collect::<Vec<_>>())
        );
        while Instant::now() < end {
            let probe = self
                .verification_status(end)
                .and_then(|verification| if verification == true { Ok(json!("verification")) } else { self.evaluate(&expression, end) });
            match probe {
                Ok(found) if found.is_string() => return Ok(json!({"outcome":found})),
                Ok(_) => {}
                Err(NetError::Protocol(reason)) if reason == "the browser page changed during this action" => {}
                Err(NetError::Closed(reason)) => return Err(NetError::Closed(reason)),
                Err(_) if Instant::now() >= end => break,
                Err(error) => return Err(error),
            }
            std::thread::sleep(end.saturating_duration_since(Instant::now()).min(Duration::from_millis(50)));
        }
        Ok(json!({"outcome":"timeout"}))
    }

    fn accessible_nodes(&mut self, deadline: Instant) -> Result<Vec<Value>> {
        let mut tree = self.call("Accessibility.getFullAXTree", json!({"depth":64}), deadline)?;
        tree["nodes"].as_array_mut().map(std::mem::take).ok_or_else(invalid)
    }

    pub(in crate::http::browser) fn accessible_snapshot(&mut self, deadline: Instant) -> Result<Value> {
        let mut entries = Vec::new();
        let mut truncated = false;
        for node in self.accessible_nodes(deadline)? {
            if node["ignored"] != false || node["backendDOMNodeId"].as_u64().is_none() {
                continue;
            }
            if entries.len() == 256 {
                truncated = true;
                break;
            }
            let text = |prop: &str| node[prop]["value"].as_str().unwrap_or_default().chars().take(512).collect::<String>();
            let mut states = serde_json::Map::new();
            for property in node["properties"].as_array().into_iter().flatten() {
                if let Some(key @ ("disabled" | "checked" | "selected" | "expanded" | "focused" | "required")) = property["name"].as_str() {
                    states.insert(key.to_owned(), property["value"]["value"].clone());
                }
            }
            entries.push(json!({"role":text("role"),"name":text("name"),"state":states}));
        }
        Ok(json!({"nodes":entries,"truncated":truncated}))
    }

    fn named_node(&mut self, role: Option<&str>, name: &str, deadline: Instant) -> Result<u64> {
        let nodes = self.accessible_nodes(deadline)?;
        let mut matches = nodes.iter().filter(|n| {
            n["ignored"] == false
                && n["name"]["value"] == name
                && match role {
                    Some(role) => n["role"]["value"] == role,
                    None => matches!(
                        n["role"]["value"].as_str(),
                        Some("textbox" | "searchbox" | "combobox" | "checkbox" | "radio" | "switch" | "spinbutton" | "listbox" | "slider")
                    ),
                }
        });
        let id = matches.next().and_then(|n| n["backendDOMNodeId"].as_u64()).ok_or_else(|| NetError::Protocol("browser element missing".into()))?;
        if matches.next().is_some() {
            return Err(NetError::Protocol("browser accessible name is ambiguous".into()));
        }
        Ok(id)
    }

    fn with_node(&mut self, id: u64, function: &str, args: Value, deadline: Instant) -> Result<Value> {
        let remote = self.call("DOM.resolveNode", json!({"backendNodeId":id,"objectGroup":"mailcraft-element"}), deadline)?;
        let object = remote["object"]["objectId"].as_str().ok_or_else(invalid)?;
        let reply = self.call(
            "Runtime.callFunctionOn",
            json!({"objectId":object,"functionDeclaration":function,"arguments":args,"returnByValue":true}),
            deadline,
        );
        let _ = self.call("Runtime.releaseObjectGroup", json!({"objectGroup":"mailcraft-element"}), deadline);
        let result = reply?;
        if result.get("exceptionDetails").is_some() || result["result"].get("value").is_none() {
            return Err(NetError::Protocol("browser element could not be operated".into()));
        }
        Ok(result["result"]["value"].clone())
    }

    pub(in crate::http::browser) fn click_role(&mut self, role: Option<&str>, name: &str, deadline: Instant) -> Result<()> {
        let document = self.document_loader(deadline)?;
        let id = self.named_node(role, name, deadline)?;
        let point = self.with_node(id, r#"function(){
            if (!this.isConnected || !this.checkVisibility({checkOpacity:true,checkVisibilityCSS:true}) || this.matches(':disabled') || this.closest('[inert],[aria-disabled="true"]')) return false;
            this.scrollIntoView({block:'nearest',inline:'nearest',behavior:'instant'});
            const r=this.getBoundingClientRect(), x=(Math.max(0,r.left)+Math.min(innerWidth,r.right))/2, y=(Math.max(0,r.top)+Math.min(innerHeight,r.bottom))/2;
            if (!this.contains(document.elementFromPoint(x,y))) return false;
            return {x,y};
        }"#, json!([]), deadline)?;
        if !point["x"].is_number() || !point["y"].is_number() {
            return Err(NetError::Protocol("browser element could not receive a click".into()));
        }
        if self.document_loader(deadline)? != document {
            return Err(NetError::Protocol("browser document changed before the click".into()));
        }
        let still_here = self.with_node(
            id,
            "function(x,y){return this.isConnected && this.contains(document.elementFromPoint(x,y))}",
            json!([{"value":point["x"]},{"value":point["y"]}]),
            deadline,
        )?;
        if still_here != true {
            return Err(NetError::Protocol("browser element changed before the click".into()));
        }
        self.click_point(&point, deadline)
    }

    pub(in crate::http::browser) fn replace_role(&mut self, role: Option<&str>, name: &str, text: &str, deadline: Instant) -> Result<()> {
        // Resolve and update the same DOM node in one renderer call. A focus handler can
        // replace the document or the field before insertion, so re-check after events.
        let id = self.named_node(role, name, deadline)?;
        let changed = self.with_node(id, r#"function(text){
            const writable=()=>this.isConnected && document.activeElement === this && !this.disabled && !this.readOnly;
            if (!this.isConnected || !this.matches('textarea,input:not([type]),input[type=text i],input[type=search i],input[type=tel i],input[type=url i],input[type=email i]') ||
                this.closest('[inert],[aria-disabled="true"]') || !this.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})) return false;
            this.focus();
            if (!writable()) return false;
            const event={bubbles:true,composed:true,inputType:'insertReplacementText',data:text};
            if (!this.dispatchEvent(new InputEvent('beforeinput',{...event,cancelable:true})) || !writable()) return false;
            const proto=this.matches('textarea') ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
            Object.getOwnPropertyDescriptor(proto,'value').set.call(this,text);
            this.dispatchEvent(new InputEvent('input',event));
            return true;
        }"#, json!([{"value":text}]), deadline)?;
        if changed != true {
            return Err(NetError::Protocol("browser field could not be updated".into()));
        }
        Ok(())
    }
}
