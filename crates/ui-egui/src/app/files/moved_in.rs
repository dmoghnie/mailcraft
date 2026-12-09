//! A data folder that came from another computer, or was copied while MailCraft ran (issue 128):
//! what the window says about it. The agents' store, refused there, is offered its backup to
//! carry on from; and the accounts and models whose password or key this computer's keychain
//! doesn't have are listed, once, to be given again. Each is asked when nothing else is open.

use crate::*;

/// What the window still has to say about a data folder that came from elsewhere.
#[derive(Default)]
pub(crate) struct MovedIn {
    /// The agents' store didn't open: why, when known, and when the backup it can carry on from
    /// was made.
    store: Option<(Option<AgentStoreRefusal>, i64)>,
    /// The person chose to carry on from that backup: for the desktop to take.
    carry_on: bool,
    /// The accounts, then the models and MCP servers, whose password or key isn't kept here.
    sign_in: Option<(Vec<String>, Vec<String>)>,
    /// Folders set aside for a new agents' store whose notice the window hasn't put on screen
    /// yet, oldest first: each waits for a frame drawn with no other notice up, never told while
    /// the window is hidden or put over by another notice.
    afresh: Vec<String>,
    /// Those whose notice the window put on screen: for the desktop to tell the store, which
    /// stops saying them at each start only then.
    afresh_shown: Vec<String>,
}

/// The most folders set aside for a new agents' store waiting to be told of (the store sends at
/// most this many at a start, and the same folder only once).
const AFRESH_MOST: usize = 64;

impl MovedIn {
    /// Whether a folder set aside for a new agents' store is still to be told of.
    pub(crate) fn has_afresh(&self) -> bool {
        !self.afresh.is_empty()
    }
}

impl MailApp {
    /// The agents' store didn't open, and the backup beside it, made `made`, can be carried on
    /// from: offered as soon as nothing else is open.
    pub(crate) fn offer_agent_store_backup(&mut self, refusal: Option<AgentStoreRefusal>, made: i64) {
        self.ui.moved_in.store = Some((refusal, made));
    }

    /// The person chose to carry on from the store's backup.
    pub fn carry_on_agent_store(&mut self) {
        self.ui.moved_in.carry_on = true;
    }

    /// Whether the person chose to carry on from the agents' store's backup (once).
    pub fn take_agent_store_carry_on(&mut self) -> bool {
        std::mem::take(&mut self.ui.moved_in.carry_on)
    }

    /// The agents' store carried on from its backup, made `made`, as the folder it was in was
    /// copied while open, missing, or refused here; `set_aside`: the folder there before was kept
    /// beside it under another name.
    pub fn agent_store_carried_on(&mut self, made: Option<i64>, set_aside: bool) {
        let carried = match made {
            Some(made) => tf!(
                "Agent storage carried on from its backup of {when}.",
                when = crate::i18n::date(&mailcraft_engine::model::dates::when_text(made, &self.session.clock))
            ),
            None => tl!("Agent storage carried on from its backup.").to_string(),
        };
        let text = if set_aside { format!("{carried} {}", tl!("What it had before is kept beside it, set aside.")) } else { carried };
        self.session.notice(text, false);
    }

    /// The agents' store's own files didn't open, for no reason MailCraft names, and it had no
    /// backup to carry on from: it started again, empty, and the folder they were in is kept at
    /// `aside`. Said when the window is drawn with no other notice up
    /// ([`Self::say_agent_store_afresh`]); a folder already waiting, or shown and not yet told to
    /// the store, isn't said twice.
    pub fn agent_store_started_afresh(&mut self, aside: &str) {
        let moved_in = &mut self.ui.moved_in;
        let known = moved_in.afresh.iter().chain(&moved_in.afresh_shown).any(|owed| owed == aside);
        if !known && moved_in.afresh.len() < AFRESH_MOST {
            moved_in.afresh.push(aside.to_owned());
        }
    }

    /// The folders set aside for a new agents' store whose notice the window has put on screen
    /// since last asked: the store stops saying them at each start.
    pub fn take_agent_store_afresh_shown(&mut self) -> Vec<String> {
        std::mem::take(&mut self.ui.moved_in.afresh_shown)
    }

    /// Shown, but the store wasn't told (its queue was full): told at a later frame.
    pub fn agent_store_afresh_shown_later(&mut self, folders: Vec<String>) {
        let shown = &mut self.ui.moved_in.afresh_shown;
        for folder in folders {
            if !shown.contains(&folder) {
                shown.push(folder);
            }
        }
    }

    /// The oldest folder set aside for a new agents' store that's still to be told of, put on
    /// screen now when no other notice is: in the activity list, and as the notice in the corner,
    /// set here so that it's this one whatever the list holds. Only the window's drawing calls
    /// this, so a hidden or minimized window never counts one as shown.
    pub(crate) fn say_agent_store_afresh(&mut self, ctx: &egui::Context, now: f64) {
        if self.ui.toast.is_some() || self.ui.moved_in.afresh.is_empty() {
            return;
        }
        let aside = self.ui.moved_in.afresh.remove(0);
        let text = tf!(
            "Agent storage couldn't open its files and had no backup to carry on from, so it started again, empty. Its old folder is kept at {path}.",
            path = aside
        );
        self.session.notice(text.clone(), true);
        self.ui.seen_notices = self.session.notices.len();
        self.ui.toast_undo = None;
        crate::a11y::announce(ctx, i18n::notice(&text), true);
        self.ui.toast = Some((text, true, now));
        self.ui.moved_in.afresh_shown.push(aside);
        // The desktop hears it was shown at its next look.
        ctx.request_repaint();
    }

    /// The agents' store's backup couldn't be brought up to date (it grew past the backup's size
    /// limit, or the disk is full): a copy of the data folder taken now would carry on from an
    /// older one.
    pub fn agent_store_backup_behind(&mut self) {
        let text = tl!("Agent storage's backup couldn't be brought up to date. Quit MailCraft before you copy or back up the data folder.");
        self.session.notice(text.to_owned(), true);
    }

    /// This data folder came from another computer: `accounts` and `models` have no password or
    /// key in this computer's keychain. Listed once nothing else is open; nothing when both are
    /// empty.
    pub fn kept_elsewhere(&mut self, accounts: Vec<String>, models: Vec<String>) {
        if !accounts.is_empty() || !models.is_empty() {
            self.ui.moved_in.sign_in = Some((accounts, models));
        }
    }

    /// Say what a data folder from elsewhere needs, one question at a time, when nothing else is
    /// open: the agents' store first, then what to sign in to again.
    pub(crate) fn offer_moved_in(&mut self) {
        if self.ui.dialog.is_some() || self.ui.backstage.is_some() {
            return;
        }
        if let Some((refusal, made)) = self.ui.moved_in.store.take() {
            self.ui.dialog = Some(Dialog::AgentStoreBackup { refusal, made });
        } else if let Some((accounts, models)) = self.ui.moved_in.sign_in.take() {
            self.ui.dialog = Some(Dialog::SignInAgain { accounts, models });
        }
    }
}
