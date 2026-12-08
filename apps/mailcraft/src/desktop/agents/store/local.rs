//! The local window originates these requests. The external control channel has no route to them.
use super::Bridge;
use mailcraft_ui_egui::{DirectoryRequest, StorageRequest};
use serde_json::json;

pub(super) fn directory(bridge: &mut Bridge, req: DirectoryRequest) {
    let args = json!({"view":req.view,"search":req.search,"before":req.before,"task":req.task});
    let result =
        bridge.call("local.directory", &args, || false).and_then(|v| serde_json::from_value(v).map_err(|_| "Invalid directory response".into()));
    let _ = req.reply.send(result);
}
pub(super) fn storage(bridge: &mut Bridge, req: StorageRequest) {
    #[cfg(unix)]
    let work = {
        use mailcraft_ui_egui::StorageWork;
        use std::os::unix::ffi::OsStrExt;
        match req.work {
            StorageWork::Save(path) => Ok(json!({"saveBytes":path.as_os_str().as_bytes()})),
            StorageWork::Restore(path) => Ok(json!({"restoreBytes":path.as_os_str().as_bytes()})),
            work => serde_json::to_value(work),
        }
    };
    #[cfg(windows)]
    let work = serde_json::to_value(req.work);
    let result = work
        .map_err(|_| "Invalid storage parameters".to_owned())
        .and_then(|v| bridge.call("local.storage", &v, || false))
        .and_then(|v| serde_json::from_value(v).map_err(|_| "Invalid storage response".into()));
    let _ = req.reply.send(result);
}
