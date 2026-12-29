//! Accounts: one just added shown, with which of its calendars to list asked, and signing in
//! to one again.

use crate::*;

impl MailApp {
    /// An account just added (issue #466: the window closed and nothing said so): a notice says
    /// it's there, and its Inbox opens, its mail coming in. One with calendars and contacts only
    /// shows them (the engine opens the calendar). Added from the File page, that page shows it.
    pub(super) fn account_added(&mut self, account: &str) {
        let Some(config) = self.session.account(account).map(|a| a.config.clone()) else { return };
        self.session.notice(tf!("Account added: {address}", address = config.email), false);
        if let Some(page) = self.ui.backstage.as_mut() {
            page.account = Some(account.to_string());
        }
        self.ui.new_accounts.push(account.to_string());
        if !config.is_calendar_only() {
            self.run("view.module", json!({"name": "mail"}));
            self.session.open_view(mailcraft_engine::View::Folder { account: account.to_string(), folder: "INBOX".into() });
        }
    }

    /// An account just added whose server has several calendars: which to list is asked, once
    /// they're known (issue #496), as nothing else is open and no message is being written.
    pub(crate) fn ask_new_accounts_calendars(&mut self) {
        let busy = self.ui.dialog.is_some() || self.ui.item.is_some() || self.ui.backstage.is_some() || self.session.compose.is_some();
        if self.ui.new_accounts.is_empty() || busy {
            return;
        }
        let s = &self.session;
        self.ui.new_accounts.retain(|id| s.account(id).is_some());
        // Not looked for yet: later.
        let Some(i) = self.ui.new_accounts.iter().position(|id| !s.calendars_pending(id)) else { return };
        let account = self.ui.new_accounts.remove(i);
        let several = |p: &mailcraft_engine::model::pim::Pim| {
            p.calendars.iter().filter(|c| mailcraft_engine::model::pim::is_server_calendar(&c.id)).count() > 1
        };
        if s.pim.get(&account).is_some_and(several) && crate::dialogs::can_choose(&self.session, &account) {
            self.ui.dialog = Some(Dialog::ChooseCalendars { account });
        }
    }

    pub(crate) fn sign_in_again(&mut self, id: &str) {
        use mailcraft_engine::model::FailureKind;
        let Some((config, status)) = self.session.account(id).map(|a| (a.config.clone(), a.status.clone())) else { return };
        match status {
            // A server with a certificate no authority vouches for: asked about again.
            SyncStatus::Error { kind: FailureKind::UntrustedCertificate(shown), .. } => {
                self.ui.dialog = Some(Dialog::TrustCertificate { account: id.to_string(), shown });
                return;
            }
            // Microsoft took the sign-in but won't open the mailbox: say why, and what helps.
            SyncStatus::Error { error, kind: FailureKind::MicrosoftImapClosed } => {
                self.ui.dialog = Some(Dialog::MailboxClosed { account: id.to_string(), email: config.email.clone(), error, sending: false });
                return;
            }
            _ => {}
        }
        // A Microsoft account with a password, which Microsoft refuses: Sign in with Microsoft.
        if config.oauth.is_some()
            || mailcraft_engine::model::microsoft_password_account(&config) && self.session.oauth_available.iter().any(|p| p == "microsoft")
        {
            // A portable copy asks first whether to keep the sign-in here: it asked for it anew
            // at each start (issue #549).
            if self.session.portable {
                self.ui.dialog = Some(Dialog::Password {
                    account: id.to_string(),
                    email: config.email.clone(),
                    user: String::new(),
                    password: String::new(),
                    remember: self.session.remembered.contains(id),
                    browser: true,
                });
            } else {
                self.run("account.signIn", json!({"account": id}));
            }
        } else {
            self.ui.dialog = Some(Dialog::password(&config, self.session.remembered.contains(id)));
        }
    }
}
