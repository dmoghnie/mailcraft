//! The local window originates these requests. The external control channel has no route to them.
use super::Bridge;
use mailcraft_engine::DocsNotKept;
use mailcraft_engine::hub::{Deal, HubWrite, NotKept};
use mailcraft_ui_egui::{DirectoryRequest, DocumentsRequest, HubRequest, StorageRequest};
use serde_json::json;

pub(super) fn directory(bridge: &mut Bridge, req: DirectoryRequest) {
    let args = json!({"view":req.view,"search":req.search,"before":req.before,"task":req.task,"session":req.session,"end":req.end});
    let result =
        bridge.call("local.directory", &args, || false).and_then(|v| serde_json::from_value(v).map_err(|_| "Invalid directory response".into()));
    let _ = req.reply.send(result);
}
/// Record the person's answer to an agent's script draft, or that none came (`None`). The kept
/// script is in the plugin library already; a draft the store can't mark stays as it was.
pub(super) fn settle(bridge: &mut Bridge, draft: i64, kept: Option<bool>) {
    if let Err(e) = bridge.call("local.scriptSettle", &json!({"draft":draft,"kept":kept}), || false) {
        log::warn!("AI agents: the answer to script draft {draft} couldn't be recorded ({e})");
    }
}

/// Save the business hub's changes the person approved, all or none, and read every deal back.
/// A batch the store answers no to is refused, with every deal read again, so the window lets it
/// go rather than send it again and hold back every change after it; one that didn't reach the
/// store is sent again a little later.
pub(super) fn hub(bridge: &mut Bridge, req: HubRequest) {
    let mut save = |writes: &[HubWrite]| -> Result<Vec<Deal>, String> {
        let writes = serde_json::to_value(writes).map_err(|_| "Invalid deal changes".to_owned())?;
        let mut answer = bridge.call("local.hub", &json!({"writes": writes}), || false)?;
        serde_json::from_value(answer["deals"].take()).map_err(|_| "Invalid deals response".into())
    };
    let result = match save(&req.writes) {
        Ok(deals) => Ok(deals),
        Err(why) if why == super::STORE_REFUSED && !req.writes.is_empty() => match save(&[]) {
            Ok(deals) => Err(NotKept::Refused { why: "the agents' store refused it".into(), deals }),
            Err(why) => Err(NotKept::Unavailable(why)),
        },
        Err(why) => Err(NotKept::Unavailable(why)),
    };
    let _ = req.reply.send(result);
}

/// Keep a batch of the indexed documents' records (fork issue 213), all or none. One the store
/// answers no to is refused, so the window makes its whole copy again later rather than send it
/// again; one that didn't reach the store is sent again as it was.
pub(super) fn documents(bridge: &mut Bridge, req: DocumentsRequest) {
    let result = match serde_json::to_value(&req.writes) {
        Ok(writes) => match bridge.call("local.documents", &json!({"writes": writes}), || false) {
            Ok(_) => Ok(()),
            Err(why) if why == super::STORE_REFUSED => Err(DocsNotKept::Refused(why)),
            Err(why) => Err(DocsNotKept::Unavailable(why)),
        },
        Err(_) => Err(DocsNotKept::Refused("the records couldn't be written out".into())),
    };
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
