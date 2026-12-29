//! A loop's message waiting for the person's approval, as a card: why they're asked, what the
//! checks before sending found in it, its subject and text (both theirs to revise), the
//! signature added under it, the files it carries, whom it goes from and to (To and Cc
//! changeable, anyone new to the conversation said; blind copies as words), and what more
//! the loop may send in that conversation once it's approved (owner decision 1): how many
//! follow-ups without asking, for how many days and until when, and whether read receipts are
//! asked for (off unless they say, decision 8). It says when the message would leave the
//! Outbox. Approve and send runs `loop.approve`, bound to the message as the card showed it (its
//! revision); a revision is checked again by the engine before it's queued, and one the checks
//! find something new in comes back here to be read. Decline runs `loop.decline`. Open loops
//! shows it on the loop's card, and the assistant on its chat's card for the same message, so
//! it's approved the same way from either.

use std::collections::BTreeSet;

use egui::{Margin, RichText, Ui};
use mailcraft_engine::Session;
use mailcraft_engine::loops::reasons::{CHECKS, fill};
use mailcraft_engine::loops::{APPROVAL_DAYS_DEFAULT, Asked, FOLLOW_UPS_DEFAULT, FOLLOW_UPS_MOST, LoopItem};
use serde_json::{Value, json};

use super::words;
use crate::icons::{self, Icon};
use crate::sizes::{BODY, CAPTION, GAP_S, SURFACE_RADIUS};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

/// The days an approval may last, to choose from.
pub(super) const DAYS: [i64; 5] = [7, 14, 30, 60, 90];
/// The tallest the message's text grows on the card before it scrolls, in points.
const BODY_HEIGHT: f32 = 240.0;
/// The lines the box for the message's text starts with.
const BODY_ROWS: usize = 6;
const DAY: i64 = 86_400;

/// What the person chose on the card, kept between frames.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Choices {
    /// The revision of the message these were begun from: another since (the engine checked a
    /// revision again, or the agent proposed anew), they start over from it.
    base: String,
    to: String,
    cc: String,
    subject: String,
    body: String,
    follow_ups: u8,
    days: i64,
    receipts: bool,
}

impl Choices {
    /// As the card starts: the message as it would go, and the defaults.
    fn of(asked: &Asked, call: &str) -> Choices {
        Choices {
            base: asked.revision(call),
            to: asked.to.join(", "),
            cc: asked.cc.join(", "),
            subject: asked.subject.clone(),
            body: asked.body.clone(),
            follow_ups: FOLLOW_UPS_DEFAULT,
            days: APPROVAL_DAYS_DEFAULT,
            receipts: false,
        }
    }

    /// These, where they were begun from the message as it is now; else begun again from it,
    /// what was chosen of the follow-ups, days and receipts kept.
    fn for_message(self, asked: &Asked, call: &str) -> Choices {
        if self.base == asked.revision(call) {
            return self;
        }
        Choices { follow_ups: self.follow_ups, days: self.days, receipts: self.receipts, ..Choices::of(asked, call) }
    }

    /// Whether the person changed its subject or its text.
    fn rewritten(&self, asked: &Asked) -> bool {
        self.subject.trim() != asked.subject.trim() || self.body.trim() != asked.body.trim()
    }
}

/// Addresses as typed: those between commas and semicolons.
fn typed(text: &str) -> Vec<String> {
    text.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect()
}

/// Whether what's typed is whom the message went to as proposed.
fn same(typed: &[String], was: &[String]) -> bool {
    typed.iter().map(|a| a.to_lowercase()).eq(was.iter().cloned())
}

/// What Approve and send runs `loop.approve` with: the revision the card showed, whom it goes
/// to only where the person changed it, and its subject and text only where they rewrote them.
fn approved(l: &LoopItem, call: &str, asked: &Asked, c: &Choices) -> Value {
    let mut v = json!({"loop": l.id, "revision": asked.revision(call), "followUps": c.follow_ups, "days": c.days, "receipts": c.receipts});
    let (to, cc) = (typed(&c.to), typed(&c.cc));
    if !same(&to, &asked.to) || !same(&cc, &asked.cc) {
        v["to"] = json!(to);
        v["cc"] = json!(cc);
    }
    if c.subject.trim() != asked.subject.trim() {
        v["subject"] = json!(c.subject.trim());
    }
    if c.body.trim() != asked.body.trim() {
        v["body"] = json!(c.body.trim());
    }
    v
}

