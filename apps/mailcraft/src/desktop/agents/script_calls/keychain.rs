//! Kept scripts' agent sessions past a restart (gap 16): each one's session and credential in the
//! system keychain, through [`Credentials`] (memory in the tests), under the script's own id
//! ([`mailcraft_engine::KeptScript::id`]); never in a file, never in the log. The keychain may ask
//! the person first (macOS does, for a build signed ad hoc), so it's read and written on a thread
//! of its own, in the order asked, never on the window's.
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use mailcraft_net::worker::Credentials;
use serde_json::{Value, json};

/// A store session's ID and its credential.
pub(in crate::desktop::agents) type Held = (i64, String);

/// What a kept script's entry is named in the keychain: apart from every model's and MCP
/// server's key (their profiles' ids, `p1`, `mcp-m1`…).
const ENTRY: &str = "agent-script-";
/// The longest entry read back, in bytes: a session's number and a credential are far less.
const ENTRY_MOST: usize = 256;

/// The keychain entry of the kept script whose own id is `key`.
pub(in crate::desktop::agents) fn entry(key: &str) -> String {
    format!("{ENTRY}{key}")
}

/// A credential as the agents' store makes them (a UUID): anything else read back isn't one.
fn credential_ok(c: &str) -> bool {
    c.len() == 36 && c.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// What an entry keeps.
pub(super) fn text((session, credential): &Held) -> String {
    json!({"session": session, "credential": credential}).to_string()
}

/// An entry read back: the session and its credential, or `None` for one damaged (or written by
/// something else), which is dropped as one the store no longer takes.
pub(super) fn read(text: &str) -> Option<Held> {
    if text.len() > ENTRY_MOST {
        return None;
    }
    let v: Value = serde_json::from_str(text).ok()?;
    let session = v["session"].as_i64().filter(|n| *n > 0)?;
    let credential = v["credential"].as_str().filter(|c| credential_ok(c))?;
    Some((session, credential.to_owned()))
}

/// What the keychain is asked to do.
enum Work {
    /// Read the entries of these scripts' own ids: those found, each with what it held
    /// (`None`: damaged).
    Load(Vec<String>, Sender<Vec<(String, Option<Held>)>>),
    Keep(String, Held),
    Forget(String),
}

/// The keychain's thread: asked in order, so a session kept and then forgotten stays forgotten.
pub(super) struct Keychain {
    work: Sender<Work>,
}

impl Keychain {
    /// Its thread started, `None` when it couldn't be: sessions then last while MailCraft is open.
    pub(super) fn start(keys: Arc<dyn Credentials>) -> Option<Keychain> {
        let (work, waiting) = channel();
        let started = std::thread::Builder::new().name("script-sessions".into()).spawn(move || serve(keys.as_ref(), &waiting));
        match started {
            Ok(_) => Some(Keychain { work }),
            Err(e) => {
                log::warn!("AI agents: kept scripts' sessions won't be kept past this run ({e})");
                None
            }
        }
    }

    /// Read what's kept for each of `keys`: the answer comes on what's given back.
    pub(super) fn load(&self, keys: Vec<String>) -> Option<Receiver<Vec<(String, Option<Held>)>>> {
        let (reply, answer) = channel();
        self.work.send(Work::Load(keys, reply)).ok()?;
        Some(answer)
    }

    pub(super) fn keep(&self, key: &str, held: &Held) {
        let _ = self.work.send(Work::Keep(key.to_owned(), held.clone()));
    }

    pub(super) fn forget(&self, key: &str) {
        let _ = self.work.send(Work::Forget(key.to_owned()));
    }
}

/// Answer what's asked until the window lets the keychain go.
fn serve(keys: &dyn Credentials, waiting: &Receiver<Work>) {
    for work in waiting {
        match work {
            Work::Load(ids, reply) => {
                let found = ids.into_iter().filter_map(|id| keys.get_key(&entry(&id)).map(|kept| (id, read(&kept)))).collect();
                let _ = reply.send(found);
            }
            // Never the credential in the log: only why it wasn't kept.
            Work::Keep(id, held) => {
                if let Err(e) = keys.set_key(&entry(&id), &text(&held)) {
                    log::warn!("AI agents: a kept script's session couldn't be kept in the keychain ({e}); it lasts while MailCraft is open");
                }
            }
            Work::Forget(id) => keys.delete_key(&entry(&id)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What's kept reads back; anything else read back, damaged, too long or not a credential the
    /// store makes, is none.
    #[test]
    fn an_entry_reads_back_and_a_damaged_one_does_not() {
        let held = (7, "0123abcd-0123-4567-89ab-0123456789ab".to_string());
        assert_eq!(read(&text(&held)), Some(held.clone()));
        let long = format!("{{\"session\":7,\"credential\":\"{}\"}}", "a".repeat(ENTRY_MOST));
        for bad in ["", "{", "[]", r#"{"session":0,"credential":"0123abcd-0123-4567-89ab-0123456789ab"}"#, r#"{"session":7,"credential":"x"}"#, &long]
        {
            assert_eq!(read(bad), None, "{bad}");
        }
    }
}
