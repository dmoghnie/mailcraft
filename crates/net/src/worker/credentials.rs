//! Where passwords live: the system keychain in the app, memory in the CLI and the tests.

use std::collections::HashMap;
use std::sync::Mutex;

use mailcraft_model::AccountConfig;

#[cfg(test)]
mod tests;

/// Where passwords live. The desktop app backs this with the system keychain.
pub trait Credentials: Send + Sync {
    fn get(&self, account: &AccountConfig) -> Option<String>;
    fn set(&self, account: &AccountConfig, password: &str) -> std::result::Result<(), String>;
    fn delete(&self, account: &AccountConfig);
    /// The outgoing server's own password (accounts with an `smtp_username`), kept apart.
    fn get_smtp(&self, account: &AccountConfig) -> Option<String>;
    fn set_smtp(&self, account: &AccountConfig, password: &str) -> std::result::Result<(), String>;
    fn delete_smtp(&self, account: &AccountConfig);
    /// Another secret of the account's, named by `what` (`smime`: its S/MIME certificate's
    /// private key). A store without them keeps none.
    fn get_secret(&self, _account: &AccountConfig, _what: &str) -> Option<String> {
        None
    }
    fn set_secret(&self, _account: &AccountConfig, _what: &str, _secret: &str) -> std::result::Result<(), String> {
        Err("there's no keychain to keep it in".into())
    }
    fn delete_secret(&self, _account: &AccountConfig, _what: &str) {}
    /// A language model's key, kept under `name` (its profile's), apart from every account. A
    /// store without a keychain keeps none.
    fn get_key(&self, _name: &str) -> Option<String> {
        None
    }
    fn set_key(&self, _name: &str, _key: &str) -> std::result::Result<(), String> {
        Err("there's no keychain to keep it in".into())
    }
    fn delete_key(&self, _name: &str) {}
    /// Whether the account's sign-in (its password, or a browser sign-in's token) is kept past
    /// this run (`on`) or held in memory only, any copy kept forgotten: a portable copy's choice
    /// (issue #260), made before the password it's for is given. A store with no choice to make
    /// (the keychain keeps every one, memory none) takes no notice.
    fn remember(&self, _account: &AccountConfig, _on: bool) {}
    /// Whether the account's sign-in is kept past this run, for a store where that's chosen;
    /// `None` for one without the choice.
    fn remembered(&self, _account: &AccountConfig) -> Option<bool> {
        None
    }
}

/// Passwords held in memory only (tests, the CLI, and when no keychain is available).
#[derive(Default)]
pub struct MemoryCredentials(Mutex<HashMap<String, String>>);

impl Credentials for MemoryCredentials {
    fn get(&self, account: &AccountConfig) -> Option<String> {
        self.0.lock().ok().and_then(|m| m.get(&account.id).cloned())
    }
    fn set(&self, account: &AccountConfig, password: &str) -> std::result::Result<(), String> {
        self.0.lock().map_err(|e| e.to_string())?.insert(account.id.clone(), password.to_string());
        Ok(())
    }
    fn delete(&self, account: &AccountConfig) {
        if let Ok(mut m) = self.0.lock() {
            m.remove(&account.id);
        }
    }
    // The outgoing server's password: the secret named `smtp`.
    fn get_smtp(&self, account: &AccountConfig) -> Option<String> {
        self.get_secret(account, "smtp")
    }
    fn set_smtp(&self, account: &AccountConfig, password: &str) -> std::result::Result<(), String> {
        self.set_secret(account, "smtp", password)
    }
    fn delete_smtp(&self, account: &AccountConfig) {
        self.delete_secret(account, "smtp");
    }
    fn get_secret(&self, account: &AccountConfig, what: &str) -> Option<String> {
        self.0.lock().ok().and_then(|m| m.get(&format!("{}|{what}", account.id)).cloned())
    }
    fn set_secret(&self, account: &AccountConfig, what: &str, secret: &str) -> std::result::Result<(), String> {
        self.0.lock().map_err(|e| e.to_string())?.insert(format!("{}|{what}", account.id), secret.to_string());
        Ok(())
    }
    fn delete_secret(&self, account: &AccountConfig, what: &str) {
        if let Ok(mut m) = self.0.lock() {
            m.remove(&format!("{}|{what}", account.id));
        }
    }
    // A model's key: `ai|` and its name, which no account's id starts with.
    fn get_key(&self, name: &str) -> Option<String> {
        self.0.lock().ok().and_then(|m| m.get(&format!("ai|{name}")).cloned())
    }
    fn set_key(&self, name: &str, key: &str) -> std::result::Result<(), String> {
        self.0.lock().map_err(|e| e.to_string())?.insert(format!("ai|{name}"), key.to_string());
        Ok(())
    }
    fn delete_key(&self, name: &str) {
        if let Ok(mut m) = self.0.lock() {
            m.remove(&format!("ai|{name}"));
        }
    }
}

