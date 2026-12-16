//! Options › Data files: the Backups card (fork issue 147). Dated backups of the data folder,
//! made on a schedule into a folder the person chose, how many are kept, whether they're locked
//! with a password, the last one made, Back up now, and Restore a backup (gap 20), with the one
//! waiting for the next start and the folders restores set aside, each of which can be deleted. Where the cache isn't kept on disk with its data files (the browser, the sample
//! mailbox's), there's no card. The window's side of it is `app/files/folder_backups.rs`.

use crate::app::folder_backups::{self, BackupAction};

use super::*;

/// How many backups can be chosen to keep (the schedule's own, when it's another, is offered too).
const KEEP_CHOICES: [u32; 5] = [3, 5, 7, 10, 14];

/// What the cards say of every backup: what's in it, and that it can be locked.
pub(in crate::panes::backstage) fn about() -> &'static str {
    tl!(
        "A backup is a copy of your accounts, settings and mail in a folder you choose, such as one on a drive kept for it. Passwords and keys aren't in it. Lock backups with a password so no one else can read them."
    )
}

/// What the cards say of restoring one.
pub(in crate::panes::backstage) fn restore_about() -> &'static str {
    tl!("A backup is brought back the next time MailCraft starts. What MailCraft keeps now is set aside beside it until you delete it.")
}

/// Restore a backup… (its folder asked for, then left for the next start).
pub(in crate::panes::backstage) fn restore_button(ui: &mut Ui, acts: &mut Vec<Action>) {
    if ui.button(tl!("Restore a backup…")).clicked() {
        acts.push(Action::FolderBackup(BackupAction::Restore));
    }
}

/// The restore waiting for the next start, with Cancel; nothing when none is.
pub(in crate::panes::backstage) fn restore_waiting(status: &folder_backups::Status, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let Some(waiting) = &status.restore else { return };
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(tf!("The backup in {folder} is restored the next time MailCraft starts.", folder = waiting.from)).color(t.warn).small(),
        );
        if ui.small_button(tl!("Cancel")).clicked() {
            acts.push(Action::FolderBackup(BackupAction::CancelRestore));
        }
    });
}

pub(super) fn backups(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let status = &st.backups.status;
    if !status.available || !s.backs_up_folder() {
        return;
    }
    let schedule = status.schedule.clone().unwrap_or_default();
    let on = schedule.on();
    let backup = |what| Action::FolderBackup(what);
    card(ui, &t, tl!("Backups"), Some(about()), |ui| {
        setting(ui, &t, true, tl!("Back up on a schedule"), None, |ui| {
            let mut v = on;
            if widgets::switch(ui, &t, &mut v, tl!("Back up on a schedule")).changed() {
                acts.push(backup(BackupAction::Scheduled(v)));
            }
        });
        setting(ui, &t, false, tl!("How often"), None, |ui| {
            ui.add_enabled_ui(on, |ui| {
                let options = [tl!("Every day"), tl!("Every week")];
                let now = usize::from(schedule.every == "week");
                if let Some(i) = widgets::segmented(ui, &t, "backup-every", &options, now) {
                    acts.push(backup(BackupAction::Every(if i == 1 { "week" } else { "day" })));
                }
            });
        });
        let about_keep = tl!("Older backups MailCraft made here are removed once a new one is made.");
        setting(ui, &t, false, tl!("Keep"), Some(about_keep), |ui| {
            ui.add_enabled_ui(on, |ui| keep_choice(ui, schedule.keep, acts));
        });
        let folder = status.folder();
        setting(ui, &t, false, tl!("Folder"), Some(folder.unwrap_or(tl!("No folder chosen yet"))), |ui| {
            if let Some(f) = folder
                && ui.button(tl!("Open folder")).clicked()
            {
                acts.push(Action::OpenFolder(f.into()));
            }
            if ui.button(tl!("Choose…")).clicked() {
                acts.push(backup(BackupAction::ChooseFolder));
            }
        });
        lock_row(status, schedule.locked, &t, ui, acts);
        let last = folder_backups::last_words(s, status);
        setting(ui, &t, false, tl!("Last backup"), Some(&last), |ui| now_button(s, status, ui, acts));
        said_under(s, status, &t, ui);
        setting(ui, &t, false, tl!("Restore"), Some(restore_about()), |ui| restore_button(ui, acts));
        restore_waiting(status, &t, ui, acts);
        set_aside(status, &t, ui, acts);
        let agents = if cfg!(windows) {
            tl!("On Windows, the agents' store isn't in backups yet.")
        } else {
            tl!("The agents' store in a backup can be up to five minutes old, and a restored one works out search by meaning again.")
        };
        ui.add(egui::Label::new(RichText::new(agents).color(t.faint).small()).wrap());
        ui.add_space(8.0);
    });
}

