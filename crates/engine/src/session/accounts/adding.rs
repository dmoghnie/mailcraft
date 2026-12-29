//! The session: adding an account: whether it can be added, the id it gets, and its start.

use super::*;

impl Session {
    /// Add an account (the password goes to the keychain through the `Start` job).
    pub fn add_account(&mut self, mut config: AccountConfig, password: Option<String>) -> Result<String, CmdError> {
        config.migrate_signature();
        self.admissible(&mut config)?;
        let id = self.new_account_id();
        self.add_checked_account(id, config, password)
    }

    /// [`Session::add_account`] under `id`, which no account has, of a `config` found
    /// [`Session::admissible`].
    pub(super) fn add_checked_account(&mut self, id: String, mut config: AccountConfig, password: Option<String>) -> Result<String, CmdError> {
        config.id = id;
        config.color = u8::try_from(self.accounts.len() % usize::from(ACCOUNT_COLORS)).unwrap_or(0);
        let id = config.id.clone();
        if let Some(store) = &self.store
            && config.keeps_online()
        {
            store.set_online_only(&id, true).map_err(|e| CmdError::Failed(e.to_string()))?;
        }
        Ok(self.activate_account(config, password, self.accounts.len()))
    }

    pub(super) fn activate_account(&mut self, config: AccountConfig, password: Option<String>, at: usize) -> String {
        let id = config.id.clone();
        self.accounts.insert(
            at.min(self.accounts.len()),
            AccountState {
                config: config.clone(),
                folders: Vec::new(),
                status: SyncStatus::Connecting,
                quota: None,
                vacation: VacationState::Unknown,
                server_rules: Default::default(),
                shared_refused: Vec::new(),
            },
        );
        self.feeds_go_last();
        self.save_accounts();
        self.move_to_sending_account();
        // Its domain may bring its organisation's profile in (several institutions in one).
        self.refresh_organisation();
        if config.oauth.is_some() {
            self.jobs.push(Job::SignIn { account: config });
        } else if config.has_server() {
            self.jobs.push(Job::Start { account: config, password: password.map(Secret) });
        }
        if self.mail_accounts().count() == 1 || self.view == View::Empty {
            self.view = View::Folder { account: id.clone(), folder: "INBOX".into() };
            self.refresh_list();
        }
        id
    }

    /// Whether `config` can be added as a new account (or have its sign-in checked first), made
    /// ready to be: its address trimmed, its user name the address when it has none.
    pub(crate) fn admissible(&self, config: &mut AccountConfig) -> Result<(), CmdError> {
        self.admissible_replacing(config, None)
    }

    pub(super) fn admissible_replacing(&self, config: &mut AccountConfig, original: Option<&str>) -> Result<(), CmdError> {
        config.email = config.email.trim().to_string();
        if !addr::is_valid_email(&config.email) {
            return Err(CmdError::Params(format!("`{}` is not an email address", config.email)));
        }
        // The organisation's rules (issue #245): its domains, encrypted connections.
        self.org_allows_account(&config.email).map_err(CmdError::Params)?;
        if let Some(why) = self.org_refuses_servers(config) {
            return Err(CmdError::Params(why.into()));
        }
        if self.accounts.iter().any(|a| Some(a.config.id.as_str()) != original && a.config.is_same_account(config)) {
            return Err(CmdError::Params(format!("{} is already added", config.email)));
        }
        if config.username.trim().is_empty() {
            config.username = config.email.clone();
        }
        let incoming = config.pop.as_ref().unwrap_or(&config.imap);
        if !config.is_local()
            && !config.is_api()
            && (incoming.host.trim().is_empty() || incoming.port == 0 || config.smtp.host.trim().is_empty() || config.smtp.port == 0)
        {
            return Err(CmdError::Params("incoming and outgoing server names and ports are required".into()));
        }
        if config.online_only && !config.can_be_online_only() {
            return Err(CmdError::Params("a POP account keeps its mail on this computer: it can't be online only".into()));
        }
        Ok(())
    }

    pub(in crate::session) fn new_account_id(&self) -> String {
        let mut n = self.accounts.len() + 1;
        // Nor one a data file's record still names (an account whose removal didn't finish), nor
        // one removed while MailCraft runs (`gone_ids`), nor one whose files a move that didn't
        // finish left behind.
        let taken = |id: &str| {
            self.account(id).is_some()
                || self.importing.sources.contains_key(id)
                || self.gone_ids.contains(id)
                || self.store.as_ref().is_some_and(|store| store.has_account_files(id))
        };
        while taken(&format!("a{n}")) {
            n += 1;
        }
        format!("a{n}")
    }
}
