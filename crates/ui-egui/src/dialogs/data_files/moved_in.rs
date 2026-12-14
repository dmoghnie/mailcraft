//! Dialogs for a data folder that came from another computer (issue 128): the agents' store
//! carried on from its backup, and what to sign in to again.

use super::*;

pub(crate) fn draw(ui: &mut Ui, d: &mut Dialog, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::AgentStoreBackup { refusal, made } => store_backup(ui, *refusal, *made, s, t, acts),
        Dialog::SignInAgain { accounts, models, chats } => sign_in_again(ui, accounts, models, *chats, t),
        _ => true,
    }
}

fn store_backup(ui: &mut Ui, refusal: Option<crate::AgentStoreRefusal>, made: i64, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    use crate::AgentStoreRefusal as Why;
    ui.set_width(crate::sizes::DIALOG_M);
    title(ui, t, "Agent storage can't open here");
    let why = match refusal {
        Some(Why::OtherMachine) => tl!("Its files were made on a computer with a different kind of processor."),
        Some(Why::OtherVersion) => tl!("Its files were written by another version of the database MailCraft uses."),
        // Never offered for these: a newer MailCraft's store, or one an update failed on.
        Some(Why::Newer | Why::UpgradeFailed) | None => tl!("Its files didn't open: they may have been copied while MailCraft was writing them."),
    };
    ui.add(egui::Label::new(RichText::new(why).color(t.text)).wrap());
    ui.add_space(crate::sizes::GAP_S);
    let when = crate::i18n::date(&mailcraft_engine::model::dates::when_text(made, &s.clock));
    let offer = tf!(
        "MailCraft keeps a backup of agent storage, made {when}. Restoring it makes new agent storage from the backup. The folder that didn't open is kept beside it, set aside: nothing in it is deleted.",
        when = when
    );
    ui.add(egui::Label::new(RichText::new(offer).color(t.dim)).wrap());
    // It comes up at start, unasked: only a click answers it.
    let (ok, later) = super::frame::buttons_or_clicked(ui, t, "Restore from backup", "Not now");
    if ok {
        acts.push(Action::CarryOnAgentStore);
        return false;
    }
    !later
}

fn sign_in_again(ui: &mut Ui, accounts: &[String], models: &[String], chats: usize, t: &Tokens) -> bool {
    ui.set_width(crate::sizes::DIALOG_M);
    title(ui, t, "Sign in again on this computer");
    let about = tl!(
        "This data folder came from another computer. Passwords and keys aren't in it: they stay in that computer's keychain. These need theirs again here."
    );
    ui.add(egui::Label::new(RichText::new(about).color(t.dim)).wrap());
    let list = |ui: &mut Ui, heading: &str, names: &[String], then: &str| {
        if names.is_empty() {
            return;
        }
        ui.add_space(crate::sizes::GAP_S);
        ui.label(RichText::new(heading).font(theme::semibold(crate::sizes::BODY)).color(t.text));
        for name in names {
            ui.add(egui::Label::new(RichText::new(name.as_str()).color(t.text)).wrap());
        }
        ui.add(egui::Label::new(RichText::new(then).color(t.faint).small()).wrap());
    };
    list(ui, tl!("Accounts"), accounts, tl!("MailCraft asks for each account's password when it connects."));
    list(ui, tl!("AI models and MCP servers"), models, tl!("Give each key again in AI settings."));
    // The chats' key can't be given again: it was made on that computer and never shown.
    let locked = if chats > 0 { vec![tf!("Locked chats: {n}", n = chats)] } else { Vec::new() };
    list(
        ui,
        tl!("AI chats"),
        &locked,
        tl!("They're encrypted with that computer's key, so they open only there. Delete them in the assistant's chat list."),
    );
    close_row(ui)
}
