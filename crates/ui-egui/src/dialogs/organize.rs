//! Dialogs: rules, Search Folders, Quick Steps, the toolbar and clean-ups.

use super::*;
use crate::menus::Choices as _;

mod cleanup;
mod conditions;
mod key_list;
mod quick_steps;
mod rule_editor;
mod rule_words;
mod rules_list;
mod search_folders;
mod server_extras;
mod server_rules;
mod sweep;
mod toolbar;
pub use cleanup::CleanupForm;
pub(super) use cleanup::draw as draw_cleanup;
pub use key_list::KeyList;
pub use quick_steps::{QuickStepForm, StepMove};
use rule_editor::put_first;
pub use rule_editor::{RuleDo, RuleForm, RuleTest};
pub use search_folders::{PresetKind, SEARCH_PRESETS, SearchFolderForm};
pub use server_extras::ExtrasForm;
pub use server_rules::ServerTarget;
pub use toolbar::ToolbarForm;

pub(super) fn draw(ui: &mut Ui, d: &mut Dialog, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::Rules => rules_list::rules_list(ui, s, t, acts),
        Dialog::Sweep { .. } => sweep::draw(ui, d, s, t, acts),
        Dialog::EditRule(f) => rule_editor::draw(ui, f, s, t, acts),
        Dialog::SearchFolder(f) => {
            ui.set_width(crate::sizes::DIALOG_M);
            title(ui, t, if f.original.is_some() { "Edit Search Folder" } else { "New Search Folder" });
            ui.add(
                egui::Label::new(RichText::new(tl!("Shows the mail it finds in every folder, except Deleted Items and Junk Email.")).color(t.dim))
                    .wrap(),
            );
            ui.add_space(8.0);
            let l = ui.label(RichText::new(tl!("Show")).color(t.dim).small());
            let before = f.preset;
            let r = egui::ComboBox::from_id_salt("search-folder-preset")
                .width(ui.available_width())
                .selected_text(tl!(f.preset.label()))
                .show_choices(ui, |ui| {
                    for (label, kind) in SEARCH_PRESETS {
                        ui.selectable_value(&mut f.preset, kind, tl!(label));
                    }
                })
                .response
                .labelled_by(l.id);
            let kinds: Vec<PresetKind> = SEARCH_PRESETS.iter().map(|(_, kind)| *kind).collect();
            crate::drop_down::keys(ui, &r, &mut f.preset, &kinds);
            if f.preset != before {
                f.apply_preset(before);
            }
            if f.preset == PresetKind::People {
                ui.add_space(6.0);
                ui.label(RichText::new(tl!("From these people (addresses or names, separated by commas)")).color(t.dim).small());
                ui.add(crate::widgets::line_edit(&mut f.people).hint_text("ana@example.com, Jun").desired_width(f32::INFINITY));
            }
            if f.preset == PresetKind::Custom {
                ui.add_space(6.0);
                ui.label(RichText::new(tl!("Search for")).color(t.dim).small());
                ui.add(crate::widgets::line_edit(&mut f.query).hint_text("from:ana subject:invoice has:attachment").desired_width(f32::INFINITY));
            }
            ui.add_space(6.0);
            ui.label(RichText::new(tl!("Name")).color(t.dim).small());
            let r = ui.add(crate::widgets::line_edit(&mut f.name).desired_width(f32::INFINITY));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if let Some(e) = &f.error {
                ui.add_space(4.0);
                field_error(ui, t, e);
            }
            let query = f.final_query();
            let ready = !f.name.trim().is_empty() && !query.trim().is_empty();
            let (ok, cancel) = buttons(ui, t, if f.original.is_some() { "Save" } else { "Create" }, ready);
            if (ok || enter) && ready {
                let p = match &f.original {
                    Some(old) => json!({"name": old, "newName": f.name.trim(), "query": query}),
                    None => json!({"name": f.name.trim(), "query": query}),
                };
                acts.push(Action::Submit(if f.original.is_some() { "searchFolder.edit" } else { "searchFolder.create" }, p));
            }
            !cancel
        }
        Dialog::Keys(f) => key_list::show(ui, f, t),
        Dialog::Toolbar(f) => toolbar::customize(ui, f, s, t, acts),
        Dialog::QuickStep(f) => {
            ui.set_width(crate::sizes::DIALOG_M);
            title(ui, t, if f.original.is_some() { "Edit Quick Step" } else { "New Quick Step" });
            ui.add(
                egui::Label::new(
                    RichText::new(tl!("Done to the selected mail in one click; the first nine also with Ctrl+Shift+1 to 9.")).color(t.dim),
                )
                .wrap(),
            );
            ui.add_space(8.0);
            ui.label(RichText::new(tl!("Name")).color(t.dim).small());
            let r = ui.add(crate::widgets::line_edit(&mut f.name).hint_text(tl!("Done")).desired_width(f32::INFINITY));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(6.0);
            quick_steps::forward_fields(ui, t, f);
            ui.checkbox(&mut f.read, tl!("Mark as read"));
            ui.checkbox(&mut f.flag, tl!("Flag"));
            ui.checkbox(&mut f.pin, tl!("Pin"));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let l = ui.label(tl!("Categorize"));
                let shown = if f.category.is_empty() { tl!("None").to_string() } else { f.category.clone() };
                let r = egui::ComboBox::from_id_salt("quick-step-category")
                    .width(220.0)
                    .selected_text(shown)
                    .show_choices(ui, |ui| {
                        ui.selectable_value(&mut f.category, String::new(), tl!("None"));
                        for c in &s.prefs.categories {
                            ui.selectable_value(&mut f.category, c.name.clone(), c.name.as_str());
                        }
                    })
                    .response
                    .labelled_by(l.id);
                let names: Vec<String> = std::iter::once(String::new()).chain(s.prefs.categories.iter().map(|c| c.name.clone())).collect();
                crate::drop_down::keys(ui, &r, &mut f.category, &names);
            });
            ui.horizontal(|ui| {
                let l = ui.label(tl!("Then move to"));
                let mut choices =
                    vec![StepMove::Stay, StepMove::Role(FolderRole::Archive), StepMove::Role(FolderRole::Trash), StepMove::Role(FolderRole::Junk)];
                choices.extend(f.folders.iter().map(|p| StepMove::Folder(p.clone())));
                let r = egui::ComboBox::from_id_salt("quick-step-move")
                    .width(220.0)
                    .selected_text(QuickStepForm::move_label(s, &f.move_to))
                    .show_choices(ui, |ui| {
                        for c in &choices {
                            let label = QuickStepForm::move_label(s, c);
                            ui.selectable_value(&mut f.move_to, c.clone(), label);
                        }
                    })
                    .response
                    .labelled_by(l.id);
                crate::drop_down::keys(ui, &r, &mut f.move_to, &choices);
            });
            if let Some(e) = &f.error {
                ui.add_space(4.0);
                field_error(ui, t, e);
            }
            let ready = !f.name.trim().is_empty() && f.does_something() && f.forward_bad().is_none();
            if let Some(old) = f.original.clone() {
                ui.add_space(6.0);
                if ui.button(RichText::new(tl!("Delete this Quick Step")).color(t.danger)).clicked() {
                    acts.push(Action::Submit("quickStep.delete", json!({"name": old})));
                }
            }
            let (ok, cancel) = buttons(ui, t, if f.original.is_some() { "Save" } else { "Create" }, ready);
            if (ok || enter) && ready {
                let p = match &f.original {
                    Some(old) => json!({"name": old, "newName": f.name.trim(), "actions": f.actions(), "forward": f.forward()}),
                    None => json!({"name": f.name.trim(), "actions": f.actions(), "forward": f.forward()}),
                };
                acts.push(Action::Submit(if f.original.is_some() { "quickStep.edit" } else { "quickStep.create" }, p));
            }
            !cancel
        }
        // Every other kind is shown by its own group (`body`).
        _ => true,
    }
}

