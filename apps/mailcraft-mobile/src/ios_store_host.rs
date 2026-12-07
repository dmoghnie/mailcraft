//! Match only the app's signed extension target. Keep call correlation in Rust.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::outbox::Outbox;
use mailcraft_engine::model::{Event, McpDone, McpTarget, McpWork};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Response {
    #[serde(rename = "storeRequest")]
    request: u64,
    value: Option<Value>,
    error: Option<String>,
}

enum Pending {
    List(String),
    Call(u64),
}
#[derive(Default)]
pub(crate) struct Host {
    next: u64,
    calls: BTreeMap<u64, (Instant, Pending)>,
    server: Option<String>,
}

impl Host {
    fn matches(target: &McpTarget) -> bool {
        matches!(target, McpTarget::Program {command,args,key_env:None} if command == mailcraft_mobile::IOS_STORE_COMMAND && args.is_empty())
    }
    pub(crate) fn handles(&self, work: &McpWork) -> bool {
        match work {
            McpWork::List { target, .. } | McpWork::Call { target, .. } => Self::matches(target),
            McpWork::Close { server } => self.server.as_ref() == Some(server),
            _ => false,
        }
    }
    pub(crate) fn submit(&mut self, work: McpWork, out: &Outbox, events: &mut Vec<Event>) {
        let (pending, payload) = match work {
            McpWork::List { server, .. } => {
                self.server = Some(server.clone());
                (Pending::List(server), json!({"method":"list"}))
            }
            McpWork::Call { id, server, tool, args, .. } => {
                self.server = Some(server);
                (Pending::Call(id), json!({"method":"call","params":{"name":tool,"arguments":args}}))
            }
            McpWork::Close { .. } => {
                self.close(out, events);
                return;
            }
            _ => return,
        };
        if self.calls.len() >= 32 {
            events.push(Self::complete(pending, None, Some("Agent storage is busy".into())));
            return;
        }
        self.next = self.next.saturating_add(1);
        self.calls.insert(self.next, (Instant::now(), pending));
        out.push(json!({"kind":"agentStore","id":self.next,"payload":payload}).to_string());
    }
    fn complete(pending: Pending, value: Option<Value>, error: Option<String>) -> Event {
        use mailcraft_engine::model::McpTool;
        let done = match pending {
            Pending::List(server) => {
                let tools = value
                    .as_ref()
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .take(64)
                    .filter_map(|tool| {
                        Some(McpTool {
                            name: tool["name"].as_str()?.into(),
                            about: tool["description"].as_str()?.into(),
                            title: String::new(),
                            schema: tool["inputSchema"].clone(),
                            read_only: tool["annotations"]["readOnlyHint"] == true,
                        })
                    })
                    .collect();
                McpDone::Listed { server, tools, error }
            }
            Pending::Call(id) => {
                let text = value.map(|v| v.to_string());
                if text.as_ref().is_some_and(|v| v.len() > 64 * 1024) {
                    McpDone::Called { id, result: None, error: Some("Storage response exceeds the size limit".into()) }
                } else {
                    McpDone::Called { id, result: text.map(Value::String), error }
                }
            }
        };
        Event::Mcp { done }
    }
    pub(crate) fn reply(&mut self, r: Response) -> Option<Event> {
        let (_, pending) = self.calls.remove(&r.request)?;
        Some(Self::complete(pending, r.value, r.error))
    }
    pub(crate) fn expire(&mut self, events: &mut Vec<Event>) {
        let ids: Vec<_> = self.calls.iter().filter(|(_, x)| x.0.elapsed() > Duration::from_secs(45)).map(|(id, _)| *id).collect();
        for id in ids {
            if let Some((_, pending)) = self.calls.remove(&id) {
                events.push(Self::complete(pending, None, Some("Agent storage timed out".into())));
            }
        }
    }
    pub(crate) fn close(&mut self, out: &Outbox, events: &mut Vec<Event>) {
        if self.server.take().is_some() {
            out.push(json!({"kind":"closeAgentStore"}).to_string());
        }
        for (_, (_, pending)) in std::mem::take(&mut self.calls) {
            events.push(Self::complete(pending, None, Some("Agent storage closed".into())));
        }
    }
}
