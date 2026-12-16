//! Deleting a folder a restore set aside (gap 20): asked first, as it can't be undone, in a red
//! button that isn't the default.

use super::*;

pub(crate) fn draw(ui: &mut Ui, d: &mut Dialog, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let Dialog::DeleteSetAside { folder } = d else { return true };
    ui.set_width(crate::sizes::DIALOG_S);
    title(ui, t, "Delete the folder set aside?");
    ui.add(egui::Label::new(RichText::new(folder.as_str()).color(t.text)).wrap());
    ui.add_space(6.0);
    ui.add(
        egui::Label::new(
            RichText::new(tl!("What MailCraft kept before the restore is deleted from this computer, with everything in it. This can't be undone."))
                .color(t.dim),
        )
        .wrap(),
    );
    let (ok, cancel) = danger_buttons(ui, t, "Delete folder", true);
    if ok {
        acts.push(Action::Run("backup.deleteSetAside", json!({ "folder": folder })));
        return false;
    }
    !cancel
}
