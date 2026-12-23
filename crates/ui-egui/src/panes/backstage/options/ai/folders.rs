//! AI settings › Always allowed › Folders for files (fork issue 212): the folders MailCraft's AI may
//! save the chat's files into, each by its path, saved into at once or asked each time, with
//! Remove; and a folder added through the system's folder picker (the window asks, then the
//! command takes the folder chosen). With none, nothing is saved. Granting one is the person's
//! alone (the commands are theirs). Under each, whether the files already in it are indexed to be
//! found beside the mail (fork issue 213), off until turned on, and how its index stands.

use super::*;
use mailcraft_engine::{SaveFolder, SaveMode};

pub(in crate::panes::backstage::options) fn folders(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    // The browser has no folders to save into.
    if cfg!(target_arch = "wasm32") {
        return;
    }
    let about = tl!(
        "Where MailCraft's AI may save the files a chat makes or downloads, in subfolders it names. Nothing is written over or opened, and never in runs that arriving mail started"
    );
    let granted = &s.prefs.ai.save_folders;
    card(ui, t, tl!("Folders for files"), Some(about), |ui| {
        for (i, f) in granted.iter().enumerate() {
            folder(s, t, ui, i == 0, f, acts);
        }
        let more =
            if granted.is_empty() { tl!("None yet: MailCraft's AI saves nothing on your computer") } else { tl!("Another folder it may save into") };
        setting_by(s, "ai.saveFolderAdd", ui, t, granted.is_empty(), tl!("Add a folder"), Some(more), |ui| {
            let full = granted.len() >= mailcraft_engine::SAVE_FOLDERS_MOST;
            if ui.add_enabled(!full, egui::Button::new(tl!("Add…"))).clicked() {
                acts.push(Action::AddAiFolder);
            }
        });
    });
}

/// How a choice is named.
fn said(mode: SaveMode) -> &'static str {
    match mode {
        SaveMode::Allowed => tl!("Allowed"),
        SaveMode::Ask => tl!("Ask each time"),
    }
}

/// A folder granted: its path, how it's saved into, and Remove.
fn folder(s: &Session, t: &Tokens, ui: &mut Ui, first: bool, f: &SaveFolder, acts: &mut Vec<Action>) {
    let about = match f.mode {
        SaveMode::Allowed => tl!("Saved into at once"),
        SaveMode::Ask => tl!("A card for each save, naming the file, the folder and the path"),
    };
    let path = f.shown();
    setting_by(s, "ai.saveFolderMode", ui, t, first, path, Some(about), |ui| {
        let mut chosen = f.mode;
        let picker = egui::ComboBox::from_id_salt(("ai-save-folder", &f.id)).width(220.0).selected_text(said(f.mode)).show_choices(ui, |ui| {
            for mode in SaveMode::ALL {
                if ui.selectable_label(chosen == mode, said(mode)).clicked() {
                    chosen = mode;
                }
            }
        });
        let response = picker.response.accessible_name(path);
        crate::drop_down::keys(ui, &response, &mut chosen, &SaveMode::ALL);
        if chosen != f.mode {
            acts.push(Action::Run("ai.saveFolderMode", json!({"folder": f.id, "mode": chosen.code()})));
        }
        if button(ui, path, tl!("Remove"), true).clicked() {
            acts.push(Action::Run("ai.saveFolderRemove", json!({"folder": f.id})));
        }
    });
    indexing(s, t, ui, f, acts);
}

/// Whether the files already in a folder granted are indexed, to be found beside the mail (fork
/// issue 213): off until the person turns it on; and how its index stands (how many documents,
/// and how many files the last look left out or left unread).
fn indexing(s: &Session, t: &Tokens, ui: &mut Ui, f: &SaveFolder, acts: &mut Vec<Action>) {
    let status = s.documents_status(&f.id);
    let mut said = vec![if f.index_existing {
        tl!("The files in it are read on this computer and found beside the mail. Indexing sends nothing anywhere").to_string()
    } else {
        tl!("Only what MailCraft's AI saves here is found beside the mail. Turned on, the files already here are read on this computer too")
            .to_string()
    }];
    if status.indexing {
        said.push(tl!("Looking through it…").to_string());
    }
    if status.indexed > 0 {
        said.push(tf!("Documents indexed: {count}", count = status.indexed));
    }
    if status.skipped() > 0 {
        said.push(tf!("Left out or unread: {count} (too big, a link, or past the most indexed)", count = status.skipped()));
    }
    if status.failed.is_some() {
        said.push(tl!("The folder couldn't be read").to_string());
    }
    let label = tl!("Index the files already in it");
    let about = said.join(" · ");
    setting_by(s, "ai.saveFolderIndex", ui, t, false, label, Some(&about), |ui| {
        let mut on = f.index_existing;
        // Named with its folder, for a screen reader, as its Remove is: each folder has this switch.
        if widgets::switch(ui, t, &mut on, &format!("{}: {label}", f.shown())).changed() {
            acts.push(Action::Run("ai.saveFolderIndex", json!({"folder": f.id, "on": on})));
        }
    });
}
