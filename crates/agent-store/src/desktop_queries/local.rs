//! Privileged operations available only over the private desktop connection.
use crate::{PGlite, backup, directory, scratch};
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;

/// The sessions still at work a page of the assistant's Agents view holds (it reads every page),
/// and the most that ended its first page holds.
const AGENTS_PAGE: u8 = 50;
const AGENTS_ENDED: u8 = 20;
/// The channels a page of a session's channels holds: the Agents view reads every page.
const CHANNELS_PAGE: u8 = 50;

pub(super) async fn rows(db: &PGlite, p: &Value) -> Result<Value, &'static str> {
    let before = p["before"].as_i64();
    let view = &p["view"];
    let failed = |_| "Session directory unavailable";
    // The person ends a session first, if they asked: then the page shows it ended.
    if let Some(session) = p.get("end").filter(|v| !v.is_null()) {
        let session = session.as_i64().ok_or("Invalid session")?;
        crate::sessions::local_end(db, session).await.map_err(|_| "The session can't be ended")?;
    }
    let run =
        |r: directory::SessionSummary| json!({"Run":{"id":r.id,"title":r.run,"agent":r.agent,"at":r.last_event,"started":r.started,"ended":r.ended}});
    let values: Vec<Value> = if view == "Runs" {
        directory::local_page(db, p["search"].as_str().ok_or("Invalid search")?, before, 21).await.map_err(failed)?.into_iter().map(run).collect()
    } else if view == "Agents" {
        directory::local_agents(db, before, AGENTS_PAGE, AGENTS_ENDED).await.map_err(failed)?.into_iter().map(run).collect()
    } else if let Some(id) = view["Events"].as_i64() {
        directory::local_events(db, id, before, 21)
            .await
            .map_err(failed)?
            .into_iter()
            .map(|r| json!({"Event":{"id":r.id,"title":r.kind,"at":r.at}}))
            .collect()
    } else if let Some(id) = view["Conversations"].as_i64() {
        directory::local_conversations(db, id, before, 21)
            .await
            .map_err(failed)?
            .into_iter()
            .map(|(id, group, channel)| json!({"Conversation":{"id":id,"group":group,"channel":channel}}))
            .collect()
    } else if let Some(id) = view["Channels"].as_i64() {
        directory::local_channels(db, id, before, CHANNELS_PAGE)
            .await
            .map_err(failed)?
            .into_iter()
            .map(|(id, name)| json!({"Conversation":{"id":id,"group":true,"channel":name}}))
            .collect()
    } else if let Some(id) = view["Held"].as_i64() {
        let held = crate::tasks::local::local_held(db, id).await.map_err(|_| "Task board unavailable")?;
        return Ok(Value::Array(held.into_iter().map(task_row).collect()));
    } else if let Some(state) = view["Tasks"].as_str() {
        let session = match p.get("session").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => Some(v.as_i64().filter(|id| *id > 0).ok_or("Invalid session")?),
        };
        return tasks(db, state, session, before, &p["task"]).await;
    } else if let (Some(id), Some(conversation)) = (view["Transcript"]["session"].as_i64(), view["Transcript"]["conversation"].as_i64()) {
        directory::local_transcript(db, id, conversation, before, 21)
            .await
            .map_err(failed)?
            .into_iter()
            .map(|r| json!({"Message":{"id":r.id,"sender":r.sender,"agent":r.agent,"body":r.body,"reply_to":r.reply_to}}))
            .collect()
    } else {
        return Err("Unknown directory view");
    };
    Ok(Value::Array(values))
}

/// The person's task board: their withdraw or reassign first, if they asked one, then the tasks
/// in `state`, of one session when the person has one selected.
async fn tasks(db: &PGlite, state: &str, session: Option<i64>, before: Option<i64>, action: &Value) -> Result<Value, &'static str> {
    use crate::tasks::{State, local};
    let state = State::from_code(state).ok_or("Unknown task state")?;
    if let Some(task) = action["Withdraw"].as_i64() {
        local::local_withdraw(db, task).await.map_err(|_| "The task can't be withdrawn")?;
    } else if let (Some(task), Some(session)) = (action["Reassign"]["task"].as_i64(), action["Reassign"]["session"].as_i64()) {
        local::local_reassign(db, task, session).await.map_err(|_| "The task can't be reassigned")?;
    } else if !action.is_null() {
        return Err("Unknown task action");
    }
    let rows = local::local_session_page(db, state, session, before, 21).await.map_err(|_| "Task board unavailable")?;
    Ok(Value::Array(rows.into_iter().map(task_row).collect()))
}

