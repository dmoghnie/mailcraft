use std::io::{self, BufRead, Read, Write};
use std::path::Path;

use serde_json::{Value, json};

const LINE_LIMIT: usize = 512 * 1024;

pub(super) fn serve(mut input: impl BufRead, mut output: impl Write, cluster: &Path, #[cfg(windows_store_helper)] desktop: bool) -> io::Result<()> {
    let mut database = None; // The file lock is held alongside the live engine.
    #[cfg(windows_store_helper)]
    let mut notices = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        let count = (&mut input).take((LINE_LIMIT + 1) as u64).read_until(b'\n', &mut line)?;
        if count == 0 {
            break;
        }
        if count > LINE_LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let Ok(request) = serde_json::from_slice::<Value>(&line) else { return Err(io::ErrorKind::InvalidData.into()) };
        let Some(id) = request.get("id") else { continue };
        let method = request["method"].as_str().unwrap_or_default();
        let result = match method {
            "initialize" => {
                json!({"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"mailcraft-agent-store","version":env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" => json!({"tools":mailcraft_agent_store::phone_tools::catalog()}),
            "tools/call" => {
                let result = pollster::block_on(async {
                    if database.is_none() {
                        let lock = std::fs::OpenOptions::new()
                            .read(true)
                            .write(true)
                            .create(true)
                            .truncate(false)
                            .open(cluster.join("mailcraft-helper.lock"))
                            .map_err(|_| "Agent storage could not open")?;
                        lock.try_lock().map_err(|_| "Agent storage is already open")?;
                        // Windows bootstraps an empty PGDATA with initdb. Keep its lifetime lock in the parent.
                        #[cfg(windows_store_helper)]
                        let database_path = cluster.join("database");
                        #[cfg(windows_store_helper)]
                        let cluster = database_path.as_path();
                        let db = mailcraft_agent_store::open_phone_helper(cluster).await.map_err(|_| "Agent storage could not open")?;
                        #[cfg(windows_store_helper)]
                        if desktop {
                            notices = Some(
                                mailcraft_agent_store::desktop_queries::subscribe(&db).await.map_err(|_| "Could not subscribe to database events")?,
                            );
                        }
                        database = Some((db, lock));
                    }
                    let (db, _lock) = database.as_ref().ok_or("Agent storage could not open")?;
                    #[cfg(windows_store_helper)]
                    if desktop {
                        let p = &request["params"];
                        let value =
                            mailcraft_agent_store::desktop_queries::call(db, p["name"].as_str().ok_or("Missing desktop method")?, &p["arguments"])
                                .await?;
                        let notifications: Vec<_> = notices.as_ref().into_iter().flat_map(|queue| queue.try_iter()).collect();
                        return Ok(json!({"value":value,"notifications":notifications}));
                    }
                    mailcraft_agent_store::phone_tools::call(db, &request["params"]).await
                });
                match result {
                    Ok(value) => json!({"content":[{"type":"text","text":value.to_string()}]}),
                    Err(message) => json!({"isError":true,"content":[{"type":"text","text":message}]}),
                }
            }
            _ => {
                serde_json::to_writer(&mut output, &json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unknown method"}}))?;
                writeln!(output)?;
                output.flush()?;
                continue;
            }
        };
        serde_json::to_writer(&mut output, &json!({"jsonrpc":"2.0","id":id,"result":result}))?;
        writeln!(output)?;
        output.flush()?;
    }
    if let Some((db, _lock)) = database {
        pollster::block_on(db.close()).map_err(|_| io::ErrorKind::Other)?;
    }
    Ok(())
}