/// What each rule does, in words, and its name and that in lower case for the find box: kept
/// between frames, and made again only when the rules, the language or the folders change.
struct RuleLines {
    rules: Vec<Rule>,
    key: u64,
    what: Vec<String>,
    found: Vec<(String, String)>,
}

/// The Rules dialog's lines for `s.rules` (see `RuleLines`).
fn rule_lines(ctx: &egui::Context, s: &Session) -> std::sync::Arc<RuleLines> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // The language the lines are in, itself: two languages can word a template alike.
    crate::i18n::current().code().hash(&mut h);
    // A move names its folder as the folder pane does, by each folder's delimiter.
    for f in s.accounts.iter().flat_map(|a| &a.folders) {
        (&f.path, f.delimiter).hash(&mut h);
    }
    let key = h.finish();
    let id = egui::Id::unique("rules-lines");
    if let Some(kept) = ctx.data(|d| d.get_temp::<std::sync::Arc<RuleLines>>(id))
        && kept.key == key
        && kept.rules == s.rules
    {
        return kept;
    }
    let what: Vec<String> = s.rules.iter().map(|r| describe(s, r)).collect();
    let found = s.rules.iter().zip(&what).map(|(r, w)| (r.name.to_lowercase(), w.to_lowercase())).collect();
    let lines = std::sync::Arc::new(RuleLines { rules: s.rules.clone(), key, what, found });
    ctx.data_mut(|d| d.insert_temp(id, lines.clone()));
    lines
}

