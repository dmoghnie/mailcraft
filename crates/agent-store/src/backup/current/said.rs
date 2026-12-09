//! What two small files beside the store say, read from their bytes alone: the open marker beside
//! its folder, and this computer's id in the user's cache folder. Both come from the disk, so
//! both are hostile; `fuzz/fuzz_targets/store/agent_open_marker.rs` reads them from any bytes.
use serde_json::Value;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// Whether the open marker's bytes `named` name another path than `cluster`, another computer
/// than `here`, or another folder than `folder` (the one at that path now). An empty marker
/// names nothing; what either side doesn't know can't differ.
pub(super) fn names_another(named: &[u8], cluster: &Path, here: Option<&str>, folder: Option<u64>) -> bool {
    if named.is_empty() {
        return false;
    }
    let Ok(Value::Object(said)) = serde_json::from_slice::<Value>(named) else {
        // A marker from before it said more than the path.
        return named != cluster.as_os_str().as_bytes();
    };
    let elsewhere = said.get("path").and_then(Value::as_str) != Some(cluster.to_string_lossy().as_ref());
    let other_computer = matches!((said.get("computer").and_then(Value::as_str), here), (Some(then), Some(now)) if then != now);
    let other_folder = matches!((said.get("folder").and_then(Value::as_u64), folder), (Some(then), Some(now)) if then != now);
    elsewhere || other_computer || other_folder
}

/// This computer's id in its file's `text`: 32 hexadecimal digits, with spaces around them or none.
pub(super) fn computer_id(text: &str) -> Option<String> {
    let id = text.trim();
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_owned())
}