/// Those of `to` and `cc` the loop hasn't written to with the person's approval: not among the
/// recipients approved for its conversation, nor the people it follows. None for a loop with
/// neither (its first message: everyone is new, and the card says whom it goes to).
pub(super) fn new_people(l: &LoopItem, to: &[String], cc: &[String]) -> Vec<String> {
    let known: BTreeSet<&str> = l.approval.iter().flat_map(|a| a.recipients.iter()).chain(&l.people).map(String::as_str).collect();
    if known.is_empty() {
        return Vec::new();
    }
    let mut new: Vec<String> = Vec::new();
    for a in to.iter().chain(cc).map(|a| a.to_lowercase()) {
        if !known.contains(a.as_str()) && !new.contains(&a) {
            new.push(a);
        }
    }
    new
}

/// What will be allowed, said: how many follow-ups to whom, for how long.
fn allowed(c: &Choices) -> String {
    let people = typed(&c.to).into_iter().chain(typed(&c.cc)).collect::<Vec<_>>().join(", ");
    allowed_said(&people, c.follow_ups, c.days)
}

/// What will be allowed, said: up to `follow_ups` to `people` in this conversation, for `days`.
pub(super) fn allowed_said(people: &str, follow_ups: u8, days: i64) -> String {
    match (follow_ups, days) {
        (0, _) => tl!("Nothing more goes without asking: each later message is asked").to_string(),
        (1, 1) => tf!("Then one follow-up to {people} in this conversation goes without asking, for 1 day", people = people),
        (1, _) => tf!("Then one follow-up to {people} in this conversation goes without asking, for {days} days", people = people, days = days),
        (n, 1) => tf!("Then up to {count} follow-ups to {people} in this conversation go without asking, for 1 day", count = n, people = people),
        (n, _) => tf!(
            "Then up to {count} follow-ups to {people} in this conversation go without asking, for {days} days",
            count = n,
            people = people,
            days = days
        ),
    }
}

/// How long an approval lasts, in its drop-down: "30 days", and the one day an agent may propose.
fn days_said(days: i64) -> String {
    if days == 1 { tl!("1 day").to_string() } else { tf!("{n} days", n = days) }
}

/// What approving does now (`now`) and what it allows after, in one line that stands out: the
/// message queued at once told apart from the ones MailCraft's AI may send later by itself, with
/// when that ends (in its zone), or that each is asked while the switch over all of them is on.
pub(super) fn allowance_line(s: &Session, t: &Tokens, ui: &mut Ui, now: words::Now, follow_ups: u8, days: i64) {
    let asked_each = s.prefs.ai.agent_sending_paused;
    let until = s.clock.now.saturating_add(days.saturating_mul(DAY));
    let said = words::allowance(now, follow_ups, until, asked_each, &s.clock);
    let ink = if asked_each { t.warn } else { t.text };
    ui.add(egui::Label::new(RichText::new(said).font(theme::semibold(CAPTION)).color(ink)).wrap());
}

