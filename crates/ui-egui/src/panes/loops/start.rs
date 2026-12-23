//! An open loop MailCraft's AI proposes starting (`start_loop`), as a card in its chat: its goal,
//! and what approving it does, said before the click. With a first message: whom it's from and
//! to, each field on its own and resolved as it would be written ([`Audiences`]), anyone the
//! agent added to the conversation it answers, its subject and all its text, the signature added
//! under it, and when it would leave the Outbox; its button is **Queue first message**. With
//! none, nothing is sent and the loop only follows a conversation: **Track this thread**. A
//! first message that answers a conversation can be left out (**Track without sending**: the
//! draft is dropped, said before the click). Either way, one line tells what happens now from
//! what's allowed after (owner decision 1): how many follow-ups without asking and until when,
//! which the person may change first. The buttons run `loop.approveStart` with them, Decline
//! `assistant.decide`.

use std::collections::HashMap;

use egui::{Margin, RichText, Ui};
use mailcraft_engine::loops::{APPROVAL_DAYS_DEFAULT, FOLLOW_UPS_DEFAULT, FOLLOW_UPS_MOST, START_LOOP, StartAudience};
use mailcraft_engine::{Chat, RunState, Session, ToolRun};
use serde_json::{Value, json};

use super::approval::{allowance_line, allowed_said, new_people_line, signature, terms};
use super::words;
use crate::panes::assistant::run_line;
use crate::sizes::{BODY, CAPTION, GAP_S, SURFACE_RADIUS};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

/// What approving each loop proposed in the chat shown would do, as the engine works it out
/// (its first message written to see whom it would go to): looked up once for each proposal as
/// it stands, not every frame.
#[derive(Default)]
pub(crate) struct Audiences {
    /// By chat and tool call: the proposal's input it was worked out for, and what it came to
    /// (none: it couldn't be made as proposed, and approving it says why).
    known: HashMap<(String, String), (String, Option<StartAudience>)>,
}

impl Audiences {
    /// Those of chat `chat`'s proposals to start a loop, looked up where they're new or were
    /// changed; what no longer waits is let go.
    pub(crate) fn keep_up(&mut self, s: &mut Session, chat: Option<&str>) {
        let waiting: Vec<(String, String)> = chat
            .and_then(|id| s.ai.assistant.chat(id))
            .map(|c| {
                c.runs.iter().filter(|r| r.tool == START_LOOP && r.state == RunState::Proposed).map(|r| (r.call.clone(), proposed(c, r))).collect()
            })
            .unwrap_or_default();
        let Some(chat) = chat else {
            self.known.clear();
            return;
        };
        self.known.retain(|(c, call), _| c == chat && waiting.iter().any(|(w, _)| w == call));
        for (call, input) in waiting {
            let key = (chat.to_string(), call);
            if self.known.get(&key).is_some_and(|(was, _)| *was == input) {
                continue;
            }
            let audience = s.loop_start_audience(chat, &key.1);
            self.known.insert(key, (input, audience));
        }
    }

    /// What approving call `call` of chat `chat` would do, where it's known.
    pub(crate) fn of(&self, chat: &str, call: &str) -> Option<&StartAudience> {
        self.known.get(&(chat.to_string(), call.to_string())).and_then(|(_, a)| a.as_ref())
    }
}

/// What `run` of `chat` is made from once approved, as text: a script's own input, else the
/// model's call.
fn proposed(chat: &Chat, run: &ToolRun) -> String {
    if !run.input.is_null() {
        return run.input.to_string();
    }
    let call = chat.turns.iter().rev().flat_map(|t| t.turn.calls.iter()).find(|k| k.id == run.call);
    call.map(|k| k.input.to_string()).unwrap_or_default()
}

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

/// The addresses `input` gives in field `k`, as the agent wrote them.
fn listed(input: &Value, k: &str) -> Vec<String> {
    match input.get(k) {
        Some(Value::String(s)) => s.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect(),
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => Vec::new(),
    }
}

/// What approving `input` does, from the proposal alone, where the engine couldn't say: a first
/// message to whom the agent wrote, or none.
fn as_proposed(input: &Value) -> StartAudience {
    let sends = input.get("body").and_then(Value::as_str).is_some_and(|b| !b.trim().is_empty());
    StartAudience { sends, to: listed(input, "to"), cc: listed(input, "cc"), ..StartAudience::default() }
}

