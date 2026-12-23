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
    sign_in: Option<(Vec<String>, Vec<String>, usize)>,
    /// Folders set aside for a new agents' store whose notice the person hasn't dismissed, oldest
    /// first: the bar over the panes says the first until it's dismissed, whatever notices come
    /// and go in the corner meanwhile.
    afresh: Vec<String>,
    /// Those dismissed: for the desktop to tell the store, which stops saying them at each start
    /// only then.
    afresh_dismissed: Vec<String>,
    /// Those dismissed since MailCraft started (the newest [`AFRESH_MOST`]): one the store says
    /// again before it has heard (its connection made again) isn't put back up.
    afresh_done: Vec<String>,
    /// The folder whose bar a screen reader was told of last, so it's told once.
    afresh_announced: Option<String>,
}

/// The most folders set aside for a new agents' store waiting to be told of (the store sends at
/// most this many at a start, and the same folder only once).
const AFRESH_MOST: usize = 64;

impl MailApp {
    /// The agents' store didn't open, and the backup beside it, made `made`, can be carried on
    /// from: offered as soon as nothing else is open.
    pub(crate) fn offer_agent_store_backup(&mut self, refusal: Option<AgentStoreRefusal>, made: i64) {
        self.ui.moved_in.store = Some((refusal, made));
    }

    /// The agents' store hasn't answered yet as it starts (a busy computer, its database program
    /// being unpacked): it's still waited for. Not a failure, and no backup is offered for it.
    pub fn agent_store_starting(&mut self) {
        let text = tl!("Agent storage is taking a while to start. MailCraft is still waiting for it.");
        self.session.notice(text.to_owned(), false);
    }

    /// The agents' store opened. An offer of its backup, waiting or up, is withdrawn: it was made
    /// for a store that didn't open, and there's nothing to restore now. So is a choice to
    /// restore that the desktop hasn't taken yet. Said when an offer was withdrawn, or when the
    /// window had said the store didn't open or was slow to start (`after_trouble`).
    pub fn agent_store_opened(&mut self, after_trouble: bool) {
        let waiting = self.ui.moved_in.store.take().is_some();
        let up = matches!(self.ui.dialog, Some(Dialog::AgentStoreBackup { .. }));
        if up {
            self.ui.dialog = None;
        }
        self.ui.moved_in.carry_on = false;
        if waiting || up {
            self.session.notice(tl!("Agent storage opened after all: there's nothing to restore.").to_owned(), false);
        } else if after_trouble {
            self.session.notice(tl!("Agent storage is open now.").to_owned(), false);
        }
    }

