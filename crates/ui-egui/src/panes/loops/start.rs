//! An open loop MailCraft's AI proposes starting (`start_loop`), as a card in its chat: its goal,
//! its first message (whom to, its subject and all its text), and what approving it allows after (owner decision 1): how
//! many follow-ups without asking, for how many days, which the person may change before they
//! approve. Approve runs `loop.approveStart` with them, Decline `assistant.decide`.

use egui::{Margin, RichText, Stroke, Ui};
use mailcraft_engine::loops::{APPROVAL_DAYS_DEFAULT, FOLLOW_UPS_DEFAULT, FOLLOW_UPS_MOST};
use mailcraft_engine::{Chat, ToolRun};
use serde_json::{Value, json};

use super::approval::{allowed_said, terms};
use crate::panes::assistant::run_line;
use crate::sizes::{BODY, CAPTION, GAP_S, SURFACE_RADIUS};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

/// What the person chose on the card, kept between frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Terms {
    follow_ups: u8,
    days: i64,
}

impl Terms {
    /// As the agent proposed them in `input`, else the defaults; within their bounds.
    fn of(input: &Value) -> Terms {
        let n = |k: &str| input.get(k).and_then(Value::as_i64);
        let follow_ups = n("follow_ups").and_then(|n| u8::try_from(n).ok()).filter(|n| *n <= FOLLOW_UPS_MOST).unwrap_or(FOLLOW_UPS_DEFAULT);
        let days = n("days").filter(|d| mailcraft_engine::loops::APPROVAL_DAYS.contains(d)).unwrap_or(APPROVAL_DAYS_DEFAULT);
        Terms { follow_ups, days }
    }
}

/// Whom the first message in `input` goes to, as the agent wrote it.
fn people(input: &Value) -> String {
    let list = |k: &str| -> Vec<String> {
        match input.get(k) {
            Some(Value::String(s)) => s.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect(),
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
            _ => Vec::new(),
        }
    };
    list("to").into_iter().chain(list("cc")).take(mailcraft_engine::loops::PEOPLE_MOST).collect::<Vec<_>>().join(", ")
}

/// What Approve runs.
fn approved(chat: &str, call: &str, t: Terms) -> Value {
    json!({"chat": chat, "call": call, "followUps": t.follow_ups, "days": t.days})
}

/// The card for `run`, proposed with `input` in `chat`.
pub(crate) fn card(ui: &mut Ui, t: &Tokens, chat: &Chat, run: &ToolRun, input: &Value, acts: &mut Vec<Action>) {
    let id = egui::Id::unique(("loop-start", &chat.id, &run.call));
    let mut c = ui.data(|d| d.get_temp::<Terms>(id)).unwrap_or_else(|| Terms::of(input));
    ui.add_space(4.0);
    egui::Frame::new().fill(t.accent_soft).stroke(Stroke::new(1.0, t.accent)).corner_radius(SURFACE_RADIUS).inner_margin(Margin::same(12)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tl!("Start an open loop")).font(theme::semibold(BODY)).color(t.text));
            let goal = input.get("goal").and_then(Value::as_str).unwrap_or_default();
            ui.add(egui::Label::new(RichText::new(goal).font(theme::regular(BODY)).color(t.text)).wrap());
            let people = people(input);
            match input.get("body").and_then(Value::as_str).filter(|b| !b.trim().is_empty()) {
                // The first message, all of it, and whom it goes to: what's approved is what was
                // read (owner decision 1).
                Some(body) => {
                    ui.add_space(GAP_S);
                    // An answer naming no one goes to whom its line says (the conversation's).
                    let to = if people.is_empty() { run_line(run) } else { tf!("To: {names}", names = people) };
                    ui.add(egui::Label::new(RichText::new(to).font(theme::regular(CAPTION)).color(t.text)).wrap());
                    let subject = input.get("subject").and_then(Value::as_str).unwrap_or_default();
                    super::approval::message(t, ui, &format!("{}-{}", chat.id, run.call), subject, body);
                }
                // None: it follows a conversation already there, as its line says.
                None if !run.what.is_empty() => {
                    ui.add(egui::Label::new(RichText::new(run_line(run)).font(theme::regular(CAPTION)).color(t.dim)).wrap());
                }
                None => {}
            }
            ui.add_space(GAP_S);
            terms(t, ui, &mut c.follow_ups, &mut c.days);
            if !people.is_empty() {
                ui.add(
                    egui::Label::new(RichText::new(allowed_said(&people, c.follow_ups, c.days)).font(theme::regular(CAPTION)).color(t.text)).wrap(),
                );
            }
            ui.add_space(GAP_S);
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, tl!("Approve"), t, true).clicked() {
                    acts.push(Action::Run("loop.approveStart", approved(&chat.id, &run.call, c)));
                }
                if widgets::secondary_button(ui, tl!("Decline"), t, true).clicked() {
                    acts.push(Action::Run("assistant.decide", json!({"chat": chat.id, "call": run.call, "approve": false})));
                }
            });
        },
    );
    ui.data_mut(|d| d.insert_temp(id, c));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card starts at what the agent proposed, within bounds, and Approve sends what the
    /// person chose.
    #[test]
    fn the_card_starts_at_the_proposal_and_approves_the_choice() {
        assert_eq!(Terms::of(&json!({"follow_ups": 2, "days": 10})), Terms { follow_ups: 2, days: 10 });
        assert_eq!(Terms::of(&json!({"follow_ups": 99, "days": 0})), Terms { follow_ups: FOLLOW_UPS_DEFAULT, days: APPROVAL_DAYS_DEFAULT });
        assert_eq!(people(&json!({"to": ["dana@client.example"], "cc": "lee@client.example"})), "dana@client.example, lee@client.example");
        let v = approved("c1", "call_0", Terms { follow_ups: 0, days: 7 });
        assert_eq!(v, json!({"chat": "c1", "call": "call_0", "followUps": 0, "days": 7}));
    }
}
