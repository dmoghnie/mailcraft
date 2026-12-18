//! Read cancellation and EOF while the tool worker waits for a window approval.
use super::*;
use craft_mcp_server::{Incoming, read_message};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::{Mutex, mpsc};

const QUEUED: usize = 8;
struct Tracked {
    cancelled: Arc<AtomicBool>,
    may_need_approval: bool,
}

type Calls = Arc<Mutex<HashMap<String, Tracked>>>;

struct Message {
    incoming: Incoming,
    call: Option<(String, Arc<AtomicBool>)>,
}

pub(super) fn serve(mut server: Server<MailTools>) -> Result<(), String> {
    let calls: Calls = Arc::default();
    // New mail told of between replies, a line at a time, while a client wants it.
    let stop = Arc::new(AtomicBool::new(false));
    let sink: super::notify::Sink = Arc::new(|line: &str| {
        let _ = respond(line);
    });
    super::notify::start(server.tools().root.clone(), server.tools().watch.clone(), sink, stop.clone());
    let (send, receive) = mpsc::sync_channel(QUEUED);
    let active = calls.clone();
    let worker = std::thread::Builder::new()
        .name("mcp-tools".into())
        .spawn(move || -> std::io::Result<()> {
            for Message { incoming, call } in receive {
                if let Some((_, flag)) = &call {
                    server.tools().cancelled = flag.clone();
                } else {
                    server.tools().cancelled = Arc::default();
                }
                let reply = match incoming {
                    Incoming::Line(line) => server.handle_line(&line),
                    Incoming::Refused(reply) => Some(reply),
                };
                if let Some((id, _)) = call {
                    active.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
                }
                if let Some(reply) = reply {
                    respond(&reply)?;
                }
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let result = read(std::io::stdin().lock(), &send, &calls);
    for call in calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values() {
        if call.may_need_approval {
            call.cancelled.store(true, Ordering::Release);
        }
    }
    drop(send);
    stop.store(true, Ordering::Release);
    worker.join().map_err(|_| "the MCP tool worker stopped".to_owned())?.map_err(|e| e.to_string())?;
    result
}

fn respond(reply: &str) -> std::io::Result<()> {
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    writeln!(output, "{reply}")?;
    output.flush()
}

fn busy(id: &Value) -> Result<(), String> {
    respond(&json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":"too many pending requests or duplicate request ID"}}).to_string())
        .map_err(|e| e.to_string())
}

fn read(mut input: impl BufRead, send: &mpsc::SyncSender<Message>, calls: &Calls) -> Result<(), String> {
    while let Some(incoming) = read_message(&mut input, INFO.max_line).map_err(|e| e.to_string())? {
        let mut call = None;
        let mut request_id = None;
        if let Incoming::Line(line) = &incoming
            && let Ok(v) = serde_json::from_str::<Value>(line)
        {
            request_id = v.get("id").cloned();
            let mut active = calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if v["jsonrpc"] == "2.0" && v["method"] == "notifications/cancelled" && v.get("id").is_none() {
                if let Some(call) = active.get(&v["params"]["requestId"].to_string()) {
                    call.cancelled.store(true, Ordering::Release);
                }
                continue;
            }
            if v["method"] == "tools/call" && (v["id"].is_number() || v["id"].is_string()) {
                let id = v["id"].to_string();
                if active.contains_key(&id) {
                    drop(active);
                    busy(&v["id"])?;
                    continue;
                }
                let flag = Arc::new(AtomicBool::new(false));
                let may_need_approval = matches!(
                    v["params"]["name"].as_str(),
                    Some(
                        "execute_command"
                            | "set_agent_conversation_member"
                            | "acknowledge_agent_message"
                            | "send_agent_message"
                            | "create_agent_conversation"
                            | "create_agent_session"
                            | "write_agent_script"
                            | "share_agent_script"
                            | "review_agent_script"
                            | "propose_agent_script"
                            | "run_agent_script"
                            | "get_proposal"
                            | "wait_for_mail"
                    )
                ) || v["params"]["name"]
                    .as_str()
                    .is_some_and(|name| channel_tool_changes(name) || table_tool_changes(name) || super::tasks::changes(name));
                active.insert(id.clone(), Tracked { cancelled: flag.clone(), may_need_approval });
                call = Some((id, flag));
            }
        }
        // Keep reading cancellation even when the tool worker's bounded queue fills.
        match send.try_send(Message { incoming, call }) {
            Ok(()) => {}
            Err(mpsc::TrySendError::Disconnected(_)) => return Err("the MCP tool worker closed".into()),
            Err(mpsc::TrySendError::Full(message)) => {
                if let Some((id, _)) = message.call {
                    calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
                }
                if let Some(id) = request_id {
                    busy(&id)?;
                }
            }
        }
    }
    Ok(())
}
