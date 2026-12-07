//! Selector actions stay inside the page attached to this connection.
use super::*;

impl Page {
    pub fn read_element(&mut self, selector: &str, field: bool, deadline: Instant) -> Result<Value> {
        let property = if field { "value" } else { "innerText" };
        let expression = format!(
            r#"(() => {{
            const nodes = document.querySelectorAll({});
            if (nodes.length !== 1) return {{matches: nodes.length}};
            const el = nodes[0];
            if (!el.checkVisibility({{checkOpacity:true,checkVisibilityCSS:true}})) return {{}};
            if ("{property}" === "value" && (!el.matches('input,textarea,select') || el.matches('input[type=password i],input[type=file i]'))) return {{}};
            const value = el.{property};
            return typeof value === "string" ? value.slice(0, 65536) : {{}};
        }})()"#,
            json!(selector)
        );
        let result = self.evaluate(&expression, deadline)?;
        if result.is_string() {
            return Ok(result);
        }
        Err(NetError::Protocol(
            match result.get("matches").and_then(Value::as_u64) {
                Some(0) => "browser element missing",
                Some(_) => "browser selector is ambiguous",
                None => "browser element has no visible text or readable field value",
            }
            .into(),
        ))
    }

    pub fn press_key(&mut self, key: &str, deadline: Instant) -> Result<()> {
        let code = mailcraft_model::job::browser_key_code(key).ok_or_else(|| NetError::Protocol("unsupported browser key".into()))?;
        let mut down = json!({"type":"keyDown","key":key,"code":key,"windowsVirtualKeyCode":code});
        // Chromium uses the carriage return to perform the focused control's native Enter action.
        if key == "Enter" {
            down["text"] = json!("\r");
        }
        self.call("Input.dispatchKeyEvent", down, deadline)?;
        self.call("Input.dispatchKeyEvent", json!({"type":"keyUp","key":key,"code":key,"windowsVirtualKeyCode":code}), deadline)?;
        Ok(())
    }

    /// Poll until the selector matches or the caller's deadline expires.
    pub fn wait_for(&mut self, selector: &str, deadline: Instant) -> Result<()> {
        let selector = json!(selector);
        let expression = format!("document.querySelector({selector}) !== null");
        loop {
            if self.evaluate(&expression, deadline)? == true {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(NetError::Protocol("browser selector timed out".into()));
            }
            std::thread::sleep(remaining.min(Duration::from_millis(50)));
        }
    }

    /// Both drivers use the same hit test before clicking a CSS selector.
    pub(in crate::http::browser) fn actionable_point(&mut self, selector: &str, deadline: Instant) -> Result<Value> {
        let expression = format!(
            r#"(() => {{
                const element = document.querySelector({});
                if (!element || element.matches(':disabled') || element.closest('[inert],[aria-disabled="true"]')) return null;
                if (!element.checkVisibility({{checkOpacity:true,checkVisibilityCSS:true}})) return null;
                element.scrollIntoView({{block:"nearest",inline:"nearest",behavior:"instant"}});
                const r = element.getBoundingClientRect();
                const left = Math.max(0, r.left), top = Math.max(0, r.top);
                const right = Math.min(innerWidth, r.right), bottom = Math.min(innerHeight, r.bottom);
                if (right <= left || bottom <= top) return null;
                const x = (left + right) / 2, y = (top + bottom) / 2;
                return element.contains(document.elementFromPoint(x,y)) ? {{x,y}} : null;
            }})()"#,
            json!(selector)
        );
        loop {
            let point = self.evaluate(&expression, deadline)?;
            if point.is_object() {
                return Ok(point);
            }
            let wait = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(50));
            if wait.is_zero() {
                return Err(NetError::Protocol("browser element did not become actionable".into()));
            }
            std::thread::sleep(wait);
        }
    }

    pub fn click(&mut self, selector: &str, deadline: Instant) -> Result<()> {
        let point = self.actionable_point(selector, deadline)?;
        self.click_point(&point, deadline)
    }

    pub(super) fn click_point(&mut self, point: &Value, deadline: Instant) -> Result<()> {
        for kind in ["mousePressed", "mouseReleased"] {
            self.call("Input.dispatchMouseEvent", json!({"type":kind,"x":point["x"],"y":point["y"],"button":"left","clickCount":1}), deadline)?;
        }
        Ok(())
    }

    pub fn type_text(&mut self, selector: &str, text: &str, deadline: Instant) -> Result<()> {
        let selector = json!(selector);
        let focused = self.evaluate(
            &format!(
                r#"(() => {{
            const element = document.querySelector({selector});
            if (!element || !(element.isContentEditable || element.matches("input,textarea")) || element.readOnly || element.disabled) return false;
            element.focus();
            return document.activeElement === element;
        }})()"#
            ),
            deadline,
        )?;
        if focused != true {
            return Err(NetError::Protocol("browser element could not receive text".into()));
        }
        self.call("Input.insertText", json!({"text":text}), deadline)?;
        Ok(())
    }
}