    /// The backup beside the agents' store that didn't open is now the one made `made` (none:
    /// there is none any more). An offer waiting or up names that one, which is the one Restore
    /// would carry on from; with none left, there's nothing to offer.
    pub fn agent_store_backup_now(&mut self, made: Option<i64>) {
        let up = match &self.ui.dialog {
            Some(Dialog::AgentStoreBackup { refusal, .. }) => Some(*refusal),
            _ => None,
        };
        match made {
            Some(made) => {
                self.ui.moved_in.store = self.ui.moved_in.store.map(|(refusal, _)| (refusal, made));
                if let Some(refusal) = up {
                    self.ui.dialog = Some(Dialog::AgentStoreBackup { refusal, made });
                }
            }
            None => {
                self.ui.moved_in.store = None;
                if up.is_some() {
                    self.ui.dialog = None;
                }
            }
        }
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
    /// `aside`. Said in a bar over the panes until the person dismisses it
    /// ([`Self::afresh_bar`]); a folder already waiting, or dismissed since MailCraft started,
    /// isn't said twice.
    pub fn agent_store_started_afresh(&mut self, aside: &str) {
        let moved_in = &mut self.ui.moved_in;
        let known = moved_in.afresh.iter().chain(&moved_in.afresh_done).any(|owed| owed == aside);
        if !known && moved_in.afresh.len() < AFRESH_MOST {
            moved_in.afresh.push(aside.to_owned());
        }
    }

    /// The folders set aside for a new agents' store whose notice waits to be dismissed, oldest
    /// first: the bar over the panes says the first.
    pub fn agent_store_afresh_owed(&self) -> &[String] {
        &self.ui.moved_in.afresh
    }

    /// The person dismissed the notice of the folder kept at `aside`: the store is told at the
    /// desktop's next look, and the bar says the next folder waiting, if any.
    pub fn dismiss_agent_store_afresh(&mut self, aside: &str) {
        let moved_in = &mut self.ui.moved_in;
        let Some(at) = moved_in.afresh.iter().position(|owed| owed == aside) else { return };
        let folder = moved_in.afresh.remove(at);
        if moved_in.afresh_done.len() >= AFRESH_MOST {
            moved_in.afresh_done.remove(0);
        }
        moved_in.afresh_done.push(folder.clone());
        moved_in.afresh_dismissed.push(folder);
    }

    /// The folders set aside for a new agents' store whose notice the person has dismissed since
    /// last asked: the store stops saying them at each start.
    pub fn take_agent_store_afresh_dismissed(&mut self) -> Vec<String> {
        std::mem::take(&mut self.ui.moved_in.afresh_dismissed)
    }

    /// Dismissed, but the store wasn't told (its queue was full): told at a later frame.
    pub fn agent_store_afresh_dismissed_later(&mut self, folders: Vec<String>) {
        let dismissed = &mut self.ui.moved_in.afresh_dismissed;
        for folder in folders {
            if !dismissed.contains(&folder) {
                dismissed.push(folder);
            }
        }
    }

    /// The bar over the panes saying where the oldest folder set aside for a new agents' store
    /// is kept, with Open folder and Dismiss. It isn't a notice in the corner, which the next
    /// one replaces: it stays until the person dismisses it, and only that tells the store, so
    /// a window hidden, another notice, or a restart (the store says it again) never loses it.
    pub(crate) fn afresh_bar(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        let Some(aside) = self.ui.moved_in.afresh.first().cloned() else { return };
        let t = self.ui.tokens;
        let text = tf!(
            "Agent storage couldn't open its files and had no backup to carry on from, so it started again, empty. Its old folder is kept at {path}.",
            path = aside
        );
        // Told to a screen reader as it comes, as the notice in the corner was.
        if self.ui.moved_in.afresh_announced.as_deref() != Some(aside.as_str()) {
            crate::a11y::announce(ui.ctx(), text.clone(), true);
            self.ui.moved_in.afresh_announced = Some(aside.clone());
        }
        let mut dismissed = false;
        egui::Panel::top("agent-store-afresh-bar")
            .frame(egui::Frame::new().fill(t.accent_soft).inner_margin(Margin::symmetric(12, 6)).stroke(egui::Stroke::new(1.0, t.border)))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Info, t.accent);
                    // Selectable, so the path can be copied.
                    ui.add(egui::Label::new(RichText::new(text).color(t.text)).selectable(true));
                    if ui.button(tl!("Open folder")).clicked() {
                        acts.push(Action::OpenFolder(std::path::PathBuf::from(&aside)));
                    }
                    dismissed = ui.button(tl!("Dismiss")).clicked();
                });
            });
        if dismissed {
            self.dismiss_agent_store_afresh(&aside);
            // The desktop hears it was dismissed at its next look.
            ui.ctx().request_repaint();
        }
    }

    /// The agents' store's backup couldn't be brought up to date (it grew past the backup's size
    /// limit, or the disk is full): a copy of the data folder taken now would carry on from an
    /// older one.
    pub fn agent_store_backup_behind(&mut self) {
        let text = tl!("Agent storage's backup couldn't be brought up to date. Quit MailCraft before you copy or back up the data folder.");
        self.session.notice(text.to_owned(), true);
    }

    /// This data folder came from another computer: `accounts` and `models` have no password or
    /// key in this computer's keychain, and `chats` chats with MailCraft's AI are sealed with a
    /// key it hasn't (gap 41). Listed once nothing else is open; nothing when none is.
    pub fn kept_elsewhere(&mut self, accounts: Vec<String>, models: Vec<String>, chats: usize) {
        if !accounts.is_empty() || !models.is_empty() || chats > 0 {
            self.ui.moved_in.sign_in = Some((accounts, models, chats));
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
        } else if let Some((accounts, models, chats)) = self.ui.moved_in.sign_in.take() {
            self.ui.dialog = Some(Dialog::SignInAgain { accounts, models, chats });
        }
    }
}