/// The card for `l`'s message `asked`, proposed as call `call`.
pub(crate) fn card(s: &Session, t: &Tokens, ui: &mut Ui, l: &LoopItem, call: &str, asked: &Asked, acts: &mut Vec<Action>) {
    let id = egui::Id::unique(("loop-approval", &l.id, call));
    let kept = ui.data(|d| d.get_temp::<Choices>(id));
    let mut c = kept.map_or_else(|| Choices::of(asked, call), |c| c.for_message(asked, call));
    let (fill, line) = t.card();
    egui::Frame::new().fill(fill).stroke(line).corner_radius(SURFACE_RADIUS).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let heading = if l.approval.is_none() { tl!("Approve the first message") } else { tl!("Approve this message") };
        ui.label(RichText::new(heading).font(theme::semibold(BODY)).color(t.text));
        let why = tf!("Asked because {why}", why = words::reason(&asked.why));
        ui.add(egui::Label::new(RichText::new(why).font(theme::regular(CAPTION)).color(t.dim)).wrap());
        checks(t, ui, asked);
        if let Some(left) = words::approval_left(s, l) {
            ui.label(RichText::new(left).font(theme::regular(CAPTION)).color(t.dim));
        }
        ui.add_space(GAP_S);
        draft(t, ui, &l.id, &mut c);
        signature(t, ui, &asked.signature);
        files(t, ui, &asked.files);
        ui.add_space(GAP_S);
        recipients(t, ui, l, asked, &mut c);
        ui.add_space(GAP_S);
        limits(t, ui, &mut c);
        ui.add(egui::Label::new(RichText::new(allowed(&c)).font(theme::regular(CAPTION)).color(t.text)).wrap());
        allowance_line(s, t, ui, words::Now::Queue, c.follow_ups, c.days);
        ui.add_space(GAP_S);
        let addressed = !typed(&c.to).is_empty();
        if !addressed {
            ui.label(RichText::new(tl!("Add at least one address to send it to")).font(theme::regular(CAPTION)).color(t.danger));
        }
        let written = !c.body.trim().is_empty() && !c.subject.trim().is_empty();
        if !written {
            ui.label(RichText::new(tl!("Write a subject and a message to send")).font(theme::regular(CAPTION)).color(t.danger));
        }
        if c.rewritten(asked) || !same(&typed(&c.to), &asked.to) || !same(&typed(&c.cc), &asked.cc) {
            let said = tl!("You changed it: it's checked again before it's queued");
            ui.add(egui::Label::new(RichText::new(said).font(theme::regular(CAPTION)).color(t.text)).wrap());
        }
        let goes = words::release(s.loop_release(l), &s.clock);
        ui.add(egui::Label::new(RichText::new(goes).font(theme::regular(CAPTION)).color(t.text)).wrap());
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, tl!("Approve and send"), t, addressed && written).clicked() {
                acts.push(Action::Run("loop.approve", approved(l, call, asked, &c)));
            }
            if widgets::secondary_button(ui, tl!("Decline"), t, true).clicked() {
                acts.push(Action::Run("loop.decline", json!({"loop": l.id})));
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(id, c));
}

/// What the checks before sending found in the message as it would go, where that isn't why
/// it's asked already: the person approves knowing it.
fn checks(t: &Tokens, ui: &mut Ui, asked: &Asked) {
    if asked.checks.is_empty() {
        return;
    }
    let found = fill(CHECKS, &[("found", &asked.checks.join("; "))]);
    if found == asked.why {
        return;
    }
    let said = crate::i18n::heading(&words::reason(&found));
    ui.add(egui::Label::new(RichText::new(said).font(theme::regular(CAPTION)).color(t.warn)).wrap());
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

/// The message's subject and its text, each in a box of its own to read and revise, the text
/// all of it (scrolled when long; `salt` tells one card's from another's).
fn draft(t: &Tokens, ui: &mut Ui, salt: &str, c: &mut Choices) {
    let named = ui.label(RichText::new(tl!("Subject")).font(theme::regular(CAPTION)).color(t.text));
    ui.add(widgets::line_edit(&mut c.subject).desired_width(f32::INFINITY)).labelled_by(named.id);
    let named = ui.label(RichText::new(tl!("Message")).font(theme::regular(CAPTION)).color(t.text));
    egui::ScrollArea::vertical().id_salt(("loop-approval-text", salt)).max_height(BODY_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
        let text = widgets::text_area(&mut c.body).font(theme::regular(CAPTION)).desired_width(f32::INFINITY).desired_rows(BODY_ROWS);
        ui.add(text).labelled_by(named.id);
    });
}

/// The signature added under a message's text as it's sent, as words: it's the account's own,
/// not changed here, and part of what goes.
pub(super) fn signature(t: &Tokens, ui: &mut Ui, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    ui.label(RichText::new(tl!("Your signature, added under it as it's sent")).font(theme::regular(CAPTION)).color(t.dim));
    ui.add(egui::Label::new(RichText::new(text.trim()).font(theme::regular(CAPTION)).color(t.dim)).wrap());
}

