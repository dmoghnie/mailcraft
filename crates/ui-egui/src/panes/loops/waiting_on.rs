//! The mail the person waits on that no loop follows: sent mail nobody answered (No answer yet),
//! each opened with a click, followed up or dismissed as the Inbox's own list does it, or
//! tracked as a loop; and sent mail flagged to be followed up, waiting for a reply.

use egui::{RichText, Sense, Ui};
use mailcraft_engine::Session;
use mailcraft_engine::loops::WaitingOn;
use mailcraft_engine::model::{addr, dates};
use serde_json::json;

use super::words;
use crate::sizes::CAPTION;
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

pub(super) fn list(s: &Session, t: &Tokens, ui: &mut Ui, items: &[WaitingOn], acts: &mut Vec<Action>) {
    for w in items {
        match w {
            WaitingOn::NoAnswer(m) => {
                let subject = if m.subject.trim().is_empty() { tl!("(no subject)") } else { m.subject.as_str() };
                let text = format!("{} · {subject}", tf!("To: {names}", names = addr::display_list(&m.to)));
                let said = tf!("No answer yet, sent {when}", when = words::when(m.when(), &s.clock));
                let key = m.key.to_id();
                let (shown, act) = egui::containers::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| {
                        ui.vertical(|ui| {
                            let r = ui.add(egui::Label::new(RichText::new(&text).color(t.text)).sense(Sense::click()).truncate());
                            ui.label(RichText::new(said).font(theme::regular(CAPTION)).color(t.dim));
                            r.on_hover_text(&text).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                        })
                        .inner
                    },
                    |ui| {
                        let dismiss = widgets::tiny_icon_button(ui, crate::icons::Icon::Close, "Dismiss", t).clicked();
                        let track = ui.small_button(tl!("Track as an open loop")).clicked();
                        let follow = ui.small_button(tl!("Write a follow-up")).clicked();
                        if dismiss {
                            Some("mail.noAnswerDismiss")
                        } else if track {
                            Some("loop.track")
                        } else {
                            follow.then_some("mail.noAnswerFollowUp")
                        }
                    },
                );
                if shown {
                    acts.push(Action::Run("mail.goTo", json!({"key": key})));
                }
                // A follow-up's text is written by MailCraft's AI too, once a model is set up, as
                // the Inbox's No answer yet does.
                let write = !s.prefs.ai.profiles.is_empty();
                if let Some(id) = act {
                    acts.push(Action::Run(id, json!({"key": key, "write": write && id == "mail.noAnswerFollowUp"})));
                }
            }
            WaitingOn::ReplyWatch { subject, to, since, due, .. } => {
                let subject = if subject.trim().is_empty() { tl!("(no subject)") } else { subject.as_str() };
                ui.label(RichText::new(format!("{} · {subject}", tf!("To: {names}", names = to.join(", ")))).color(t.text));
                let mut said = tf!("Flagged to follow up, sent {when}", when = words::when(*since, &s.clock));
                if let Some(day) = due {
                    said = format!("{said} · {}", tf!("Due {day}", day = crate::i18n::date(&dates::day_short(*day, &s.clock))));
                }
                ui.label(RichText::new(said).font(theme::regular(CAPTION)).color(t.dim));
            }
        }
        ui.add_space(4.0);
    }
}
