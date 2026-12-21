//! AI settings › Assistant › Secrets (issue #225): the API keys and passwords scripts use, kept
//! in the keychain, listed by name and the hosts each may go to (never a value), each changed
//! or removed (asked first: it can't be undone); one added; and the kept scripts whose code
//! holds what looks like a key, each with a way to move it into a secret. Only the person
//! changes them (the commands are theirs alone).

use super::*;
use crate::dialogs::{SecretForm, secret_kind_said};

pub(in crate::panes::backstage::options) fn secrets(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if s.prefs.ai.profiles.is_empty() {
        return;
    }
    let about = tl!(
        "API keys and passwords your scripts use, kept in the keychain. A script reads one by its name with secret(), only in a web request to the hosts you give: no model ever sees it"
    );
    card(ui, t, tl!("Secrets"), Some(about), |ui| {
        let mut first = true;
        for k in &s.prefs.ai.secrets {
            let mut said = tf!("Goes to {hosts}", hosts = k.hosts.join(", "));
            if let Some(e) = s.ai.key_errors.get(&k.key_name()) {
                said = format!("{said} · {}", tf!("Not kept in the keychain: {error}", error = e.as_str()));
            }
            setting(ui, t, first, &k.name, Some(&said), |ui| {
                if button(ui, &k.name, tl!("Remove…"), true).clicked() {
                    acts.push(Action::Dialog(Dialog::RemoveSecret { name: k.name.clone() }));
                }
                if button(ui, &k.name, tl!("Change…"), true).clicked() {
                    acts.push(Action::Dialog(Dialog::Secret(Box::new(SecretForm::change(&k.name, &k.hosts)))));
                }
            });
            first = false;
        }
        let more = tl!("Its name, the hosts it may go to, and its value");
        setting(ui, t, first, tl!("Add a secret"), Some(more), |ui| {
            if ui.button(tl!("Add…")).clicked() {
                acts.push(Action::Dialog(Dialog::Secret(Box::default())));
            }
        });
        for held in s.scripts_holding_keys() {
            let label = tf!("{script} holds a key", script = held.script.as_str());
            let said = tf!("{kind} on line {line}: keep it as a secret instead", kind = secret_kind_said(held.kind), line = held.line);
            setting(ui, t, false, &label, Some(&said), |ui| {
                if button(ui, &held.script, tl!("Move to a secret…"), true).clicked() {
                    acts.push(Action::Dialog(Dialog::Secret(Box::new(SecretForm::moving(&held.script, held.kind, held.line)))));
                }
            });
        }
    });
}