/// The files it carries, by name: none of a loop's files went before, so each is said as added.
fn files(t: &Tokens, ui: &mut Ui, names: &[String]) {
    if names.is_empty() {
        return;
    }
    ui.add_space(GAP_S);
    ui.horizontal_wrapped(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        icons::paint(ui.painter(), r, Icon::Attach, t.warn);
        let said = tf!("Files added: {names}", names = names.join(", "));
        ui.add(egui::Label::new(RichText::new(said).font(theme::semibold(CAPTION)).color(t.warn)).wrap());
    });
}

/// The address it goes from, as words (the loop's own, never changed here); To and Cc, each a
/// box of addresses between commas; its blind copies, as words; under them, whoever of To and Cc
/// is new to the conversation, as the boxes have it now.
fn recipients(t: &Tokens, ui: &mut Ui, l: &LoopItem, asked: &Asked, c: &mut Choices) {
    if !l.from.is_empty() {
        ui.label(RichText::new(tf!("From: {name}", name = l.from)).font(theme::regular(CAPTION)).color(t.text));
    }
    for (label, text) in [(tl!("To"), &mut c.to), (tl!("Cc"), &mut c.cc)] {
        let named = ui.label(RichText::new(label).font(theme::regular(CAPTION)).color(t.text));
        ui.add(widgets::line_edit(text).desired_width(f32::INFINITY)).labelled_by(named.id);
    }
    // Blind copies aren't the agent's to give, nor changed here: said, as they go too.
    if !asked.bcc.is_empty() {
        let said = tf!("Bcc: {names}", names = asked.bcc.join(", "));
        ui.add(egui::Label::new(RichText::new(said).font(theme::regular(CAPTION)).color(t.text)).wrap());
    }
    new_people_line(t, ui, &new_people(l, &typed(&c.to), &typed(&c.cc)));
}