/// A folder as the folder pane names it, with the folders it's in: `Inbox › gzamer`.
pub(super) fn folder_path_label(s: &Session, path: &str) -> String {
    // The folder's own delimiter; "/" (the commonest) for one not synced yet.
    let delimiter = s.accounts.iter().flat_map(|a| &a.folders).find(|f| f.path == path).map_or(Some('/'), |f| f.delimiter);
    path_label(path, delimiter)
}

/// [`folder_path_label`] of a folder whose delimiter is known: another account's of the same path
/// may have another.
pub(crate) fn path_label(path: &str, delimiter: Option<char>) -> String {
    let decoded = mailcraft_engine::model::utf7::decode(path);
    let parts: Vec<&str> = match delimiter {
        Some(d) => decoded.split(d).collect(),
        None => vec![decoded.as_str()],
    };
    parts
        .iter()
        .enumerate()
        .map(|(i, p)| if i == 0 && p.eq_ignore_ascii_case("INBOX") { tl!("Inbox").to_string() } else { crate::i18n::tc("folder", p).to_string() })
        .collect::<Vec<_>>()
        .join(" › ")
}

/// The feed whose id is `id` as the folder pane calls it.
fn feed_label(s: &Session, id: &str) -> String {
    let folder = s.feeds().iter().find(|f| f.id == id).and_then(|f| s.folder(s.feeds_account()?, &f.folder));
    folder.map_or_else(|| tl!("A feed you no longer follow").to_string(), crate::i18n::folder)
}

/// What a rule does, each action in words.
pub(super) fn action_words(s: &Session, r: &Rule) -> Vec<String> {
    actions_said(s, &r.actions)
}

/// What a rule or a Quick Step does, in words: each action, in order.
pub(crate) fn describe_actions(s: &Session, actions: &[RuleAction]) -> String {
    actions_said(s, actions).join(", ")
}

/// Each of `actions` in words.
fn actions_said(s: &Session, actions: &[RuleAction]) -> Vec<String> {
    actions
        .iter()
        .map(|a| match a {
            RuleAction::MoveTo(f) => tf!("move to {folder}", folder = folder_path_label(s, f)),
            RuleAction::MoveToAccount { account, folder } => {
                let email = s.account(account).map_or(account.as_str(), |a| a.config.email.as_str());
                tf!("move to {folder}", folder = format!("{} ({email})", folder_path_label(s, folder)))
            }
            RuleAction::CopyTo { account: None, folder } => tf!("copy to {folder}", folder = folder_path_label(s, folder)),
            RuleAction::CopyTo { account: Some(account), folder } => {
                let email = s.account(account).map_or(account.as_str(), |a| a.config.email.as_str());
                tf!("copy to {folder}", folder = format!("{} ({email})", folder_path_label(s, folder)))
            }
            RuleAction::MoveToRole(role) => tf!("move to {folder}", folder = crate::i18n::tc("folder", role.label().unwrap_or("folder"))),
            RuleAction::MarkRead => tl!("mark read").to_string(),
            RuleAction::Flag => tl!("flag").to_string(),
            RuleAction::Pin => tl!("pin").to_string(),
            RuleAction::Categorize(c) => tf!("categorize {category}", category = c),
            RuleAction::Delete => tl!("delete").to_string(),
        })
        .collect()
}

/// One line describing a rule.
pub(crate) fn describe(s: &Session, r: &Rule) -> String {
    let act = action_words(s, r).join(", ");
    // Every message (issue #494): said as that, not as a condition.
    if conditions::every(&r.filter) {
        return if r.sent { tf!("Every message you send: {action}", action = act) } else { tf!("Every message: {action}", action = act) };
    }
    let cond = conditions::said(s, &r.filter);
    if r.sent {
        tf!("If mail you send {condition}: {action}", condition = cond, action = act)
    } else {
        tf!("If it {condition}: {action}", condition = cond, action = act)
    }
}
