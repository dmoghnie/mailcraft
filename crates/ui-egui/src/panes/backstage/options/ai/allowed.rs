//! AI settings › Always allowed (design C): what MailCraft's AI may change without asking, in
//! chats and in each automation. A switch pauses it all, the rules kept; what's always asked is
//! said plainly; each rule is listed by the change and the accounts it covers, grouped by where
//! it applies, with Forget; and one is added from drop-downs. Outside agents have their own list,
//! under File › Options › AI agents, linked from here. Only the person changes any of it (the
//! commands are theirs alone).

use std::collections::BTreeSet;

use super::*;
use crate::panes::assistant::{allowed_accounts_said, allowed_action_said, allowed_source_said};
use mailcraft_engine::allowing::{AllowRule, AllowSource, Allowable};

/// The switch, what's always asked, and where outside agents are set.
pub(in crate::panes::backstage::options) fn allowed(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let about = tl!("Changes MailCraft's AI may make without asking, in chats and automations. Each can be undone from its chat");
    card(ui, t, tl!("Always allowed"), Some(about), |ui| {
        let pause = Switch {
            label: tl!("Pause Always allow"),
            about: Some(tl!(
                "While it's on, nothing runs under a rule: every change MailCraft's AI or an outside AI agent proposes waits for your approval, and the rules are kept. The commands outside agents run without asking (File › Options › AI agents) aren't paused"
            )),
            on: s.prefs.ai.always_paused,
            cmd: "assistant.allowPause",
        };
        switch_row(s, ui, t, true, pause, acts);
        let asked =
            tl!("Sending (beyond a conversation you approved), deleting, moving to Junk Email, rules, settings, and anything arriving mail started");
        setting(ui, t, false, tl!("Always asked"), Some(asked), |_| {});
        let agents = tl!("AI agents outside MailCraft have their own list, under File › Options › AI agents");
        setting(ui, t, false, tl!("AI agents"), Some(agents), |ui| {
            if button(ui, tl!("AI agents"), tl!("Open"), true).clicked() {
                acts.push(Action::OptionsAt(crate::backstage::Section::Agents));
            }
        });
    });
}

/// The rules, grouped by where they apply (chats first, then each automation), each with
/// Forget; and one added.
pub(in crate::panes::backstage::options) fn rules(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let rules = &s.prefs.ai.always;
    let about = tl!("Each lets MailCraft's AI make one kind of change in the accounts named, without asking");
    card(ui, t, tl!("Rules"), Some(about), |ui| {
        if rules.is_empty() {
            ui.label(RichText::new(tl!("No rules yet")).color(t.text));
            let how = tl!("Choose “Always allow this” on a change MailCraft's AI proposes, or add one here");
            ui.label(RichText::new(how).small().color(t.dim));
            ui.add_space(crate::sizes::GAP_S);
        }
        let sources: BTreeSet<&AllowSource> = rules.iter().map(|r| &r.source).collect();
        for (n, source) in sources.into_iter().enumerate() {
            ui.add_space(4.0);
            ui.label(RichText::new(sentence(&allowed_source_said(s, source))).font(crate::theme::semibold(crate::sizes::BODY)).color(t.text));
            for (i, r) in rules.iter().filter(|r| r.source == *source).enumerate() {
                ui.push_id(("always-rule", n, i), |ui| rule(s, t, ui, i == 0, r, acts));
            }
        }
        add(s, t, ui, acts);
    });
}