/// The bytes a keychain entry keeps as hex ([`crate::hex`]: a key's secret part, a certificate)
/// back, either case; `None` for anything else.
pub(super) fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| s.get(i..i + 2).and_then(|p| u8::from_str_radix(p, 16).ok())).collect()
}

impl super::Sink {
    /// Says a password (`what`: "the password", "the outgoing server's password"…) couldn't be
    /// saved in the keychain, and why.
    pub(super) fn not_kept(&self, account: &str, what: &str, error: &str) {
        let message = format!("{what} could not be saved in the keychain: {error}");
        // In the log too: a notice alone was gone by the time the next start asked again (#260).
        log::warn!("{account}: {message}");
        self.emit(mailcraft_model::job::Event::Notice { account: account.to_string(), message });
    }
}

impl super::Worker {
    /// Before the account's thread first connects, on that thread: the password just given kept
    /// in the keychain (once the server takes it, when it would replace another), or the one kept
    /// there read. The keychain may ask the user first (macOS does after an update, for a build
    /// signed ad hoc), so it isn't done on the window's thread, which would stop drawing till
    /// it's answered. `false` when the keychain has no password: the account asks for one, and
    /// the pool forgets this thread.
    pub(super) fn settle_password(&mut self) -> bool {
        let Some(given) = self.keychain.take() else { return true };
        let Some(creds) = self.creds.clone() else { return true };
        self.sink.emptied();
        let password = match given {
            Some(p) => {
                match creds.get(&self.acc) {
                    // The one kept already: nothing to change.
                    Some(kept) if kept == p => {}
                    // Another kept: this one replaces it once the server takes it
                    // ([`Worker::password_taken`]). Kept at once, one mistyped into Sign in again
                    // replaced the one kept, which may have been right (a server refuses a good
                    // one at times, after connections time out). Not an OAuth account's refresh
                    // token: [`Worker::secret`] keeps the newer one a provider hands out as it
                    // signs in, which this would then replace.
                    Some(_) if self.acc.oauth.is_none() => self.unkept = Some(p.clone()),
                    // None kept to replace (a new account): kept now, or the account would ask
                    // again after MailCraft is closed before a server took it.
                    _ => self.keep_password(&creds, &p),
                }
                p
            }
            None => match creds.get(&self.acc) {
                Some(p) => {
                    // Found where a portable copy keeps it when asked: said, so that asked again
                    // (the server turning it down) the box to keep it starts ticked.
                    if creds.remembered(&self.acc) == Some(true) {
                        self.sink.emit(mailcraft_model::job::Event::Remembered { account: self.acc.id.clone() });
                    }
                    p
                }
                None => {
                    self.no_password.store(true, std::sync::atomic::Ordering::Relaxed);
                    self.status(mailcraft_model::job::SyncStatus::NeedsPassword { error: String::new() });
                    return false;
                }
            },
        };
        super::Auth::held(&self.auth).secret = password;
        if let Some(start) = self.quick_start.take() {
            start(true);
        }
        true
    }

    /// Signed in: the password given, if it waited for the server to take it, kept now.
    pub(super) fn password_taken(&mut self) {
        let Some(p) = self.unkept.take() else { return };
        if let Some(creds) = self.creds.clone() {
            self.keep_password(&creds, &p);
        }
    }

    /// Kept in the keychain, unless the account was removed or moved meanwhile ([`super::Sink::while_on`]).
    fn keep_password(&self, creds: &std::sync::Arc<dyn Credentials>, password: &str) {
        if let Some(Err(e)) = self.sink.while_on(|| creds.set(&self.acc, password)) {
            self.sink.not_kept(&self.acc.id, "the password", &e);
        }
    }
}
