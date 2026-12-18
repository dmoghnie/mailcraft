//! A loop's message waiting for the person's approval, as a card: why they're asked, its subject
//! and text, whom it goes to (both changeable), and what more the loop may send in that
//! conversation once it's approved (owner decision 1): how many follow-ups without asking, for
//! how many days, and whether read receipts are asked for (off unless they say, decision 8). It
//! says in a sentence what will be allowed. Approve and send runs `loop.approve`, Decline
//! `loop.decline`. Open loops shows it on the loop's card, and the assistant on its chat's card
//! for the same message, so it's approved the same way from either.

use egui::{Margin, RichText, Stroke, Ui};
use mailcraft_engine::loops::{APPROVAL_DAYS_DEFAULT, Asked, FOLLOW_UPS_DEFAULT, FOLLOW_UPS_MOST, LoopItem};
use serde_json::{Value, json};

use crate::icons::{self, Icon};
use crate::sizes::{BODY, CAPTION, GAP_S, SURFACE_RADIUS};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

/// The days an approval may last, to choose from.
pub(super) const DAYS: [i64; 5] = [7, 14, 30, 60, 90];
/// The tallest the message's text grows on the card before it scrolls, in points.
const BODY_HEIGHT: f32 = 240.0;

/// What the person chose on the card, kept between frames.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Choices {
    to: String,
    cc: String,
    follow_ups: u8,
    days: i64,
    receipts: bool,
}

impl Choices {
    /// As the card starts: whom the message goes to, and the defaults.
    fn of(asked: &Asked) -> Choices {
        Choices { to: asked.to.join(", "), cc: asked.cc.join(", "), follow_ups: FOLLOW_UPS_DEFAULT, days: APPROVAL_DAYS_DEFAULT, receipts: false }
    }
}

/// Addresses as typed: those between commas and semicolons.
fn typed(text: &str) -> Vec<String> {
    text.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect()
}

/// What Approve and send runs `loop.approve` with: whom it goes to only where the person changed
/// it.
fn approved(l: &LoopItem, asked: &Asked, c: &Choices) -> Value {
    let mut v = json!({"loop": l.id, "followUps": c.follow_ups, "days": c.days, "receipts": c.receipts});
    let (to, cc) = (typed(&c.to), typed(&c.cc));
    let same = |typed: &[String], was: &[String]| typed.iter().map(|a| a.to_lowercase()).eq(was.iter().cloned());
    if !same(&to, &asked.to) || !same(&cc, &asked.cc) {
        v["to"] = json!(to);
        v["cc"] = json!(cc);
    }
    v
}

/// What will be allowed, said: how many follow-ups to whom, for how long.
fn allowed(c: &Choices) -> String {
    let people = typed(&c.to).into_iter().chain(typed(&c.cc)).collect::<Vec<_>>().join(", ");
    allowed_said(&people, c.follow_ups, c.days)
}

/// What will be allowed, said: up to `follow_ups` to `people` in this conversation, for `days`.
pub(super) fn allowed_said(people: &str, follow_ups: u8, days: i64) -> String {
    match follow_ups {
        0 => tl!("Nothing more goes without asking: each later message is asked").to_string(),
        1 => tf!("Then one follow-up to {people} in this conversation goes without asking, for {days} days", people = people, days = days),
        n => tf!(
            "Then up to {count} follow-ups to {people} in this conversation go without asking, for {days} days",
            count = n,
            people = people,
            days = days
        ),
    }
}

/// The card for `l`'s message `asked`, proposed as call `call`.
pub(crate) fn card(t: &Tokens, ui: &mut Ui, l: &LoopItem, call: &str, asked: &Asked, acts: &mut Vec<Action>) {
    let id = egui::Id::unique(("loop-approval", &l.id, call));
    let mut c = ui.data(|d| d.get_temp::<Choices>(id)).unwrap_or_else(|| Choices::of(asked));
    egui::Frame::new().fill(t.accent_soft).stroke(Stroke::new(1.0, t.accent)).corner_radius(SURFACE_RADIUS).inner_margin(Margin::same(12)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            let heading = if l.approval.is_none() { tl!("Approve the first message") } else { tl!("Approve this message") };
            ui.label(RichText::new(heading).font(theme::semibold(BODY)).color(t.text));
            let why = tf!("Asked because {why}", why = super::words::reason(&asked.why));
            ui.add(egui::Label::new(RichText::new(why).font(theme::regular(CAPTION)).color(t.dim)).wrap());
            ui.add_space(GAP_S);
            message(t, ui, &l.id, &asked.subject, &asked.body);
            files(t, ui, &asked.files);
            ui.add_space(GAP_S);
            recipients(t, ui, &mut c);
            ui.add_space(GAP_S);
            limits(t, ui, &mut c);
            ui.add(egui::Label::new(RichText::new(allowed(&c)).font(theme::regular(CAPTION)).color(t.text)).wrap());
            ui.add_space(GAP_S);
            let ready = !typed(&c.to).is_empty();
            if !ready {
                ui.label(RichText::new(tl!("Add at least one address to send it to")).font(theme::regular(CAPTION)).color(t.danger));
            }
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, tl!("Approve and send"), t, ready).clicked() {
                    acts.push(Action::Run("loop.approve", approved(l, asked, &c)));
                }
                if widgets::secondary_button(ui, tl!("Decline"), t, true).clicked() {
                    acts.push(Action::Run("loop.decline", json!({"loop": l.id})));
                }
            });
        },
    );
    ui.data_mut(|d| d.insert_temp(id, c));
}

