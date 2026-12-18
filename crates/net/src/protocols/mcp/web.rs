//! A server on the web, spoken to by Streamable HTTP: each message posted, its answer JSON or
//! server-sent events. Events are read as they come, so what the server asks before it answers
//! (and waits for MailCraft's reply to) is replied to, by a post of its own, while the answer's
//! events are still open.

use std::io::Write;

use super::*;

impl Web {
    /// Post request `m` and read what comes back, replying to what the server asks meanwhile:
    /// its answer, if one came.
    pub(super) fn request(&mut self, m: &Value, wait: Duration, hear: &mut dyn FnMut(Value) -> Heard) -> Result<Option<Result<Value>>> {
        let mut answer = None;
        self.exchange(m, wait, &mut |came, poster| {
            match hear(came) {
                Heard::Answer(a) => answer = Some(a),
                Heard::Reply(reply, _) => poster.post(&reply, wait)?,
                Heard::Nothing => {}
            }
            Ok(())
        })?;
        Ok(answer)
    }

    /// Post `m`, a notification or a reply: what comes back is let go.
    pub(super) fn post(&mut self, m: &Value, wait: Duration) -> Result<()> {
        self.exchange(m, wait, &mut |_, _| Ok(()))
    }

    /// Post `m`, each message that comes back handed to `each` as it's read, with a [`Web`] to
    /// post replies by; the session the server gives kept.
    fn exchange(&mut self, m: &Value, wait: Duration, each: &mut dyn FnMut(Value, &mut Web) -> Result<()>) -> Result<()> {
        let req = self.request_of(m);
        let url = Url::parse(&req.url)?;
        let mut s = http::open_waiting(&url, wait)?;
        let mut read = Messages { events: false, text: Vec::new(), poster: self.clone(), each, failed: None };
        let reading = &mut read;
        let head = http::exchange_into_as(&mut s, &req, &url, "answer", move |head| {
            if !head.ok() {
                return Ok(None);
            }
            if let Some(s) = head.header("Mcp-Session-Id").filter(|s| s.len() <= 256 && s.chars().all(|c| c.is_ascii_graphic())) {
                reading.poster.session = Some(s.to_string());
            }
            reading.events = head.header("Content-Type").is_some_and(|t| t.trim().to_ascii_lowercase().starts_with("text/event-stream"));
            Ok(Some(reading))
        });
        if let Some(e) = read.failed.take() {
            return Err(e);
        }
        let head = head?;
        if head.status == 401 || head.status == 403 {
            return Err(NetError::Auth("the server wants a key or token MailCraft wasn't given, or it was refused".into()));
        }
        if !head.ok() {
            return Err(NetError::Protocol(format!("the server answered {}", head.status)));
        }
        self.session.clone_from(&read.poster.session);
        read.finish()
    }

    /// `m` posted, with the version agreed, the session given and the token.
    fn request_of(&self, m: &Value) -> Request {
        let body = m.to_string().into_bytes();
        let mut req = Request::post(&self.url, "application/json", body, MESSAGE_MOST).header("Accept", "application/json, text/event-stream");
        if let Some(v) = &self.version {
            req = req.header("MCP-Protocol-Version", v);
        }
        if let Some(s) = &self.session {
            req = req.header("Mcp-Session-Id", s);
        }
        if let Some(t) = &self.token {
            req = req.header("Authorization", &format!("Bearer {t}"));
        }
        req
    }
}

/// An answer's body as it comes: JSON, read once it's all there, or events, each handed on as
/// it ends.
struct Messages<'a> {
    events: bool,
    /// What came and isn't read yet (`\r` dropped, for events).
    text: Vec<u8>,
    /// The server, to post replies to.
    poster: Web,
    each: &'a mut dyn FnMut(Value, &mut Web) -> Result<()>,
    /// Why handing a message on failed: the body is read no further.
    failed: Option<NetError>,
}

impl Messages<'_> {
    /// The events that have ended, handed on.
    fn ended(&mut self) -> Result<()> {
        while let Some(end) = self.text.windows(2).position(|w| w == b"\n\n") {
            let event: Vec<u8> = self.text.drain(..end + 2).collect();
            for m in from_events(&String::from_utf8_lossy(&event)) {
                (self.each)(m, &mut self.poster)?;
            }
        }
        Ok(())
    }

    /// The body ended: what's left handed on.
    fn finish(&mut self) -> Result<()> {
        let text = String::from_utf8_lossy(&std::mem::take(&mut self.text)).to_string();
        let all = if self.events { from_events(&text) } else { from_json(&text) };
        for m in all {
            (self.each)(m, &mut self.poster)?;
        }
        Ok(())
    }
}

impl Write for Messages<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.events {
            self.text.extend(buf.iter().copied().filter(|b| *b != b'\r'));
            if let Err(e) = self.ended() {
                let said = e.to_string();
                self.failed = Some(e);
                return Err(std::io::Error::other(said));
            }
        } else {
            self.text.extend_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
