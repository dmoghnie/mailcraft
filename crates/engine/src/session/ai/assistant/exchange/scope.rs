//! Persist the identity and grant that started a chat. A disabled or replaced bundle must
//! never turn its existing chats into unrestricted sessions.
use super::*;
use mailcraft_store::{
    StoreError,
    plugins::{Bundle, Permissions, Resources},
};

fn failed(e: StoreError) -> CmdError {
    CmdError::Failed(e.to_string())
}

fn resource_on(kind: Resources, bundle: Bundle, name: &str) -> Result<Option<bool>, CmdError> {
    if bundle.component(kind).is_none() {
        return Ok(None);
    }
    Ok(kind.decode::<Value>(bundle).map_err(failed)?.iter().find(|row| row["name"] == name).map(|row| row["off"] != true && row["retired"] != true))
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PluginScope {
    id: String,
    kind: Resources,
    name: String,
    grant: Permissions,
    #[serde(default)]
    scripts: BTreeSet<String>,
}

impl PluginScope {
    /// The plugin it's of, by id.
    pub(crate) fn plugin(&self) -> &str {
        &self.id
    }
}

fn bundled_scripts(bundle: &Bundle) -> Result<BTreeSet<String>, CmdError> {
    if bundle.component(Resources::Scripts).is_none() {
        return Ok(BTreeSet::new());
    }
    Ok(Resources::Scripts
        .decode::<script::KeptScript>(bundle.clone())
        .map_err(failed)?
        .into_iter()
        .filter(|s| !s.off && !s.retired)
        .map(|s| s.name)
        .collect())
}

impl PluginScope {
    pub(in crate::session::ai::assistant) fn bundle_id(&self) -> &str {
        &self.id
    }

    pub(in crate::session::ai::assistant) fn allows_proposal(&self, s: &Session, chat: &Chat, call: &AiToolCall) -> bool {
        if self.grant.session_permissions {
            return true;
        }
        if !self.grant.propose_changes {
            return false;
        }
        match call.name.as_str() {
            "move_messages" | "delete_messages" | "mark_messages" | "categorize_messages" | changes::FOLLOW_UP => {
                call.input["ids"].as_array().is_some_and(|ids| {
                    ids.iter().all(|id| id.as_str().and_then(|id| chat.message_named(id)).is_some_and(|key| self.permits_account(&key.account)))
                })
            }
            // Its account named, and one the grant lets: never the one there is, unsaid, which
            // the grant may not.
            changes::CREATE_FOLDER | changes::ADD_RULE => call.input["account"].as_str().is_some_and(|a| self.permits_account(a.trim())),
            // The account of the rule it names, whichever it is.
            changes::CHANGE_RULE | changes::DELETE_RULE => {
                call.input["id"].as_str().and_then(|id| s.rule_account(id)).is_some_and(|a| self.permits_account(a))
            }
            _ => false,
        }
    }

    pub(crate) fn permits_account(&self, account: &str) -> bool {
        self.grant.session_permissions || self.grant.accounts.iter().any(|a| a == account)
    }
}

impl Session {
    pub(crate) fn plugin_scope(&self, kind: Resources, name: &str) -> Result<Option<PluginScope>, CmdError> {
        let Some(store) = &self.store else { return Ok(None) };
        let mut inactive = false;
        for id in store.plugin_ids().map_err(failed)? {
            let Some(state) = store.plugin_state(&id).map_err(failed)? else { continue };
            let bundle = store.plugin_revision(&id, state.revision).map_err(failed)?;
            let grant = bundle.permissions.clone();
            if let Some(on) = resource_on(kind, bundle.clone(), name)? {
                let legacy = kind != Resources::Scripts && grant.session_permissions && id == kind.id();
                if state.enabled && (on || legacy) {
                    if legacy {
                        return Ok(None);
                    }
                    let scripts = if kind == Resources::Scripts { BTreeSet::new() } else { bundled_scripts(&bundle)? };
                    return Ok(Some(PluginScope { id, kind, name: name.to_owned(), grant, scripts }));
                }
                inactive |= !legacy;
            }
        }
        if inactive {
            return Err(CmdError::Disabled("the plugin resource is disabled".into()));
        }
        Ok(None)
    }

    pub(in crate::session::ai::assistant) fn script_owner(&self, name: &str) -> Result<Option<PluginScope>, CmdError> {
        self.plugin_scope(Resources::Scripts, name)
    }

    pub(in crate::session::ai::assistant) fn proposal_permitted(&self, chat: &Chat, call: &AiToolCall) -> bool {
        if chat.plugin_scope.is_some() && (self.assistant_profile(chat).is_err() || !self.plugin_chat_tool(chat, &call.name)) {
            return false;
        }
        let Some(run) = chat.run(&call.id) else { return false };
        let Some(parent) = run.part_of.as_deref() else { return true };
        let Some(root) = chat.open_calls().into_iter().find(|c| c.id == parent) else { return false };
        if root.name == script::RUN_SCRIPT {
            return run.script_owner.is_none();
        }
        // What a helper proposed, moved up to the chat that started it (`helpers/lifting.rs`):
        // held to that chat's plugin grant, as its own would be.
        if root.name == super::DELEGATE {
            return run.script_owner.is_none() && chat.plugin_scope.as_ref().is_none_or(|scope| scope.allows_proposal(self, chat, call));
        }
        // A legacy named proposal carries no proof of which plugin made it. Ask for a new
        // proposal when a bundle owns that name now or its ownership cannot be read.
        match self.script_owner(&root.name) {
            Ok(owner) if owner == run.script_owner => owner.as_ref().is_none_or(|scope| scope.allows_proposal(self, chat, call)),
            _ => false,
        }
    }

    pub(in crate::session::ai::assistant) fn scoped_profile(&self, chat: &Chat, mut profile: AiProfile) -> Result<AiProfile, CmdError> {
        let denied = || CmdError::Disabled("the plugin grant for this chat changed or was disabled".into());
        // A helper reads only the accounts it was given (`helpers.rs`).
        if let Some(h) = &chat.helper {
            profile.helper_accounts = Some(super::helpers::scope_set(h));
        }
        // An agent's conversation reads and calls only what its agent may (`kept/agents/applying.rs`).
        profile.blueprint = self.agent_scope(chat)?;
        let Some(scope) = &chat.plugin_scope else {
            if let Some(name) = &chat.skill
                && self.plugin_scope(Resources::Skills, name)?.is_some_and(|s| !s.grant.session_permissions)
            {
                return Err(denied());
            }
            return Ok(profile);
        };
        let store = self.store.as_ref().ok_or_else(denied)?;
        let state = store.plugin_state(&scope.id).map_err(failed)?.filter(|s| s.enabled).ok_or_else(denied)?;
        let bundle = store.plugin_revision(&scope.id, state.revision).map_err(failed)?;
        if bundle.permissions != scope.grant
            || bundled_scripts(&bundle)? != scope.scripts
            || resource_on(scope.kind, bundle, &scope.name)? != Some(true)
        {
            return Err(denied());
        }
        if chat.accounts.iter().any(|a| !scope.permits_account(a)) {
            return Err(CmdError::Disabled("this chat includes mail outside the plugin's approved accounts".into()));
        }
        if !scope.grant.session_permissions {
            profile.plugin_accounts = Some(scope.grant.accounts.iter().cloned().collect());
        }
        Ok(profile)
    }

    pub(crate) fn plugin_chat_tool(&self, chat: &Chat, name: &str) -> bool {
        let Some(scope) = &chat.plugin_scope else { return true };
        if scope.grant.session_permissions {
            return tools::reads(name) || chat.skill.as_deref().is_none_or(|name| self.skill_on(name).is_some_and(|s| s.tools == SkillTools::All));
        }
        match name {
            "list_folders" | "find_messages" | "grep_messages" | "read_message" | changes::LIST_RULES | super::PLAN_TOOL | tools::LOAD_TOOLS => true,
            "move_messages"
            | "delete_messages"
            | "mark_messages"
            | "categorize_messages"
            | changes::FOLLOW_UP
            | changes::CREATE_FOLDER
            | changes::ADD_RULE
            | changes::CHANGE_RULE
            | changes::DELETE_RULE => {
                scope.grant.propose_changes && chat.skill.as_deref().is_none_or(|s| self.skill_on(s).is_some_and(|s| s.tools == SkillTools::All))
            }
            _ => {
                scope.scripts.contains(name)
                    && self.ai.assistant.script_grants.get(name) == Some(&scope.grant)
                    && chat.skill.as_deref().is_none_or(|s| self.skill_on(s).is_some_and(|s| s.tools == SkillTools::All))
            }
        }
    }
}
