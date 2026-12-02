//! Beginning a spam check: the folders it looks through (each account's Inbox chosen at first,
//! its other folders there to add) and the day it looks back to (none: all the mail on this
//! computer). Only the folders of accounts whose mail may go to the decision model are offered.

use mailcraft_engine::FolderRef;
use mailcraft_engine::model::{FolderRole, dates};

use super::*;

/// The folder list's height at most: past it, it scrolls.
const LIST_HEIGHT: f32 = 320.0;

/// What the dialog holds while it's open.
#[derive(Clone, Debug, Default)]
pub struct SpamCheckForm {
    /// The folders it may look through, account by account, each with whether it's chosen.
    pub folders: Vec<(FolderRef, FolderRole, bool)>,
    /// The day it looks back to, `YYYY-MM-DD` once it's one (empty: all the mail here).
    pub since: String,
    /// The order the date box reads and shows dates in.
    pub dates: dates::DateOrder,
}

impl SpamCheckForm {
    /// The folders `s` offers, each Inbox chosen.
    pub fn of(s: &Session) -> SpamCheckForm {
        let folders = s.spam_check_folders().into_iter().map(|(f, role)| (f, role, role == FolderRole::Inbox)).collect();
        SpamCheckForm { folders, since: String::new(), dates: s.clock.style.order }
    }

    /// What `ai.spamCheck` is given: none while no folder is chosen or the date isn't one.
    fn params(&self) -> Option<serde_json::Value> {
        let chosen: Vec<_> =
            self.folders.iter().filter(|(_, _, on)| *on).map(|(f, _, _)| json!({"account": f.account, "folder": f.folder})).collect();
        if chosen.is_empty() {
            return None;
        }
        let mut p = json!({"folders": chosen});
        let since = self.since.trim();
        if !since.is_empty() {
            dates::read_day(since, dates::DateOrder::Iso)?;
            p["since"] = json!(since);
        }
        Some(p)
    }
}

/// A folder as the list names it: its role's name, else its own.
fn folder_name(s: &Session, f: &FolderRef, role: FolderRole) -> String {
    match role.label() {
        Some(label) => tl!(label).to_string(),
        None => {
            s.account(&f.account).and_then(|a| a.folders.iter().find(|x| x.path == f.folder)).map_or_else(|| f.folder.clone(), |x| x.display_name())
        }
    }
}

/// An account as its heading names it: its address, else its name.
fn account_name(s: &Session, id: &str) -> String {
    s.account(id).map_or_else(|| id.to_string(), |a| if a.config.email.is_empty() { a.config.name.clone() } else { a.config.email.clone() })
}

pub(crate) fn draw(ui: &mut Ui, f: &mut SpamCheckForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(520.0);
    title(ui, t, tl!("Look for spam I missed"));
    let note = tl!(
        "The mail in the folders chosen, newest first, read by the model for quick decisions. What looks like spam waits for you; nothing is moved."
    );
    ui.add(egui::Label::new(RichText::new(note).color(t.faint)).wrap());
    ui.add_space(8.0);
    if f.folders.is_empty() {
        ui.label(RichText::new(tl!("No account's mail may go to the model for quick decisions yet.")).color(t.dim));
    }
    egui::ScrollArea::vertical().max_height(LIST_HEIGHT).show(ui, |ui| {
        let mut account: Option<String> = None;
        for (folder, role, on) in &mut f.folders {
            if account.as_deref() != Some(folder.account.as_str()) {
                ui.add_space(4.0);
                ui.label(RichText::new(account_name(s, &folder.account)).color(t.text).strong());
                account = Some(folder.account.clone());
            }
            ui.checkbox(on, folder_name(s, folder, *role));
        }
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(tl!("Since")).color(t.text));
        crate::pim_dialogs::date_field(ui, t, "spam-check-since", &mut f.since, f.dates, Some(tl!("All the mail here")));
    });
    let params = f.params();
    let mut open = true;
    ui.add_space(10.0);
    button_row(ui, |ui| {
        if let Some(p) = params.as_ref()
            && widgets::primary_button(ui, tl!("Start looking"), t, true).clicked()
        {
            acts.push(Action::Run("ai.spamCheck", p.clone()));
            open = false;
        }
        if params.is_none() {
            widgets::primary_button(ui, tl!("Start looking"), t, false);
        }
        if ui.button(tl!("Cancel")).clicked() {
            open = false;
        }
    });
    open
}
