//! AI settings › Automations › Open loops (fork issue 186): how MailCraft's AI sends mail in an
//! open loop (every message asked, and how many minutes one waits in the Outbox before it goes,
//! where it can be cancelled), and which accounts' new mail is read for commitments. The last
//! two were commands alone (`options.agentSendHold`, `options.commitments`).

use super::*;

/// The holds offered, in minutes: the engine takes any from 1 to 60, and one chosen elsewhere
/// that isn't among these is shown among them.
const HOLDS: [u32; 7] = [1, 2, 5, 10, 15, 30, 60];

pub(in crate::panes::backstage::options) fn loops(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let about = tl!("How MailCraft's AI sends mail in open loops, and whether it looks for commitments in your mail");
    card(ui, t, tl!("Open loops"), Some(about), |ui| {
        let asked = Switch {
            label: tl!("Ask before every message the AI sends"),
            about: Some(tl!("Every message MailCraft's AI writes waits for your approval, whatever a conversation's approval allows")),
            on: s.prefs.ai.agent_sending_paused,
            cmd: "options.agentSendingPaused",
        };
        switch_row(s, ui, t, true, asked, acts);
        hold(s, t, ui, acts);
        commitments(s, t, ui, acts);
    });
}

/// How long the AI's messages wait in the Outbox before they go.
fn hold(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let label = tl!("Hold messages before they go");
    let about = tl!("A message MailCraft's AI sends waits this long in the Outbox, where you can cancel it");
    setting_by(s, "options.agentSendHold", ui, t, false, label, Some(about), |ui| {
        let now = u32::try_from(s.prefs.ai.agent_send_hold() / 60).unwrap_or(mailcraft_engine::loops::HOLD_MINS_DEFAULT);
        let mut choices = HOLDS.to_vec();
        if !choices.contains(&now) {
            choices.push(now);
            choices.sort_unstable();
        }
        let shown = |m: u32| tf!("{n} min", n = m);
        let r = egui::ComboBox::from_id_salt("agent-send-hold")
            .width(120.0)
            .selected_text(shown(now))
            .show_choices(ui, |ui| {
                for m in &choices {
                    if ui.selectable_label(*m == now, shown(*m)).clicked() && *m != now {
                        acts.push(Action::Run("options.agentSendHold", json!({"minutes": m})));
                    }
                }
            })
            .response
            // The setting's name is beside it in the row, which doesn't hand it on.
            .accessible_name(label);
        let mut chosen = now;
        crate::drop_down::keys(ui, &r, &mut chosen, &choices);
        if chosen != now {
            acts.push(Action::Run("options.agentSendHold", json!({"minutes": chosen})));
        }
    });
}

/// Each account's switch for reading its new mail for commitments: off until turned on, and
/// said where it's on but nothing is read (the account's mail may not go to the model).
fn commitments(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let about = tl!("The model for quick decisions reads this account's new mail for who promised what to whom, where its mail may go to it");
    for (i, a) in s.accounts.iter().enumerate() {
        let c = &a.config;
        let named = if c.email.is_empty() { &c.name } else { &c.email };
        let label = tf!("Find commitments in mail: {email}", email = named);
        let on = s.prefs.ai.commitments.contains(&c.id);
        let unread = tl!("Its mail may not go to the model for quick decisions, so nothing is read");
        let said = if on && !s.commitments_read_in(&c.id) { Some(unread) } else { (i == 0).then_some(about) };
        setting_by(s, "options.commitments", ui, t, false, &label, said, |ui| {
            let mut v = on;
            if widgets::switch(ui, t, &mut v, &label).changed() {
                acts.push(Action::Run("options.commitments", json!({"account": c.id, "on": v})));
            }
        });
    }
}