/// A task of the board, as the window reads it.
fn task_row(r: crate::tasks::local::BoardRow) -> Value {
    use crate::tasks::For;
    let (for_session, for_conversation) = match r.for_whom {
        For::Anyone => (None, None),
        For::Session(id) => (Some(id), None),
        For::Conversation(id) => (None, Some(id)),
    };
    json!({"Task":{"id":r.id,"title":r.title,"offerer":r.offerer,"agent":r.agent,"for_session":for_session,
        "for_conversation":for_conversation,"claimer":r.claimer,"result":r.result}})
}
fn selected_path(p: &Value, operation: &str) -> Option<std::path::PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let field = if operation == "Save" { "saveBytes" } else { "restoreBytes" };
        if let Some(bytes) = p.get(field) {
            let path = std::path::PathBuf::from(std::ffi::OsString::from_vec(serde_json::from_value(bytes.clone()).ok()?));
            return path.is_absolute().then_some(path);
        }
    }
    p[operation].as_str().map(Path::new).filter(|p| p.is_absolute()).map(Path::to_path_buf)
}
pub(super) async fn storage(db: &PGlite, p: &Value) -> Result<Value, &'static str> {
    let session = if let Some(id) = p["Usage"].as_i64() {
        id
    } else if let (Some(id), Some(run), Some(agent)) = (p["Limits"]["session"].as_i64(), p["Limits"]["run"].as_i64(), p["Limits"]["agent"].as_i64()) {
        scratch::local_set_limits(db, run, agent).await.map_err(|_| "Invalid limits")?;
        id
    } else if let Some(id) = p["DropTables"].as_i64() {
        drop_tables(db, id).await?;
        id
    } else if let (Some(id), Some(keep)) = (p["KeepTables"]["session"].as_i64(), p["KeepTables"]["keep"].as_bool()) {
        keep_tables(db, id, keep).await?;
        id
    } else if let Some(path) = selected_path(p, "Save") {
        let bytes = backup::save(db).await.map_err(|_| "Could not create backup")?;
        craft_atomic::WriteOptions::default()
            .with_new_file_permissions(craft_atomic::NewFilePermissions::Private)
            .atomic_write_custom(&craft_atomic::RealFs, craft_atomic::RenameRetry::platform(), &path, &bytes)
            .map_err(|_| "Could not write backup")?;
        return Ok(Value::Null);
    } else if let Some(path) = selected_path(p, "Restore") {
        let mut bytes = Vec::new();
        std::fs::File::open(path).and_then(|f| f.take(64 * 1024 * 1024 + 1).read_to_end(&mut bytes)).map_err(|_| "Could not read backup")?;
        backup::restore(db, &bytes).await.map_err(|_| "Invalid backup")?;
        return Ok(Value::Null);
    } else {
        return Err("Invalid storage request");
    };
    let u = scratch::local_usage(db, session).await.map_err(|_| "Unavailable run")?;
    let kept = tables_kept(db, session).await?;
    Ok(json!({"run":u.run_bytes,"agent":u.agent_bytes,"run_limit":u.run_limit,"agent_limit":u.agent_limit,"tables":u.tables,"kept":kept}))
}

/// The person keeps an ended run's tables past the days they're kept, or stops keeping them.
async fn keep_tables(db: &PGlite, session: i64, keep: bool) -> Result<(), &'static str> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    return scratch::tables::local_keep(db, session, keep).await.map_err(|_| "The run's tables couldn't be kept");
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (db, session, keep);
        Err("This store has no scratch tables")
    }
}

/// Whether the person keeps a run's tables; never, where the store has none.
async fn tables_kept(db: &PGlite, session: i64) -> Result<bool, &'static str> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    return scratch::tables::local_expiry(db, session).await.map(|expiry| expiry.kept).map_err(|_| "Unavailable run");
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (db, session);
        Ok(false)
    }
}

/// The person drops a run's scratch tables, where the store has them.
async fn drop_tables(db: &PGlite, session: i64) -> Result<(), &'static str> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    return scratch::tables::local_drop(db, session).await.map_err(|_| "The run's tables couldn't be dropped");
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (db, session);
        Err("This store has no scratch tables")
    }
}
