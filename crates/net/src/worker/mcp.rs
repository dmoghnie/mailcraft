//! The MCP servers the person added, in the pool: a connection kept for each (a program left
//! running between calls), made when first wanted and again when it broke or the server's
//! settings changed; each piece of work on a thread of its own, one at a time for a server.
//! A server's key is read from the keychain on that thread (the engine never holds it); a
//! server signed in to gets its token from what the keychain keeps, a new one once it runs out.
//! Signing in to a server runs on a thread of its own, the page opened through the UI.
//! What a server asks while a call runs (a model's answer, the person's) goes to the engine as
//! [`McpDone::Asked`], the call's thread waiting for [`McpWork::Answer`] by the ask's id
//! ([`Asks`]), never behind the server's lock, which the call holds.

use std::sync::mpsc::sync_channel;
use std::time::Duration;

use super::routing::spawn;
use super::*;
use crate::mcp::McpConn;
use mailcraft_model::{McpAction, McpAnswer, McpAsk, McpDone, McpLets, McpTarget, McpWork};

#[cfg(test)]
mod tests;

/// At most this many pieces of work for MCP servers at once: past that, one is answered at once
/// with why, so a script run in a loop can't start threads without end.
const MCP_MOST: usize = 4;

/// How long a sign-in in the browser may take.
const SIGN_IN_WAIT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// How long a call waits for a model's answer to what its server asked, and for the person's.
const SAMPLE_WAIT: Duration = Duration::from_secs(120);
const ELICIT_WAIT: Duration = Duration::from_secs(10 * 60);

/// What servers asked during calls, waiting for the engine's answers, by ask.
pub(super) struct Asks {
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, std::sync::mpsc::SyncSender<McpAnswer>>>,
    /// How long a model's answer is waited for, and the person's.
    waits: (Duration, Duration),
}

impl Default for Asks {
    fn default() -> Self {
        Asks::waiting(SAMPLE_WAIT, ELICIT_WAIT)
    }
}

impl Asks {
    pub(super) fn waiting(sample: Duration, elicit: Duration) -> Asks {
        Asks { next: AtomicU64::new(0), waiting: Mutex::default(), waits: (sample, elicit) }
    }

    /// `question`, which server `server` asked during call `call`, sent to the engine, and its
    /// answer waited for; once waited too long, a model's refused and a form put aside.
    fn ask(&self, sink: &Sink, call: u64, server: &str, question: McpAsk) -> McpAnswer {
        let (wait, late) = match question {
            McpAsk::Sample { .. } => (self.waits.0, McpAnswer::Refused { why: "MailCraft's model didn't answer in time".into() }),
            McpAsk::Elicit { .. } => (self.waits.1, McpAnswer::Elicited { action: McpAction::Cancel, content: serde_json::Value::Null }),
        };
        let ask = self.next.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let (tx, rx) = sync_channel(1);
        lock(&self.waiting).insert(ask, tx);
        sink.emit(Event::Mcp { done: McpDone::Asked { id: call, server: server.to_string(), ask, question } });
        let came = rx.recv_timeout(wait);
        lock(&self.waiting).remove(&ask);
        came.unwrap_or(late)
    }

    /// The answer to `ask`, for the call waiting on it; let go when none waits (it waited too
    /// long, or its connection went).
    fn answer(&self, ask: u64, answer: McpAnswer) {
        match lock(&self.waiting).remove(&ask) {
            Some(tx) => {
                if tx.try_send(answer).is_err() {
                    log::debug!("an MCP server's call stopped waiting for its answer");
                }
            }
            None => log::debug!("an answer came for an MCP server's question no call waits on"),
        }
    }
}

/// A server's connection, and where it was made to.
#[derive(Default)]
pub(super) struct Slot {
    target: Option<McpTarget>,
    conn: Option<McpConn>,
    /// When the token the connection was made with runs out, for a server signed in to.
    until: Option<i64>,
}

/// One of the [`MCP_MOST`] places of the pool's `mcp_busy`; given back when dropped.
struct Busy(Arc<AtomicUsize>);

