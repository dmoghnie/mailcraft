//! The key the assistant's chats are sealed with (gap 41), kept in the system keychain through
//! the passwords' [`Credentials`]: an installed copy's alone. A portable copy keeps no keys, so
//! its chats stay plain, as they do in the CLI.

use std::sync::Arc;

use mailcraft_engine::chat_seal::ChatKeychain;
use mailcraft_net::worker::Credentials;

/// The keychain entry's name among the keys (`ai|chats-lock`): apart from every model's and MCP
/// server's (their profiles' ids, `p1`, `mcp-m1`…) and kept scripts' (`agent-script-…`).
const ENTRY: &str = "chats-lock";

/// The chats' key in `creds`.
pub(crate) struct ChatKeys(pub(crate) Arc<dyn Credentials>);

impl ChatKeychain for ChatKeys {
    fn get(&self) -> Option<String> {
        self.0.get_key(ENTRY)
    }
    fn set(&self, key: &str) -> Result<(), String> {
        self.0.set_key(ENTRY, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailcraft_net::worker::MemoryCredentials;

    /// The key goes where the models' keys go, under a name of its own: never one of theirs.
    #[test]
    fn the_chats_key_is_kept_apart_from_the_models_keys() {
        let creds: Arc<dyn Credentials> = Arc::new(MemoryCredentials::default());
        creds.set_key("p1", "a model's").unwrap();
        let keys = ChatKeys(creds.clone());
        assert_eq!(keys.get(), None);
        keys.set("00ff").unwrap();
        assert_eq!((keys.get().as_deref(), creds.get_key("p1").as_deref()), (Some("00ff"), Some("a model's")));
    }
}
