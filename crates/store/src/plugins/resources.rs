//! Keep an existing library's public names, order and metadata while splitting out editable sources.
use super::*;
use serde::de::DeserializeOwned;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Resources {
    Scripts,
    Skills,
    Automations,
    Servers,
}

impl Resources {
    pub const ALL: [Self; 4] = [Self::Scripts, Self::Skills, Self::Automations, Self::Servers];
    pub fn directory(self) -> &'static str {
        match self {
            Self::Scripts => "scripts",
            Self::Skills => "skills",
            Self::Automations => "automations",
            Self::Servers => "servers",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Scripts => "kept-scripts",
            Self::Skills => "kept-skills",
            Self::Automations => "kept-automations",
            Self::Servers => "kept-servers",
        }
    }

    fn legacy(self) -> &'static str {
        match self {
            Self::Scripts => "ai-scripts.json",
            Self::Skills => "ai-skills.json",
            Self::Automations => "ai-automations.json",
            Self::Servers => "unused-servers.json",
        }
    }

    fn source(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Scripts => Some(("code", "rhai")),
            Self::Skills => Some(("instructions", "md")),
            Self::Automations | Self::Servers => None,
        }
    }

    fn file(self, item: &Value, i: usize, ext: &str) -> String {
        if matches!(self, Self::Scripts)
            && let Some(name) = item.get("name").and_then(Value::as_str).filter(|s| identifier(s))
        {
            return format!("{name}.{ext}");
        }
        format!("item-{i}.{ext}")
    }

    pub fn files<T: Serialize>(self, rows: &[T]) -> Result<BTreeMap<String, String>> {
        Ok(self.bundle(rows)?.files)
    }

    fn bundle<T: Serialize>(self, rows: &[T]) -> Result<Bundle> {
        let mut files = BTreeMap::new();
        let mut metadata = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let mut item = serde_json::to_value(row).map_err(|_| invalid("invalid resource metadata"))?;
            if let Some((field, ext)) = self.source() {
                let name = self.file(&item, i, ext);
                let source = item
                    .as_object_mut()
                    .and_then(|m| m.remove(field))
                    .and_then(|v| if let Value::String(s) = v { Some(s) } else { None })
                    .ok_or_else(|| invalid("missing resource source"))?;
                if files.insert(name, source).is_some() {
                    return Err(invalid("duplicate resource name"));
                }
            }
            metadata.push(item);
        }
        files.insert("resources.json".into(), serde_json::to_string(&metadata).map_err(|_| invalid("invalid resources"))?);
        Ok(Bundle {
            id: self.id().into(),
            kind: self,
            name: match self {
                Self::Scripts => "Kept scripts",
                Self::Skills => "Kept skills",
                Self::Servers => "Kept MCP servers",
                Self::Automations => "Kept automations",
            }
            .into(),
            about: "Kept in MailCraft".into(),
            author: "unknown".into(),
            version: "1".into(),
            permissions: Permissions { session_permissions: true, ..Default::default() },
            files,
        })
    }

    pub fn decode<T: DeserializeOwned>(self, bundle: Bundle) -> Result<Vec<T>> {
        let mut bundle = bundle.component(self).ok_or_else(|| invalid("missing resource component"))?;
        let metadata = bundle.files.remove("resources.json").ok_or_else(|| invalid("missing resource metadata"))?;
        let mut rows: Vec<Value> = serde_json::from_str(&metadata).map_err(|_| invalid("invalid resource metadata"))?;
        for (i, row) in rows.iter_mut().enumerate() {
            if let Some((field, ext)) = self.source() {
                let source = bundle.files.remove(&self.file(row, i, ext)).ok_or_else(|| invalid("missing resource source"))?;
                row.as_object_mut().ok_or_else(|| invalid("invalid resource metadata"))?.insert(field.into(), Value::String(source));
            }
        }
        if !bundle.files.is_empty() {
            return Err(invalid("unexpected resource files"));
        }
        rows.into_iter().map(|row| serde_json::from_value(row).map_err(|_| invalid("invalid resource record"))).collect()
    }

    /// Migrate only once. Preserve the old document as recovery material when disk writes fail.
    pub fn load<T: DeserializeOwned + Serialize>(self, store: &Store, defaults: impl FnOnce() -> Vec<T>) -> Result<Option<Vec<T>>> {
        Ok(self.load_owned(store, defaults)?.map(|rows| rows.into_iter().map(|(_, row)| row).collect()))
    }

    /// As [`Resources::load`], each row with the id of the plugin it comes from, or `None` for
    /// one of the person's own library (or the defaults): what's the plugin's alone, such as a
    /// kept script's agent session, is told apart by it rather than by what its file says.
    pub fn load_owned<T: DeserializeOwned + Serialize>(
        self,
        store: &Store,
        defaults: impl FnOnce() -> Vec<T>,
    ) -> Result<Option<Vec<(Option<String>, T)>>> {
        let base = if let Some(state) = store.plugin_state(self.id())? {
            if state.enabled { Some(self.decode(store.plugin_revision(self.id(), state.revision)?)?) } else { Some(Vec::new()) }
        } else {
            let old: Option<Vec<T>> = if self == Self::Servers { None } else { store.load_doc(self.legacy())? };
            if let Some(rows) = &old
                && let Err(error) = self.save_at(store, self.id(), rows)
            {
                log::warn!("could not migrate {}: {error}", self.id());
            }
            old
        };
        let mut base = base.map(|rows| rows.into_iter().map(|row| (None, row)).collect::<Vec<_>>());
        let extra = self.extra(store)?;
        if !extra.is_empty() {
            let rows = base.get_or_insert_with(|| defaults().into_iter().map(|row| (None, row)).collect());
            for bundle in extra {
                let id = bundle.id.clone();
                rows.extend(self.decode(bundle)?.into_iter().map(|row| (Some(id.clone()), row)));
            }
        }
        Ok(base)
    }

    fn extra(self, store: &Store) -> Result<Vec<Bundle>> {
        let mut bundles = Vec::new();
        for id in store.plugin_ids()? {
            if id == self.id() {
                continue;
            }
            if let Some(state) = store.plugin_state(&id)?
                && state.enabled
            {
                let b = store.plugin_revision(&id, state.revision)?;
                if b.component(self).is_some() {
                    bundles.push(b);
                }
            }
        }
        Ok(bundles)
    }

    pub fn restricted(self, store: &Store) -> Result<BTreeMap<String, Permissions>> {
        let mut scopes = BTreeMap::new();
        for id in store.plugin_ids()? {
            let Some(state) = store.plugin_state(&id)? else { continue };
            if !state.enabled {
                continue;
            }
            let bundle = store.plugin_revision(&id, state.revision)?;
            if bundle.component(self).is_none() || bundle.permissions.session_permissions {
                continue;
            }
            let scope = bundle.permissions.clone();
            for item in self.decode::<Value>(bundle)? {
                let name = item.get("name").and_then(Value::as_str).ok_or_else(|| invalid("unnamed resource"))?;
                if scopes.insert(name.to_owned(), scope.clone()).is_some() {
                    return Err(invalid("duplicate resource"));
                }
            }
        }
        Ok(scopes)
    }

    pub fn managed_count(self, store: &Store) -> Result<Option<usize>> {
        let Some(state) = store.plugin_state(self.id())? else { return Ok(None) };
        Ok(Some(self.decode::<Value>(store.plugin_revision(self.id(), state.revision)?)?.len()))
    }

    fn same_definitions(self, first: &Bundle, second: &Bundle) -> Result<bool> {
        let stripped = |bundle: &Bundle| -> Result<Bundle> {
            let mut projection = bundle.clone();
            let metadata = projection.files.get_mut("resources.json").ok_or_else(|| invalid("missing resource metadata"))?;
            let mut rows: Vec<Value> = serde_json::from_str(metadata).map_err(|_| invalid("invalid resource metadata"))?;
            let fields: &[&str] = match self {
                // A script's id isn't what it does: a plugin's is made, never written, whatever
                // its file said (the agent session it's kept under is the plugin's own).
                Self::Scripts => &["id", "lastDirectUse", "lastNestedUse", "directRuns", "nestedRuns", "observedHelpers"],
                // Which agent an automation is a trigger of isn't what it does either: naming
                // one (the first time agents are read) makes no new revision of a plugin.
                Self::Automations => &["after", "last", "pendingReports", "agent"],
                Self::Skills | Self::Servers => &[],
            };
            for row in &mut rows {
                if let Some(m) = row.as_object_mut() {
                    for field in fields {
                        m.remove(*field);
                    }
                }
            }
            *metadata = serde_json::to_string(&rows).map_err(|_| invalid("invalid resource metadata"))?;
            Ok(projection)
        };
        Ok(stripped(first)? == stripped(second)?)
    }

    /// Replace one script in the revision that owns its old name. A renamed script must
    /// keep its plugin's approval, including when another session edits or disables it.
    pub fn rename_script<T: Serialize>(store: &Store, old: &str, script: &T, defaults: impl FnOnce() -> Vec<T>) -> Result<()> {
        let kind = Self::Scripts;
        let guard = lock(&store.plugin_writes);
        let next = serde_json::to_value(script).map_err(|_| invalid("invalid script"))?;
        let name = next["name"].as_str().ok_or_else(|| invalid("unnamed script"))?;
        let mut owner = None;
        let mut active = kind.extra(store)?;
        let managed = store.plugin_state(kind.id())?;
        match &managed {
            Some(state) if state.enabled => active.push(store.plugin_revision(kind.id(), state.revision)?),
            None => active.push(kind.bundle(&defaults())?),
            Some(_) => {}
        }
        for bundle in active {
            let mut rows = kind.decode::<Value>(bundle.clone())?;
            if rows.iter().any(|row| row["name"] == name) {
                return Err(invalid("that script name is already in use"));
            }
            if let Some(row) = rows.iter_mut().find(|row| row["name"] == old) {
                if owner.is_some() {
                    return Err(invalid("the script owner is ambiguous"));
                }
                *row = next.clone();
                owner = Some((bundle, rows));
            }
        }
        let (mut bundle, rows) = owner.ok_or_else(|| invalid("the original script is no longer available"))?;
        let expected = store.plugin_state(&bundle.id)?.map(|state| state.revision);
        bundle.set_component(kind, kind.files(&rows)?);
        store.put_plugin_locked(&bundle, expected, true, &guard)?;
        Ok(())
    }

    /// Every kept copy of this library's sources rewritten by `rewrite` where it gives new
    /// text: each revision of every plugin, and the document they were migrated from (kept as
    /// it was). How many were rewritten.
    pub fn rewrite_sources(self, store: &Store, rewrite: impl Fn(&str) -> Option<String>) -> Result<usize> {
        let Some((field, ext)) = self.source() else { return Ok(0) };
        let mut changed = store.plugin_rewrite_sources(ext, &rewrite)?;
        if self != Self::Servers {
            // A damaged one is left as it is: it's read by nothing once migrated.
            let mut old: Vec<Value> = store.load_doc(self.legacy()).unwrap_or_else(|e| {
                log::warn!("{} couldn't be read to clear it: {e}", self.legacy());
                Vec::new()
            });
            let mut any = false;
            for row in &mut old {
                if let Some(Value::String(text)) = row.get_mut(field)
                    && let Some(next) = rewrite(text).filter(|n| n != text)
                {
                    *text = next;
                    any = true;
                }
            }
            if any {
                store.save_doc(self.legacy(), &old)?;
                changed += 1;
            }
        }
        Ok(changed)
    }

    pub fn save<T: Serialize>(self, store: &Store, rows: &[T]) -> Result<()> {
        let extra = self.extra(store)?;
        if extra.is_empty() {
            return self.save_at(store, self.id(), rows);
        }
        let mut owners = BTreeMap::new();
        let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for bundle in extra {
            let id = bundle.id.clone();
            grouped.insert(id.clone(), Vec::new());
            for row in self.decode::<Value>(bundle)? {
                if let Some(name) = row.get("name").and_then(Value::as_str) {
                    owners.insert(name.to_owned(), id.clone());
                }
            }
        }
        for row in rows {
            let value = serde_json::to_value(row).map_err(|_| invalid("invalid resource metadata"))?;
            let id = value.get("name").and_then(Value::as_str).and_then(|n| owners.get(n)).map_or(self.id(), String::as_str);
            grouped.entry(id.to_owned()).or_default().push(value);
        }
        for (id, rows) in grouped {
            self.save_at(store, &id, &rows)?;
        }
        Ok(())
    }

    fn save_at<T: Serialize>(self, store: &Store, id: &str, rows: &[T]) -> Result<()> {
        let state = store.plugin_state(id)?;
        if state.as_ref().is_some_and(|s| !s.enabled) {
            return Err(invalid("enable the plugin before editing its resources"));
        }
        let mut next = self.bundle(rows)?;
        next.id = id.to_owned();
        if let Some(current) = &state {
            let previous = store.plugin_revision(id, current.revision)?;
            let files = std::mem::take(&mut next.files);
            next = previous.clone();
            next.set_component(self, files);
            if next != previous
                && self == previous.kind
                && matches!(self, Self::Scripts | Self::Automations)
                && self.same_definitions(&previous, &next)?
            {
                let _guard = lock(&store.plugin_writes);
                if store.plugin_state(id)?.as_ref() != Some(current) {
                    return Err(invalid("the plugin changed"));
                }
                let data = next.files.get("resources.json").ok_or_else(|| invalid("missing resource metadata"))?;
                if data.len() > MAX_FILE {
                    return Err(invalid("resource metadata exceeds the size limit"));
                }
                store.plugin_write(&store.plugin_folder(id)?.join(current.revision.to_string()).join("observations.json"), data.as_bytes())?;
                return Ok(());
            }
        }
        store.put_plugin(&next, state.map(|s| s.revision), true)?;
        Ok(())
    }
}