impl Busy {
    fn take(busy: &Arc<AtomicUsize>) -> Option<Busy> {
        // A loop of its own: `fetch_update` is deprecated in newer Rust.
        let mut n = busy.load(Ordering::Acquire);
        loop {
            if n >= MCP_MOST {
                return None;
            }
            match busy.compare_exchange_weak(n, n + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(Busy(busy.clone())),
                Err(now) => n = now,
            }
        }
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Pool {
    pub(super) fn mcp(&self, work: McpWork) {
        match work {
            McpWork::List { server, target, key, lets } => {
                let (name, listed) = (server.clone(), server.clone());
                let failed = move |error: String| McpDone::Listed { server: name.clone(), tools: Vec::new(), error: Some(error) };
                let to = Reach { server, target, key, lets };
                self.mcp_on(to, failed, move |c| c.tools().map(|tools| McpDone::Listed { server: listed, tools, error: None }));
            }
            McpWork::Call { id, server, target, key, tool, args, lets } => {
                let failed = move |error: String| McpDone::Called { id, result: None, error: Some(error) };
                let (asks, sink, name) = (self.mcp_asks.clone(), self.sink.clone(), server.clone());
                let to = Reach { server, target, key, lets };
                self.mcp_on(to, failed, move |c| {
                    let mut ask = |q: McpAsk| asks.ask(&sink, id, &name, q);
                    c.call_asking(&tool, &args, Some(&mut ask)).map(|r| McpDone::Called { id, result: Some(r), error: None })
                });
            }
            McpWork::Answer { ask, answer } => self.mcp_asks.answer(ask, answer),
            McpWork::SignIn { server, url, key } => self.mcp_sign_in(server, url, key),
            // Its program ends as its connection goes, now or once the work on it ends.
            McpWork::Close { server } => {
                lock(&self.mcp).remove(&server);
            }
        }
    }

    /// Do `work` on the connection to server `to`, made first when there's none to its target
    /// letting what it lets; what it did, or `failed` with why, sent on. A connection that
    /// failed is let go, to be made again next time.
    fn mcp_on(
        &self,
        to: Reach,
        failed: impl Fn(String) -> McpDone + Clone + Send + 'static,
        work: impl FnOnce(&mut McpConn) -> crate::Result<McpDone> + Send + 'static,
    ) {
        let Some(busy) = Busy::take(&self.mcp_busy) else {
            let why = format!("MailCraft is already waiting for {MCP_MOST} MCP servers; try again once one answers");
            return self.sink.emit(Event::Mcp { done: failed(why) });
        };
        let Reach { server, target, key, lets } = to;
        let slot = lock(&self.mcp).entry(server).or_default().clone();
        let (sink, creds, fail) = (self.sink.clone(), self.creds.clone(), failed.clone());
        let spawned = spawn("mail-mcp", move || {
            let _busy = busy;
            let mut slot = lock(&slot);
            let done = slot.work(&target, key.as_deref(), lets, creds.as_ref(), work).unwrap_or_else(|e| {
                slot.conn = None;
                fail(said(&e))
            });
            sink.emit(Event::Mcp { done });
        });
        if let Err(e) = spawned {
            self.sink.emit(Event::Mcp { done: failed(e.to_string()) });
        }
    }
}

impl Pool {
    /// Sign in to server `server` at `url`, on a thread of its own: the page opens through the
    /// UI (`Event::OpenUrl`), what's kept goes to the keychain under `key`, and the server's
    /// connection is made again with it when next wanted.
    fn mcp_sign_in(&self, server: String, url: String, key: String) {
        let failed = |server: String, error: String| McpDone::SignedIn { server, oauth: None, error: Some(error) };
        lock(&self.mcp).remove(&server);
        let (sink, creds, name) = (self.sink.clone(), self.creds.clone(), server.clone());
        let spawned = spawn("mail-mcp-sign-in", move || {
            let mut open = |page: &str| -> std::result::Result<(), String> {
                sink.emit(Event::OpenUrl { url: page.to_string() });
                Ok(())
            };
            let done = match crate::mcp::sign_in(&url, &mut open, SIGN_IN_WAIT) {
                Ok((how, kept)) => match creds.set_key(&key, &kept.text()) {
                    Ok(()) => McpDone::SignedIn { server: name, oauth: Some(how), error: None },
                    Err(e) => failed(name, format!("the sign-in couldn't be kept in the keychain: {e}")),
                },
                Err(e) => failed(name, said(&e)),
            };
            sink.emit(Event::Mcp { done });
        });
        if let Err(e) = spawned {
            self.sink.emit(Event::Mcp { done: failed(server, format!("the sign-in couldn't begin: {e}")) });
        }
    }
}

/// Why a piece of work failed, for the person: what the client said as it is, without the
/// "unexpected server response" its kind of error puts before it (a program that couldn't be
/// started isn't a server's answer).
fn said(e: &crate::NetError) -> String {
    match e {
        crate::NetError::Protocol(why) => why.clone(),
        e => e.to_string(),
    }
}

/// A server as a piece of work reaches it: by id, where it is, the name its key is kept under,
/// and what it's let ask.
struct Reach {
    server: String,
    target: McpTarget,
    key: Option<String>,
    lets: McpLets,
}

impl Slot {
    /// `work` on the connection, made first when there's none to `target` letting `lets`.
    fn work(
        &mut self,
        target: &McpTarget,
        key: Option<&str>,
        lets: McpLets,
        creds: &dyn Credentials,
        work: impl FnOnce(&mut McpConn) -> crate::Result<McpDone>,
    ) -> crate::Result<McpDone> {
        let ran_out = self.until.is_some_and(|until| until <= crate::oauth::now_unix());
        let other = self.conn.as_ref().is_none_or(|c| c.lets() != lets);
        if other || self.target.as_ref() != Some(target) || ran_out {
            self.conn = None;
            let kept = key.map(|name| creds.get_key(name));
            if matches!(kept, Some(None)) {
                return Err(crate::NetError::Auth("no key is kept for this server".into()));
            }
            let token = match (target, kept.flatten()) {
                (McpTarget::Web { oauth: Some(how), .. }, Some(text)) => Some(self.signed_in(how, &text, key, creds)?),
                (_, k) => {
                    self.until = None;
                    k
                }
            };
            self.conn = Some(McpConn::connect(target, token.as_deref(), lets)?);
            self.target = Some(target.clone());
        }
        match self.conn.as_mut() {
            Some(c) => work(c),
            None => Err(crate::NetError::Protocol("no connection to the server".into())),
        }
    }

    /// The token for a server signed in to, from what the keychain keeps (`text`, under `key`):
    /// a new one when it ran out, kept again, as the refresh token turns over.
    fn signed_in(&mut self, how: &mailcraft_model::McpOAuth, text: &str, key: Option<&str>, creds: &dyn Credentials) -> crate::Result<String> {
        let kept = crate::mcp::Kept::read(text)
            .ok_or_else(|| crate::NetError::Auth("this server's sign-in isn't kept: sign in again in AI settings".into()))?;
        let (token, now) = crate::mcp::token(how, &kept)?;
        self.until = Some(now.as_ref().map_or(kept.expires, |k| k.expires));
        if let (Some(now), Some(name)) = (now, key)
            && let Err(e) = creds.set_key(name, &now.text())
        {
            log::warn!("an MCP server's new sign-in couldn't be kept: {e}");
        }
        Ok(token)
    }
}
