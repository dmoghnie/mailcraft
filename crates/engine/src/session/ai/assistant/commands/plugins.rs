//! Inspect and restore the versioned libraries. Import never turns resources on.
use super::*;
use mailcraft_store::{
    Store, StoreError,
    plugins::{Bundle, Permissions, Resources},
};
use serde::Deserialize;
use std::collections::BTreeSet;

const LIBRARIES: [Resources; 4] = [Resources::Scripts, Resources::Skills, Resources::Automations, Resources::Servers];

fn failure(e: StoreError) -> CmdError {
    CmdError::Failed(e.to_string())
}
fn store(s: &Session) -> Result<&Store, CmdError> {
    s.store.as_ref().ok_or_else(|| CmdError::Failed("the plugin library needs an open data folder".into()))
}
fn revision(v: &Value) -> Result<u64, CmdError> {
    v.get("revision").and_then(Value::as_u64).filter(|r| *r > 0).ok_or_else(|| CmdError::Params("a positive revision is required".into()))
}
fn reload(s: &mut Session, k: Resources) {
    match k {
        // Those gone with it told to the window, which forgets their agent sessions.
        Resources::Scripts => s.kept_reload(),
        Resources::Skills => s.ai.assistant.skills = None,
        Resources::Automations => s.ai.assistant.automations.reload_list(),
        Resources::Servers => {
            if let Err(e) = s.plugin_servers_load() {
                s.prefs.ai.mcp.clear();
                s.notice(e.to_string(), true);
            }
        }
    }
}

fn validate(bundle: &Bundle, k: Resources) -> Result<Vec<String>, CmdError> {
    bundle.validate().map_err(failure)?;
    // External servers run outside MailCraft's tool dispatcher.
    if (k == Resources::Servers || bundle.permissions.session_permissions)
        && bundle.permissions != (Permissions { session_permissions: true, ..Default::default() })
    {
        return Err(CmdError::Params("these resources require the existing session permissions".into()));
    }
    let names = match k {
        Resources::Scripts => bundle_scripts(k, bundle)?,
        Resources::Servers => k
            .decode::<crate::McpServer>(bundle.clone())
            .map_err(failure)?
            .into_iter()
            .enumerate()
            .map(|(i, server)| crate::session::ai::servers::imported_server(server, &bundle.id, i).map(|s| s.name))
            .collect::<Result<Vec<_>, _>>()?,
        Resources::Skills => k
            .decode::<skills::Skill>(bundle.clone())
            .map_err(failure)?
            .into_iter()
            .map(|s| skills::checked(s).map(|s| s.name))
            .collect::<Result<Vec<_>, _>>()
            .map_err(CmdError::Params)?,
        Resources::Automations => k
            .decode::<automations::Automation>(bundle.clone())
            .map_err(failure)?
            .into_iter()
            .map(|s| automations::checked(s).map(|s| s.name))
            .collect::<Result<Vec<_>, _>>()
            .map_err(CmdError::Params)?,
    };
    if names.iter().collect::<BTreeSet<_>>().len() != names.len() {
        return Err(CmdError::Params("resource names must be unique".into()));
    }
    Ok(names)
}

fn bundle_scripts(k: Resources, bundle: &Bundle) -> Result<Vec<String>, CmdError> {
    let rows = k.decode::<script::KeptScript>(bundle.clone()).map_err(failure)?;
    if rows.len() > 40 {
        return Err(CmdError::Params("at most 40 scripts per plugin".into()));
    }
    rows.into_iter().map(|s| script::check_import(s).map(|s| s.name).map_err(CmdError::Params)).collect()
}