/// `said` with its first letter a capital: a group's heading, from the words that end a rule's
/// line ("in chats").
fn sentence(said: &str) -> String {
    let mut chars = said.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// A rule: its change, the accounts it covers and since when; Forget.
fn rule(s: &Session, t: &Tokens, ui: &mut Ui, first: bool, r: &AllowRule, acts: &mut Vec<Action>) {
    let change = allowed_action_said(s, &r.action);
    let since = crate::i18n::date(&mailcraft_engine::model::dates::list_time(r.since, &s.clock));
    let about = tf!("{accounts} · since {date}", accounts = allowed_accounts_said(s, &r.accounts), date = since);
    // Named whole to a screen reader: the same change may be allowed in chats and an automation.
    let whose = format!("{change} {}", allowed_source_said(s, &r.source));
    setting(ui, t, first, &change, Some(&about), |ui| {
        if button(ui, &whose, tl!("Forget"), true).clicked() {
            acts.push(Action::Run("assistant.allow", json!({"action": r.action, "accounts": r.accounts, "source": r.source, "on": false})));
        }
    });
}

/// What a new rule is made of, as its drop-downs are set: a change (by its place in
/// `Allowable::LISTED`), an account (none: all of them) and an automation (none: chats).
#[derive(Clone, Default, PartialEq)]
struct Adding {
    action: usize,
    account: Option<String>,
    automation: Option<String>,
}

/// A rule added: its change, its accounts and where it applies, from drop-downs.
fn add(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let id = ui.make_persistent_id("always-adding");
    let mut adding: Adding = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let about = tl!("A kind of change, the accounts it covers, and where it's made without asking");
    setting(ui, t, s.prefs.ai.always.is_empty(), tl!("Add a rule"), Some(about), |ui| {
        // A row's controls run from its end: Add, nearest it, goes first, so the row reads as
        // the rule does (the change, its accounts, where), then Add.
        ui.horizontal_wrapped(|ui| {
            if button(ui, tl!("Add a rule"), tl!("Add"), true).clicked() {
                let action = Allowable::LISTED.get(adding.action).cloned().unwrap_or(Allowable::MoveMessages);
                let accounts = adding.account.as_ref().map_or_else(|| json!("all"), |a| json!([a]));
                let source = adding.automation.as_ref().map_or_else(|| AllowSource::Chats, |name| AllowSource::Automation { name: name.clone() });
                acts.push(Action::Run("assistant.allow", json!({"action": action, "accounts": accounts, "source": source})));
            }
            pick_where(s, ui, &mut adding.automation);
            pick_account(s, ui, &mut adding.account);
            pick_action(s, ui, &mut adding.action);
        });
    });
    ui.data_mut(|d| d.insert_temp(id, adding));
}

/// The change a new rule names.
fn pick_action(s: &Session, ui: &mut Ui, at: &mut usize) {
    let choices: Vec<usize> = (0..Allowable::LISTED.len()).collect();
    let said = |i: usize| Allowable::LISTED.get(i).map(|a| allowed_action_said(s, a)).unwrap_or_default();
    let r = egui::ComboBox::from_id_salt("always-add-action")
        .width(200.0)
        .selected_text(said(*at))
        .show_choices(ui, |ui| {
            for i in &choices {
                ui.selectable_value(at, *i, said(*i));
            }
        })
        .response
        .accessible_name(tl!("Change"));
    crate::drop_down::keys(ui, &r, at, &choices);
}

/// The accounts a new rule covers: all there are now, or one.
fn pick_account(s: &Session, ui: &mut Ui, at: &mut Option<String>) {
    let mut choices: Vec<Option<String>> = vec![None];
    choices.extend(s.accounts.iter().map(|a| Some(a.config.id.clone())));
    if !choices.contains(at) {
        *at = None;
    }
    let said = |x: &Option<String>| match x {
        None => tl!("All accounts").to_string(),
        Some(id) => allowed_accounts_said(s, &BTreeSet::from([id.clone()])),
    };
    let r = egui::ComboBox::from_id_salt("always-add-account")
        .width(200.0)
        .selected_text(said(at))
        .show_choices(ui, |ui| {
            for x in &choices {
                ui.selectable_value(at, x.clone(), said(x));
            }
        })
        .response
        .accessible_name(tl!("Accounts"));
    crate::drop_down::keys(ui, &r, at, &choices);
}

/// Where a new rule applies: chats, or one automation.
fn pick_where(s: &Session, ui: &mut Ui, at: &mut Option<String>) {
    let mut choices: Vec<Option<String>> = vec![None];
    choices.extend(s.ai.assistant.automations().iter().map(|a| Some(a.name.clone())));
    if !choices.contains(at) {
        *at = None;
    }
    let said = |x: &Option<String>| {
        let source = x.as_ref().map_or(AllowSource::Chats, |name| AllowSource::Automation { name: name.clone() });
        sentence(&allowed_source_said(s, &source))
    };
    let r = egui::ComboBox::from_id_salt("always-add-where")
        .width(200.0)
        .selected_text(said(at))
        .show_choices(ui, |ui| {
            for x in &choices {
                ui.selectable_value(at, x.clone(), said(x));
            }
        })
        .response
        .accessible_name(tl!("Where"));
    crate::drop_down::keys(ui, &r, at, &choices);
}

/// The changes an automation may make without asking, as its line in the Automations card says
/// them; none when it may make none.
pub(in crate::panes::backstage::options) fn of_automation(s: &Session, name: &str) -> Option<String> {
    let changes: Vec<String> = s
        .prefs
        .ai
        .always
        .iter()
        .filter(|r| matches!(&r.source, AllowSource::Automation { name: n } if n == name))
        .map(|r| allowed_action_said(s, &r.action))
        .collect();
    (!changes.is_empty()).then(|| tf!("Always allowed: {changes}", changes = changes.join(", ")))
}
