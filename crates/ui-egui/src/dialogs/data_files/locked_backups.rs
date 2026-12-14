//! Backups of the data folder locked with a password (gap 20): the password they're locked with
//! from now on, typed twice; and a locked backup's, asked for as it's restored.

use super::*;

/// The password backups are locked with from now on, about to be kept.
#[derive(Clone, Debug, Default)]
pub struct LockForm {
    pub password: String,
    pub again: String,
    pub error: Option<String>,
}

/// A locked backup's password, asked for as it's restored from `folder`.
#[derive(Clone, Debug, Default)]
pub struct RestoreLockedForm {
    pub folder: String,
    pub password: String,
    pub error: Option<String>,
}

pub(crate) fn draw(ui: &mut Ui, d: &mut Dialog, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::LockBackups(f) => draw_lock(ui, f, t, acts),
        Dialog::RestoreLocked(f) => draw_restore(ui, f, t, acts),
        _ => true,
    }
}

fn draw_lock(ui: &mut Ui, f: &mut LockForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_M);
    title(ui, t, "Lock backups with a password");
    ui.add(
        egui::Label::new(
            RichText::new(tl!(
                "Every backup made from now on is encrypted with this password, the names of its files too. It's kept in this computer's keychain, so backups on the schedule don't ask for it."
            ))
            .color(t.dim),
        )
        .wrap(),
    );
    ui.add_space(8.0);
    label_over(ui, t, "Password");
    let first = widgets::password_field(ui, &mut f.password, "");
    if ui.memory(|m| m.focused().is_none()) {
        first.request_focus();
    }
    ui.add_space(4.0);
    label_over(ui, t, "The password again");
    let r = widgets::password_field(ui, &mut f.again, "");
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_space(4.0);
    ui.add(
        egui::Label::new(RichText::new(tl!("Without it a backup can't be restored, and MailCraft can't recover it.")).color(t.faint).small()).wrap(),
    );
    if let Some(e) = &f.error {
        field_error(ui, t, e);
    }
    let (ok, cancel) = buttons(ui, t, "Lock backups", !f.password.is_empty());
    if (ok || enter) && !f.password.is_empty() {
        if f.password == f.again {
            f.error = None;
            acts.push(Action::LockBackups { password: std::mem::take(&mut f.password) });
            f.again.clear();
            return false;
        }
        f.error = Some(tl!("The two passwords aren't the same.").to_string());
    }
    !cancel
}

fn draw_restore(ui: &mut Ui, f: &mut RestoreLockedForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_M);
    title(ui, t, "Restore a locked backup");
    ui.add(egui::Label::new(RichText::new(f.folder.as_str()).color(t.text)).wrap());
    ui.add_space(6.0);
    ui.add(egui::Label::new(RichText::new(tl!("This backup is locked with a password. Type it to restore the backup.")).color(t.dim)).wrap());
    ui.add_space(8.0);
    label_over(ui, t, "The backup's password");
    let r = widgets::password_field(ui, &mut f.password, "");
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    if let Some(e) = &f.error {
        ui.add_space(4.0);
        field_error(ui, t, e);
    }
    let (ok, cancel) = buttons(ui, t, "Restore", !f.password.is_empty());
    if (ok || enter) && !f.password.is_empty() {
        f.error = None;
        // (The dialog stays open: a wrong password is said under its field.)
        acts.push(Action::RestoreLocked { folder: f.folder.clone(), password: f.password.clone() });
    }
    !cancel
}