fn existing_names(s: &mut Session, k: Resources) -> Result<BTreeSet<String>, CmdError> {
    Ok(match k {
        Resources::Servers => {
            s.plugin_servers_load()?;
            s.prefs.ai.mcp.iter().map(|r| r.name.clone()).collect()
        }
        Resources::Scripts => {
            s.kept_load();
            s.ai.assistant.kept_scripts().iter().map(|r| r.name.clone()).collect()
        }
        Resources::Skills => {
            s.skills_load();
            s.skills().iter().map(|r| r.name.clone()).collect()
        }
        Resources::Automations => {
            s.automations_load();
            s.ai.assistant.automations().iter().map(|r| r.name.clone()).collect()
        }
    })
}

fn list(s: &mut Session, _: &Value) -> CmdResult {
    // Opening the Library discovers existing resources even before the first chat.
    s.kept_load();
    s.skills_load();
    s.automations_load();
    s.plugin_servers_load()?;
    let store = store(s)?;
    let mut rows = Vec::new();
    for id in store.plugin_ids().map_err(failure)? {
        if let Some(state) = store.plugin_state(&id).map_err(failure)? {
            let b = store.plugin_revision(&id, state.revision).map_err(failure)?;
            let programs = if b.component(Resources::Servers).is_some() {
                Resources::Servers
                    .decode::<crate::McpServer>(b.clone())
                    .map_err(failure)?
                    .into_iter()
                    .map(|m| match m.target {
                        mailcraft_model::McpTarget::Program { command, args, key_env } => {
                            json!({"name":m.name,"command":command,"args":args,"keyEnv":key_env})
                        }
                        mailcraft_model::McpTarget::Web { url, .. } => json!({"name":m.name,"url":url}),
                    })
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            rows.push(json!({"servers":programs,"kind":b.kind,"id":b.id,"name":b.name,"author":b.author,"about":b.about,"version":b.version,"permissions":b.permissions,"revision":state.revision,"enabled":state.enabled}));
        }
    }
    Ok(json!({"plugins":rows}))
}

const MAX_ARCHIVE: usize = 12 * 1024 * 1024 + 64 * 1024;
impl Session {
    pub fn import_plugin_bytes(&mut self, bytes: &[u8]) -> CmdResult {
        if bytes.len() > MAX_ARCHIVE {
            return Err(CmdError::Params("plugin file exceeds the size limit".into()));
        }
        let package: Value = serde_json::from_slice(bytes).map_err(|_| CmdError::Params("invalid plugin file".into()))?;
        self.run("plugin.import", &package)
    }

    pub fn refresh_plugin_library(&mut self) {
        let generation = self.store.as_ref().map_or(0, Store::plugin_generation);
        if self.ai.assistant.plugin_rows.as_ref().is_some_and(|(v, _)| *v == generation) {
            return;
        }
        let rows = list(self, &Value::Null)
            .map(|mut page| page["plugins"].as_array_mut().map(std::mem::take).unwrap_or_default())
            .map_err(|e| e.to_string());
        self.ai.assistant.plugin_rows = Some((self.store.as_ref().map_or(0, Store::plugin_generation), rows));
    }

    pub fn plugin_library(&self) -> Result<&[Value], &str> {
        match &self.ai.assistant.plugin_rows {
            Some((_, Ok(rows))) => Ok(rows),
            Some((_, Err(e))) => Err(e),
            None => Ok(&[]),
        }
    }
}

fn restore(s: &mut Session, v: &Value) -> CmdResult {
    let id = p::req_str(v, "id")?;
    let rev = revision(v)?;
    let earlier = v
        .get("from")
        .and_then(Value::as_u64)
        .filter(|r| *r > 0 && *r < rev)
        .ok_or_else(|| CmdError::Params("an earlier revision is required".into()))?;
    let mut past = store(s)?.plugin_revision(id, earlier).map_err(failure)?;
    let current = store(s)?.plugin_revision(id, rev).map_err(failure)?;
    let kinds = past.kinds();
    for &k in &kinds {
        let restored = validate(&past, k)?;
        let current_names = if current.component(k).is_some() { validate(&current, k)? } else { Vec::new() };
        let occupied = existing_names(s, k)?;
        if restored.iter().any(|n| occupied.contains(n) && !current_names.contains(n)) {
            return Err(CmdError::Params("another plugin already provides a name from this revision".into()));
        }
    }
    let k = Resources::Scripts;
    if kinds.contains(&k) {
        let now = k.decode::<script::KeptScript>(current.clone()).map_err(failure)?;
        let mut rows = k.decode::<script::KeptScript>(past.clone()).map_err(failure)?;
        if now.iter().any(|r| r.pinned && !rows.iter().any(|old| old.name == r.name)) {
            return Err(CmdError::Params("unpin scripts that the earlier revision would remove first".into()));
        }
        for row in &mut rows {
            if let Some(n) = now.iter().find(|r| r.name == row.name) {
                row.pinned = n.pinned;
                row.direct_runs = n.direct_runs;
                row.nested_runs = n.nested_runs;
                row.last_nested_use = n.last_nested_use;
                row.last_direct_use = n.last_direct_use;
                row.assessment.clone_from(&n.assessment);
                if row.code == n.code {
                    row.observed_helpers.clone_from(&n.observed_helpers);
                }
                if row.pinned && row.retired {
                    row.retired = false;
                }
            }
        }
        past.set_component(k, k.files(&rows).map_err(failure)?);
    }
    let state = store(s)?.plugin_put(&past, Some(rev)).map_err(failure)?;
    for k in kinds {
        reload(s, k);
    }
    Ok(json!(state))
}

#[cfg(not(target_arch = "wasm32"))]
fn import_file(s: &mut Session, v: &Value) -> CmdResult {
    use std::io::Read;
    let path = std::path::Path::new(p::req_str(v, "path")?);
    if path.is_dir() {
        let bundle = Bundle::from_folder(path).map_err(failure)?;
        return s.run("plugin.import", &json!({"bundle":bundle}));
    }
    let file = std::fs::File::open(path).map_err(|e| CmdError::Failed(e.to_string()))?;
    if !file.metadata().map_err(|e| CmdError::Failed(e.to_string()))?.is_file() {
        return Err(CmdError::Params("expected a plugin file".into()));
    }
    let mut bytes = Vec::new();
    file.take(MAX_ARCHIVE as u64 + 1).read_to_end(&mut bytes).map_err(|e| CmdError::Failed(e.to_string()))?;
    s.import_plugin_bytes(&bytes)
}

#[cfg(not(target_arch = "wasm32"))]
fn export_file(s: &mut Session, v: &Value) -> CmdResult {
    let path = std::path::Path::new(p::req_str(v, "path")?);
    let package = s.run("plugin.export", v)?;
    if v.get("folder") == Some(&Value::Bool(true)) {
        let bundle = Bundle::deserialize(&package["bundle"]).map_err(|_| CmdError::Failed("invalid stored plugin".into()))?;
        bundle.to_folder(path).map_err(failure)?;
    } else {
        let data = serde_json::to_vec_pretty(&package).map_err(|e| CmdError::Failed(e.to_string()))?;
        mailcraft_store::write_atomic(path, &data).map_err(failure)?;
    }
    Ok(json!({"id":v["id"]}))
}

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        #[cfg(not(target_arch = "wasm32"))]
        CommandSpec::new("plugin.importFile", "Import a plugin from a file or folder", WHERE, import_file).params(r#"{"path":string}"#),
        #[cfg(not(target_arch = "wasm32"))]
        CommandSpec::new("plugin.exportFile", "Export a plugin to a file or folder", WHERE, export_file)
            .params(r#"{"path":string,"id":string,"revision"?:integer,"folder"?:bool}"#),
        CommandSpec::new("plugin.restore", "Restore a plugin revision", WHERE, restore).params(r#"{"id":string,"revision":integer,"from":integer}"#),
        CommandSpec::new("plugin.list", "List the plugin library", WHERE, list),
        CommandSpec::new("plugin.export", "Export a plugin revision", WHERE, |s, v| {
            let id = p::req_str(v, "id")?;
            let store = store(s)?;
            let state = store.plugin_state(id).map_err(failure)?.ok_or_else(|| CmdError::Params("unknown plugin".into()))?;
            let rev = if v.get("revision").is_some() { revision(v)? } else { state.revision };
            let mut b = store.plugin_revision(id, rev).map_err(failure)?;
            if b.component(Resources::Servers).is_some() {
                let mut rows = Resources::Servers.decode::<crate::McpServer>(b.clone()).map_err(failure)?;
                for m in &mut rows {
                    m.has_key = false;
                    if let mailcraft_model::McpTarget::Web { oauth, .. } = &mut m.target {
                        *oauth = None;
                    }
                }
                b.set_component(Resources::Servers, Resources::Servers.files(&rows).map_err(failure)?);
            }
            Ok(json!({"bundle":b}))
        })
        .params(r#"{"id":string,"revision"?:integer}"#),
        CommandSpec::new("plugin.import", "Import a plugin for review", WHERE, |s, v| {
            let mut b: Bundle = Bundle::deserialize(v.get("bundle").ok_or_else(|| CmdError::Params("bundle required".into()))?)
                .map_err(|_| CmdError::Params("invalid bundle".into()))?;
            let k = b.kind;
            if LIBRARIES.iter().any(|r| r.id() == b.id && *r != k) {
                return Err(CmdError::Params("reserved plugin identifier".into()));
            }
            let kinds = b.kinds();
            for &k in &kinds {
                validate(&b, k)?;
                existing_names(s, k)?;
            }
            let servers = Resources::Servers;
            if kinds.contains(&servers) {
                let rows = servers
                    .decode::<crate::McpServer>(b.clone())
                    .map_err(failure)?
                    .into_iter()
                    .enumerate()
                    .map(|(i, m)| crate::session::ai::servers::imported_server(m, &b.id, i))
                    .collect::<Result<Vec<_>, _>>()?;
                b.set_component(servers, servers.files(&rows).map_err(failure)?);
            }
            let state = store(s)?.plugin_put(&b, None).map_err(failure)?;
            for k in kinds {
                reload(s, k);
            }
            Ok(json!(state))
        })
        .params(r#"{"bundle":object}"#),
        CommandSpec::new("plugin.turn", "Approve or turn off a plugin revision", WHERE, |s, v| {
            let id = p::req_str(v, "id")?;
            let rev = revision(v)?;
            let on = p::bool(v, "on").ok_or_else(|| CmdError::Params("on must be true or false".into()))?;
            let bundle = store(s)?.plugin_revision(id, rev).map_err(failure)?;
            let kinds = bundle.kinds();
            let current = store(s)?.plugin_state(id).map_err(failure)?.ok_or_else(|| CmdError::Params("unknown plugin".into()))?;
            if on && !current.enabled {
                for &k in &kinds {
                    let names = validate(&bundle, k)?;
                    let existing = existing_names(s, k)?;
                    if names.iter().any(|n| existing.contains(n)) {
                        return Err(CmdError::Params("a resource has the same name in another enabled plugin".into()));
                    }
                }
            }
            if kinds.contains(&Resources::Scripts) {
                // Read as they are before, for those turned off to be told gone.
                s.kept_load();
            }
            let state = store(s)?.plugin_enable(id, rev, on).map_err(failure)?;
            if !on && kinds.contains(&Resources::Scripts) {
                let names = Resources::Scripts.decode::<script::KeptScript>(bundle).map_err(failure)?.into_iter().map(|r| r.name).collect();
                s.close_plugin_browsers(&names);
            }
            for k in kinds {
                reload(s, k);
            }
            Ok(json!(state))
        })
        .params(r#"{"id":string,"revision":integer,"on":bool}"#),
    ]
}