/// Each folder a restore set aside, with Open folder and Delete… (asked first); nothing when
/// there are none.
fn set_aside(status: &folder_backups::Status, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    for folder in &status.set_aside {
        setting(ui, t, false, tl!("Set aside by a restore"), Some(folder), |ui| {
            if folder_button(ui, folder, tl!("Open folder")).clicked() {
                acts.push(Action::OpenFolder(folder.into()));
            }
            if folder_button(ui, folder, tl!("Delete…")).clicked() {
                acts.push(Action::Dialog(Dialog::DeleteSetAside { folder: folder.clone() }));
            }
        });
    }
}

/// One of a folder set aside's buttons, named to a screen reader with the folder's name first
/// (`MailCraft before restore 2026-12-14 1030: Delete…`): a restore sets two aside, each row
/// with the same buttons, beside the backups' own Open folder.
fn folder_button(ui: &mut Ui, folder: &str, label: &str) -> egui::Response {
    let name = std::path::Path::new(folder).file_name().map_or_else(|| folder.into(), |n| n.to_string_lossy());
    let resp = ui.button(label);
    widgets::named(ui, &resp, &format!("{name}: {label}"), true, None);
    resp
}

/// Lock backups with a password: a switch (turned on, the password is asked for), what it means
/// either way, and why the password couldn't be kept when it couldn't.
fn lock_row(status: &folder_backups::Status, locked: bool, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let about = if locked {
        tl!("Backups made from now on are encrypted. Without the password they can't be restored.")
    } else {
        tl!("Anyone with the drive can read what's in a backup.")
    };
    setting(ui, t, false, tl!("Lock backups with a password"), Some(about), |ui| {
        let mut v = locked;
        if widgets::switch(ui, t, &mut v, tl!("Lock backups with a password")).changed() {
            acts.push(Action::FolderBackup(BackupAction::Lock(v)));
        }
    });
    if let Some(e) = &status.password_error {
        let said = tf!("The password couldn't be kept in this computer's keychain: {error}", error = crate::i18n::error(e));
        crate::dialogs::field_error(ui, t, &said);
    }
}

/// Back up now, or Stop while one is made ("Back up now…" while there's no folder: it's asked for).
pub(in crate::panes::backstage) fn now_button(s: &Session, status: &folder_backups::Status, ui: &mut Ui, acts: &mut Vec<Action>) {
    match &s.backups.running {
        Some(r) => {
            if ui.add_enabled(!r.stopping, egui::Button::new(tl!("Stop"))).clicked() {
                acts.push(Action::FolderBackup(BackupAction::Stop));
            }
        }
        None => {
            let words = if status.folder().is_some() { tl!("Back up now") } else { tl!("Back up now…") };
            if ui.button(words).clicked() {
                acts.push(Action::FolderBackup(BackupAction::Now));
            }
        }
    }
}

/// What to know under the last backup's row: why it wasn't made, or what isn't in it.
pub(in crate::panes::backstage) fn said_under(s: &Session, status: &folder_backups::Status, t: &Tokens, ui: &mut Ui) {
    if let Some(e) = folder_backups::failed_words(s, status) {
        crate::dialogs::field_error(ui, t, &e);
        return;
    }
    let notes = s.backups.last.as_ref().filter(|_| s.backups.running.is_none()).map(|l| l.report.notes.as_slice()).unwrap_or_default();
    for n in notes {
        ui.add(egui::Label::new(RichText::new(folder_backups::note_words(n)).color(t.dim).small()).wrap());
    }
}

/// How many are kept: a drop-down, the keys moving it too.
fn keep_choice(ui: &mut Ui, keep: u32, acts: &mut Vec<Action>) {
    let mut choices = KEEP_CHOICES.to_vec();
    if !choices.contains(&keep) {
        choices.push(keep);
        choices.sort_unstable();
    }
    let shown = |n: u32| crate::i18n::number(u64::from(n));
    let r = egui::ComboBox::from_id_salt("backup-keep")
        .width(72.0)
        .selected_text(shown(keep))
        .show_choices(ui, |ui| {
            for n in &choices {
                if ui.selectable_label(*n == keep, shown(*n)).clicked() && *n != keep {
                    acts.push(Action::FolderBackup(BackupAction::Keep(*n)));
                }
            }
        })
        .response
        // The setting's name is beside it in the row, which doesn't hand it on.
        .accessible_name(tl!("Keep"));
    let mut at = keep;
    crate::drop_down::keys(ui, &r, &mut at, &choices);
    if at != keep {
        acts.push(Action::FolderBackup(BackupAction::Keep(at)));
    }
}