/// Everyone the first message goes to, or (with none) whom the loop waits on, in a line.
fn people(a: &StartAudience) -> String {
    let most = mailcraft_engine::loops::PEOPLE_MOST;
    let all: Vec<&str> = if a.sends {
        a.to.iter().chain(&a.cc).map(String::as_str).take(most).collect()
    } else {
        a.waits_on.iter().map(String::as_str).take(most).collect()
    };
    all.join(", ")
}

/// What the main button says: what approving does.
fn button(a: &StartAudience) -> &'static str {
    if a.sends { tl!("Queue first message") } else { tl!("Track this thread") }
}

/// What the main button runs.
fn approved(chat: &str, call: &str, t: Terms) -> Value {
    json!({"chat": chat, "call": call, "followUps": t.follow_ups, "days": t.days})
}

/// What Track without sending runs: the same loop, its first message dropped.
fn tracked_alone(chat: &str, call: &str, t: Terms) -> Value {
    json!({"chat": chat, "call": call, "followUps": t.follow_ups, "days": t.days, "track": true})
}

/// The card for `run`, proposed with `input` in `chat`; `audience`: what approving it would do,
/// as the engine resolved it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn card(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    audience: Option<&StartAudience>,
    chat: &Chat,
    run: &ToolRun,
    input: &Value,
    acts: &mut Vec<Action>,
) {
    let id = egui::Id::unique(("loop-start", &chat.id, &run.call));
    let mut c = ui.data(|d| d.get_temp::<Terms>(id)).unwrap_or_else(|| Terms::of(input));
    let a = audience.cloned().unwrap_or_else(|| as_proposed(input));
    ui.add_space(4.0);
    let (fill, line) = t.card();
    egui::Frame::new().fill(fill).stroke(line).corner_radius(SURFACE_RADIUS).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(tl!("Start an open loop")).font(theme::semibold(BODY)).color(t.text));
        let goal = input.get("goal").and_then(Value::as_str).unwrap_or_default();
        ui.add(egui::Label::new(RichText::new(goal).font(theme::regular(BODY)).color(t.text)).wrap());
        ui.add_space(GAP_S);
        if a.sends {
            first_message(ui, t, &a, chat, run, input);
        } else {
            // It follows a conversation already there, as its line says.
            if !run.what.is_empty() {
                ui.add(egui::Label::new(RichText::new(run_line(run)).font(theme::regular(CAPTION)).color(t.dim)).wrap());
            }
            let said = tl!("Nothing is sent now: the loop waits for a reply in this conversation");
            ui.add(egui::Label::new(RichText::new(said).font(theme::regular(CAPTION)).color(t.text)).wrap());
        }
        ui.add_space(GAP_S);
        terms(t, ui, &mut c.follow_ups, &mut c.days);
        let people = people(&a);
        if !people.is_empty() {
            ui.add(egui::Label::new(RichText::new(allowed_said(&people, c.follow_ups, c.days)).font(theme::regular(CAPTION)).color(t.text)).wrap());
        }
        let now = if a.sends { words::Now::Queue } else { words::Now::Nothing };
        allowance_line(s, t, ui, now, c.follow_ups, c.days);
        ui.add_space(GAP_S);
        if a.sends {
            let goes = words::release(s.loop_start_release(), &s.clock);
            ui.add(egui::Label::new(RichText::new(goes).font(theme::regular(CAPTION)).color(t.text)).wrap());
        }
        // The other way to start it, where its message answers a conversation: said before the
        // click, as the draft doesn't outlast it.
        let alone = a.sends && a.can_track;
        if alone {
            let said = tl!("Track without sending drops this draft: nothing is sent, and the loop waits for a reply in this conversation");
            ui.add(egui::Label::new(RichText::new(said).font(theme::regular(CAPTION)).color(t.dim)).wrap());
        }
        ui.horizontal_wrapped(|ui| {
            if widgets::primary_button(ui, button(&a), t, true).clicked() {
                acts.push(Action::Run("loop.approveStart", approved(&chat.id, &run.call, c)));
            }
            if alone && widgets::secondary_button(ui, tl!("Track without sending"), t, true).clicked() {
                acts.push(Action::Run("loop.approveStart", tracked_alone(&chat.id, &run.call, c)));
            }
            if widgets::secondary_button(ui, tl!("Decline"), t, true).clicked() {
                acts.push(Action::Run("assistant.decide", json!({"chat": chat.id, "call": run.call, "approve": false})));
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(id, c));
}

/// The first message, all of it, and whom it's from and to, each field on its own: what's
/// approved is what was read (owner decision 1). Anyone the agent added to the conversation it
/// answers is said under them.
fn first_message(ui: &mut Ui, t: &Tokens, a: &StartAudience, chat: &Chat, run: &ToolRun, input: &Value) {
    let line = |ui: &mut Ui, said: String| {
        ui.add(egui::Label::new(RichText::new(said).font(theme::regular(CAPTION)).color(t.text)).wrap());
    };
    if !a.from.is_empty() {
        line(ui, tf!("From: {name}", name = a.from));
    }
    // An answer naming no one the engine couldn't resolve goes to whom its line says.
    if a.to.is_empty() && a.cc.is_empty() {
        line(ui, run_line(run));
    }
    if !a.to.is_empty() {
        line(ui, tf!("To: {names}", names = a.to.join(", ")));
    }
    if !a.cc.is_empty() {
        line(ui, tf!("Cc: {names}", names = a.cc.join(", ")));
    }
    if !a.bcc.is_empty() {
        line(ui, tf!("Bcc: {names}", names = a.bcc.join(", ")));
    }
    new_people_line(t, ui, &a.new);
    let subject = input.get("subject").and_then(Value::as_str).unwrap_or_default();
    let body = input.get("body").and_then(Value::as_str).unwrap_or_default();
    super::approval::message(t, ui, &format!("{}-{}", chat.id, run.call), subject, body);
    signature(t, ui, &a.signature);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card starts at what the agent proposed, within bounds, and its button sends what the
    /// person chose.
    #[test]
    fn the_card_starts_at_the_proposal_and_approves_the_choice() {
        assert_eq!(Terms::of(&json!({"follow_ups": 2, "days": 10})), Terms { follow_ups: 2, days: 10 });
        assert_eq!(Terms::of(&json!({"follow_ups": 99, "days": 0})), Terms { follow_ups: FOLLOW_UPS_DEFAULT, days: APPROVAL_DAYS_DEFAULT });
        let a = as_proposed(&json!({"to": ["dana@client.example"], "cc": "lee@client.example", "body": "Hi"}));
        assert_eq!(people(&a), "dana@client.example, lee@client.example");
        let v = approved("c1", "call_0", Terms { follow_ups: 0, days: 7 });
        assert_eq!(v, json!({"chat": "c1", "call": "call_0", "followUps": 0, "days": 7}));
    }

    /// The button says what approving does: a first message is queued, or the conversation is
    /// only tracked.
    #[test]
    fn the_button_says_whether_a_message_is_queued() {
        assert_eq!(button(&as_proposed(&json!({"to": ["dana@client.example"], "body": "Hi"}))), "Queue first message");
        assert_eq!(button(&as_proposed(&json!({"reply_to": "sample:1:1:INBOX"}))), "Track this thread");
        assert_eq!(button(&as_proposed(&json!({"reply_to": "sample:1:1:INBOX", "body": "  "}))), "Track this thread", "an empty text sends nothing");
        let tracked = StartAudience { waits_on: vec!["dana@client.example".into()], ..StartAudience::default() };
        assert_eq!((button(&tracked), people(&tracked).as_str()), ("Track this thread", "dana@client.example"));
        // A first message that answers a conversation: its people are whom it goes to, whoever
        // the loop would wait on were it tracked alone; and that choice drops the draft.
        let answer = StartAudience {
            sends: true,
            to: vec!["dana@client.example".into(), "boss@client.example".into()],
            waits_on: vec!["dana@client.example".into()],
            can_track: true,
            ..StartAudience::default()
        };
        assert_eq!(people(&answer), "dana@client.example, boss@client.example");
        let v = tracked_alone("c1", "call_0", Terms { follow_ups: 2, days: 14 });
        assert_eq!(v, json!({"chat": "c1", "call": "call_0", "followUps": 2, "days": 14, "track": true}));
    }
}