/// A message's subject and its text, all of it (scrolled when long; `salt` tells one card's from
/// another's): what's approved is what was read.
pub(super) fn message(t: &Tokens, ui: &mut Ui, salt: &str, subject: &str, body: &str) {
    let subject = if subject.trim().is_empty() { tl!("(no subject)").to_string() } else { subject.to_string() };
    ui.label(RichText::new(tf!("Subject: {subject}", subject = subject)).font(theme::semibold(CAPTION)).color(t.text));
    egui::Frame::new().fill(t.surface).corner_radius(crate::sizes::CONTROL_RADIUS).inner_margin(Margin::same(8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::vertical().id_salt(("loop-approval-text", salt)).max_height(BODY_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(body).font(theme::regular(CAPTION)).color(t.text)).wrap());
        });
    });
}

/// The files it carries, by name: what's approved is what was seen.
fn files(t: &Tokens, ui: &mut Ui, names: &[String]) {
    if names.is_empty() {
        return;
    }
    ui.add_space(GAP_S);
    ui.horizontal_wrapped(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        icons::paint(ui.painter(), r, Icon::Attach, t.text);
        ui.add(egui::Label::new(RichText::new(names.join(", ")).font(theme::regular(CAPTION)).color(t.text)).wrap());
    });
}

/// To and Cc, each a box of addresses between commas.
fn recipients(t: &Tokens, ui: &mut Ui, c: &mut Choices) {
    for (label, text) in [(tl!("To"), &mut c.to), (tl!("Cc"), &mut c.cc)] {
        let named = ui.label(RichText::new(label).font(theme::regular(CAPTION)).color(t.text));
        ui.add(widgets::line_edit(text).desired_width(f32::INFINITY)).labelled_by(named.id);
    }
}

/// How many follow-ups go without asking, for how long, and read receipts.
fn limits(t: &Tokens, ui: &mut Ui, c: &mut Choices) {
    terms(t, ui, &mut c.follow_ups, &mut c.days);
    ui.checkbox(&mut c.receipts, tl!("Ask for read receipts"));
}

/// How many follow-ups go without asking, and for how many days: a stepper and a drop-down.
pub(super) fn terms(t: &Tokens, ui: &mut Ui, follow_ups: &mut u8, days: &mut i64) {
    ui.horizontal_wrapped(|ui| {
        let named = ui.label(RichText::new(tl!("Follow-ups without asking")).font(theme::regular(CAPTION)).color(t.text));
        ui.add(egui::DragValue::new(follow_ups).range(0..=FOLLOW_UPS_MOST)).labelled_by(named.id);
        ui.add_space(GAP_S);
        ui.label(RichText::new(tl!("For")).font(theme::regular(CAPTION)).color(t.text));
        let r = widgets::dropdown_label(ui, &tf!("{n} days", n = *days), t);
        crate::menus::drop_down(&r).show(|ui| {
            for d in DAYS {
                if ui.selectable_label(*days == d, tf!("{n} days", n = d)).clicked() {
                    *days = d;
                    ui.close();
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked() -> Asked {
        Asked { to: vec!["dana@client.example".into()], cc: Vec::new(), ..Asked::default() }
    }

    /// Unchanged, whom it goes to is left as the agent wrote it; changed, both fields are sent.
    #[test]
    fn whom_it_goes_to_is_sent_only_when_changed() {
        let l = LoopItem { id: "l0000000001".into(), ..LoopItem::default() };
        let c = Choices { to: " Dana@Client.example ".into(), ..Choices::of(&asked()) };
        let v = approved(&l, &asked(), &c);
        assert_eq!((v.get("to"), v["followUps"].as_u64(), v["days"].as_i64(), v["receipts"].as_bool()), (None, Some(3), Some(30), Some(false)));
        let c = Choices { to: "dana@client.example; lee@client.example".into(), ..Choices::of(&asked()) };
        let v = approved(&l, &asked(), &c);
        assert_eq!((v["to"].clone(), v["cc"].clone()), (json!(["dana@client.example", "lee@client.example"]), json!([])));
    }

    /// What will be allowed is said as chosen.
    #[test]
    fn what_will_be_allowed_is_said() {
        let c = Choices { cc: "lee@client.example".into(), ..Choices::of(&asked()) };
        assert_eq!(
            allowed(&c),
            "Then up to 3 follow-ups to dana@client.example, lee@client.example in this conversation go without asking, for 30 days"
        );
        assert!(allowed(&Choices { follow_ups: 0, ..c }).starts_with("Nothing more"));
    }
}
