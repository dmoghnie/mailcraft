//! Keep each run within its approved plugin grants, including calls to other saved functions.
use super::*;
use mailcraft_store::plugins::Permissions;

impl Session {
    pub(super) fn script_permissions(&self, root: Option<&str>) -> (Vec<KeptScript>, Option<Permissions>) {
        let scopes = &self.ai.assistant.script_grants;
        let grant = root.and_then(|name| scopes.get(name));
        // Functions share a Rhai engine; a helper with a different grant must run as its own
        // tool. Otherwise a caller could lend it access its own manifest never requested.
        let library = self.kept_loaded().iter().filter(|s| scopes.get(&s.name) == grant).cloned().collect();
        (library, grant.cloned())
    }
}

pub(super) fn profile(original: &AiProfile, grant: Option<&Permissions>) -> AiProfile {
    let mut profile = original.clone();
    if let Some(p) = grant {
        profile.plugin_accounts = Some(p.accounts.iter().cloned().collect());
    }
    profile
}

pub(super) fn allows(grant: Option<&Permissions>, call: &Call) -> Result<(), &'static str> {
    let Some(p) = grant else { return Ok(()) };
    match call.name.as_str() {
        "http"
            if call.input["url"]
                .as_str()
                .and_then(mailcraft_model::ScriptHttp::https_host)
                .is_some_and(|h| p.https_hosts.iter().any(|s| s.eq_ignore_ascii_case(h))) =>
        {
            Ok(())
        }
        "http" => Err("the HTTPS destination is outside this plugin's approved hosts"),
        "browser" if !p.browser_hosts.is_empty() => Ok(()),
        "ask" | "mcp" | "find_tools" | "browser" | "script_review_facts" | "agents" => Err("this tool is outside the plugin's approved permissions"),
        // PIM includes local records without an account. Until those have an account gate,
        // scoped scripts can read mail records only, through the account-aware readers.
        "list_folders" | "find_messages" | "grep_messages" | "read_message" | "selected_messages" | "list_rules" => Ok(()),
        "move_messages"
        | "delete_messages"
        | "mark_messages"
        | "categorize_messages"
        | "follow_up_messages"
        | "create_folder"
        | "add_rule"
        | "change_rule"
        | "delete_rule"
            if p.propose_changes =>
        {
            Ok(())
        }
        _ => Err("this action is outside the plugin's approved permissions"),
    }
}
