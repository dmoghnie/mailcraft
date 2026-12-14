//! File › Open & Export, where MailCraft keeps its data folder on this computer (fork issue 147):
//! a backup made now, the schedule (set in Options › Data files), and Restore a backup, with the
//! one waiting for the next start. The
//! browser's card, for what it keeps (`backup.rs`), shows only where this one doesn't.

use crate::app::folder_backups::{self, BackupAction};

use super::*;

pub(super) fn folder_backup(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let status = &st.backups.status;
    if !status.available || !s.backs_up_folder() {
        return;
    }
    let t = &st.tokens;
    card(ui, t, tl!("Backup"), Some(options::backups_about()), |ui| {
        let last = folder_backups::last_words(s, status);
        setting_row(ui, t, true, name(t, tl!("Back up")), Some(note(t, &last)), |ui| options::backup_now_button(s, status, ui, acts));
        options::backup_said_under(s, status, t, ui);
        let schedule = folder_backups::schedule_words(status);
        setting_row(ui, t, false, name(t, tl!("On a schedule")), Some(note(t, &schedule)), |ui| {
            if ui.button(tl!("Change…")).clicked() {
                acts.push(Action::FolderBackup(BackupAction::Options));
            }
        });
        setting_row(ui, t, false, name(t, tl!("Restore")), Some(note(t, options::restore_about())), |ui| options::restore_button(ui, acts));
        options::restore_waiting(status, t, ui, acts);
    });
}