/// Those new to a conversation, said so they stand out; nothing when there are none.
pub(super) fn new_people_line(t: &Tokens, ui: &mut Ui, new: &[String]) {
    if new.is_empty() {
        return;
    }
    let said = tf!("New to this conversation: {people}", people = new.join(", "));
    ui.add(egui::Label::new(RichText::new(said).font(theme::semibold(CAPTION)).color(t.warn)).wrap());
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
        let r = widgets::dropdown_label(ui, &days_said(*days), t);
        crate::menus::drop_down(&r).show(|ui| {
            for d in DAYS {
                if ui.selectable_label(*days == d, days_said(d)).clicked() {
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
    use mailcraft_engine::loops::ThreadApproval;

    const CALL: &str = "k1";

    fn asked() -> Asked {
        Asked { to: vec!["dana@client.example".into()], subject: "Contract".into(), body: "Could you sign it?".into(), ..Asked::default() }
    }

    fn a_loop() -> LoopItem {
        LoopItem { id: "l0000000001".into(), ..LoopItem::default() }
    }

    /// Unchanged, whom it goes to is left as the agent wrote it; changed, both fields are sent.
    /// The approval always names the revision the card showed.
    #[test]
    fn whom_it_goes_to_is_sent_only_when_changed() {
        let l = a_loop();
        let c = Choices { to: " Dana@Client.example ".into(), ..Choices::of(&asked(), CALL) };
        let v = approved(&l, CALL, &asked(), &c);
        assert_eq!((v.get("to"), v["followUps"].as_u64(), v["days"].as_i64(), v["receipts"].as_bool()), (None, Some(3), Some(30), Some(false)));
        assert_eq!(v["revision"], json!(asked().revision(CALL)));
        let c = Choices { to: "dana@client.example; lee@client.example".into(), ..Choices::of(&asked(), CALL) };
        let v = approved(&l, CALL, &asked(), &c);
        assert_eq!((v["to"].clone(), v["cc"].clone()), (json!(["dana@client.example", "lee@client.example"]), json!([])));
    }

    /// Its subject and text are sent only where the person rewrote them, and it's the revision
    /// they read that's named, not one of their own making.
    #[test]
    fn a_rewritten_draft_is_sent_with_the_revision_that_was_read() {
        let l = a_loop();
        let unchanged = Choices::of(&asked(), CALL);
        let v = approved(&l, CALL, &asked(), &unchanged);
        assert!(v.get("body").is_none() && v.get("subject").is_none() && !unchanged.rewritten(&asked()), "{v}");
        let c = Choices { body: "Could you sign it by Friday?\n".into(), subject: "Contract, signed".into(), ..unchanged };
        let v = approved(&l, CALL, &asked(), &c);
        assert!(c.rewritten(&asked()));
        assert_eq!((v["body"].clone(), v["subject"].clone()), (json!("Could you sign it by Friday?"), json!("Contract, signed")));
        assert_eq!(v["revision"], json!(asked().revision(CALL)), "what was read, for the engine to check the rest against");
        // The message changed under the card (checked again, or proposed anew): the card starts
        // over from it, keeping what was chosen of the approval.
        let now =
            Asked { body: "The contract is attached.".into(), checks: vec!["it says “attached” but nothing is attached".into()], ..asked() };
        let again = Choices { follow_ups: 1, days: 7, receipts: true, ..c.clone() }.for_message(&now, CALL);
        assert_eq!((again.body.as_str(), again.subject.as_str(), again.base), ("The contract is attached.", "Contract", now.revision(CALL)));
        assert_eq!((again.follow_ups, again.days, again.receipts), (1, 7, true));
        assert_eq!(c.clone().for_message(&asked(), CALL), c, "the same message: what's typed stays");
    }

    /// Who's new to a conversation is who the loop wasn't approved to write to and doesn't
    /// follow; a first message has nobody to compare with.
    #[test]
    fn people_new_to_the_conversation_are_told_apart() {
        let dana = vec!["dana@client.example".to_string()];
        let both = vec!["Dana@Client.example".to_string(), "boss@client.example".to_string()];
        assert!(new_people(&a_loop(), &both, &[]).is_empty(), "a first message: nobody to compare with");
        let followed = LoopItem { people: dana.clone(), ..a_loop() };
        assert_eq!(new_people(&followed, &both, &["boss@client.example".into()]), ["boss@client.example"]);
        let approval = ThreadApproval { recipients: ["lee@client.example".to_string()].into(), ..ThreadApproval::default() };
        let approved = LoopItem { approval: Some(approval), people: dana.clone(), ..a_loop() };
        assert!(new_people(&approved, &dana, &["lee@client.example".into()]).is_empty());
        assert_eq!(new_people(&approved, &dana, &["new@other.example".into()]), ["new@other.example"]);
    }

    /// What will be allowed is said as chosen.
    #[test]
    fn what_will_be_allowed_is_said() {
        let c = Choices { cc: "lee@client.example".into(), ..Choices::of(&asked(), CALL) };
        assert_eq!(
            allowed(&c),
            "Then up to 3 follow-ups to dana@client.example, lee@client.example in this conversation go without asking, for 30 days"
        );
        assert!(allowed(&Choices { follow_ups: 0, ..c }).starts_with("Nothing more"));
    }

    /// One day, as an agent may propose, is said as one: in the sentence and in the drop-down.
    #[test]
    fn an_approval_for_one_day_is_not_said_as_several() {
        const DANA: &str = "dana@client.example";
        assert_eq!(allowed_said(DANA, 1, 1), format!("Then one follow-up to {DANA} in this conversation goes without asking, for 1 day"));
        assert_eq!(allowed_said(DANA, 3, 1), format!("Then up to 3 follow-ups to {DANA} in this conversation go without asking, for 1 day"));
        assert_eq!(allowed_said(DANA, 1, 7), format!("Then one follow-up to {DANA} in this conversation goes without asking, for 7 days"));
        assert!(allowed_said(DANA, 0, 1).starts_with("Nothing more"));
        assert_eq!((days_said(1), days_said(30)), ("1 day".to_string(), "30 days".to_string()));
    }
}
