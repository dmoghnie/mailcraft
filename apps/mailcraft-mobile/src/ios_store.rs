//! The extension owns one PostgreSQL connection and serializes requests, including close.
use std::fs::File;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use mailcraft_agent_store::{PGlite, phone_tools};
use serde_json::{Value, json};

struct Database {
    path: PathBuf,
    connection: PGlite,
    _lock: File,
}

static DATABASE: Mutex<Option<Database>> = Mutex::new(None);

pub(super) fn request(path: &str, request: &str) -> String {
    if request.len() > 512 * 1024 {
        return json!({"error":"Storage request exceeds the size limit"}).to_string();
    }
    let Ok(request) = serde_json::from_str::<Value>(request) else {
        return json!({"error":"Invalid storage request"}).to_string();
    };
    let mut db = DATABASE.lock().unwrap_or_else(PoisonError::into_inner);
    let result = pollster::block_on(async {
        match request["method"].as_str() {
            Some("list") => Ok(json!(phone_tools::catalog())),
            Some("close") => {
                if let Some(db) = db.take() {
                    db.connection.close().await.map_err(|_| "Could not close agent storage")?;
                }
                Ok(Value::Null)
            }
            Some("call") => {
                let path = PathBuf::from(path);
                if !path.is_absolute() {
                    return Err("Missing agent storage directory");
                }
                if db.is_none() {
                    let lock = std::fs::OpenOptions::new()
                        .create(true)
                        .truncate(false)
                        .write(true)
                        .read(true)
                        .open(path.join("mailcraft-helper.lock"))
                        .map_err(|_| "Could not open agent storage")?;
                    lock.try_lock().map_err(|_| "Agent storage is already open")?;
                    let connection = mailcraft_agent_store::open_phone_helper(&path).await.map_err(|_| "Could not open agent storage")?;
                    *db = Some(Database { connection, path: path.clone(), _lock: lock });
                }
                let db = db.as_ref().filter(|d| d.path == path).ok_or("Agent storage directory changed")?;
                phone_tools::call(&db.connection, &request["params"]).await
            }
            _ => Err("Unknown storage operation"),
        }
    });
    match result {
        Ok(value) => json!({"value":value}).to_string(),
        Err(reason) => json!({"error":reason}).to_string(),
    }
}
