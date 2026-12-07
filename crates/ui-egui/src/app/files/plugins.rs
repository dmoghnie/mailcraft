//! The plugin picker imports a disabled bundle for review in the Library.
use crate::*;

impl MailApp {
    pub(crate) fn export_plugin(&mut self, id: &str) {
        let suggested = format!("{id}.json");
        if self.services.downloads() {
            match self
                .session
                .run("plugin.export", &json!({"id":id}))
                .and_then(|v| serde_json::to_vec_pretty(&v).map_err(|e| mailcraft_engine::CmdError::Failed(e.to_string())))
            {
                Ok(bytes) => self.services.download(&suggested, &bytes),
                Err(e) => self.session.notice(e.to_string(), true),
            }
        } else if let Some(path) = self.services.save_path(&suggested)
            && let Err(e) = self.session.run("plugin.exportFile", &json!({"id":id,"path":path}))
        {
            self.session.notice(e.to_string(), true);
        }
    }

    pub(crate) fn import_plugin(&mut self) {
        if self.services.pick_later(&crate::Picked::Plugin) {
            return;
        }
        if let Some(path) = self.services.pick_files().into_iter().next()
            && let Err(e) = self.session.run("plugin.importFile", &json!({"path":path}))
        {
            self.session.notice(e.to_string(), true);
        }
    }

    pub(crate) fn plugin_picked(&mut self, data: &[u8]) {
        if let Err(e) = self.session.import_plugin_bytes(data) {
            self.session.notice(e.to_string(), true);
        }
    }
}
