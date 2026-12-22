//! The review inbox's own controls: which items it shows (All, Automations, Chats, Agents), the
//! changes ticked to approve or decline together (only those the engine says may go with
//! others, `together.rs`), and what was approved from it lately, each undone from there.

use std::collections::BTreeSet;

use egui::{RichText, Ui};
use mailcraft_engine::{RunState, Session};
use serde_json::json;

use crate::menus::Choices as _;
use crate::theme::Tokens;
use crate::{Action, widgets};

/// The most approvals kept to undo from the review inbox.
const APPROVED_KEPT: usize = 20;

/// Which items the review inbox shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Segment {
    #[default]
    All,
    Automations,
    Chats,
    Agents,
}

impl Segment {
    fn label(self) -> &'static str {
        match self {
            Segment::All => tl!("All"),
            Segment::Automations => tl!("Automations"),
            Segment::Chats => tl!("Chats"),
            Segment::Agents => tl!("Agents"),
        }
    }
}

/// A change approved from the review inbox: its chat, its call, and what it does.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Approved {
    chat: String,
    call: String,
    what: String,
}

/// What the review inbox keeps between frames.
#[derive(Default)]
pub(crate) struct Picked {
    pub(crate) segment: Segment,
    /// The changes ticked, by chat and call.
    ticked: BTreeSet<(String, String)>,
    approved: Vec<Approved>,
    /// What came of the last set decided together, said where it was decided until it's put
    /// away or another set is decided.
    pub(crate) batch: Option<super::together::Batch>,
}

impl Picked {
    /// What's ticked, of what's shown (`shown`, by chat and call): what's gone is let go.
    pub(super) fn keep_shown(&mut self, shown: &BTreeSet<(String, String)>) {
        self.ticked.retain(|k| shown.contains(k));
    }

    /// Approved from the review inbox: kept to undo.
    pub(crate) fn approved(&mut self, chat: &str, call: &str, what: &str) {
        self.approved.retain(|a| !(a.chat == chat && a.call == call));
        self.approved.push(Approved { chat: chat.to_string(), call: call.to_string(), what: what.to_string() });
        let over = self.approved.len().saturating_sub(APPROVED_KEPT);
        self.approved.drain(..over);
    }

    /// What's ticked now, in order: the set Approve selected and Decline selected send.
    pub(crate) fn ticked(&self) -> Vec<(String, String)> {
        self.ticked.iter().cloned().collect()
    }

    /// Those of `calls` (by chat and call) Undo can still put back.
    pub(super) fn undoable_of(&self, s: &Session, calls: &[(String, String)]) -> Vec<(String, String)> {
        let lately = |chat: &str, call: &str| self.approved.iter().find(|a| a.chat == chat && a.call == call);
        calls.iter().filter(|(chat, call)| lately(chat, call).is_some_and(|a| undoable(s, a))).cloned().collect()
    }

    /// Those approved that are still made and not undone (one that failed, or was undone since,
    /// is let go).
    fn settle(&mut self, s: &Session) {
        self.approved.retain(|a| {
            let run = s.ai.assistant.chat(&a.chat).and_then(|c| c.run(&a.call));
            run.is_none_or(|r| r.state == RunState::Proposed || (r.state == RunState::Done && !r.undone))
        });
    }
}

/// The segments, when what's listed is of more than one kind (`kinds`): joined buttons where they
/// fit, else a drop-down (a long language's words).
pub(super) fn segments(ui: &mut Ui, t: &Tokens, picked: &mut Picked, kinds: &BTreeSet<Segment>) {
    if kinds.len() < 2 {
        picked.segment = Segment::All;
        return;
    }
    if picked.segment != Segment::All && !kinds.contains(&picked.segment) {
        picked.segment = Segment::All;
    }
    let shown: Vec<Segment> = std::iter::once(Segment::All).chain(kinds.iter().copied()).collect();
    let labels: Vec<&str> = shown.iter().map(|k| k.label()).collect();
    let at = shown.iter().position(|k| *k == picked.segment).unwrap_or_default();
    let font = crate::theme::regular(crate::sizes::BODY);
    let wide: f32 = labels.iter().map(|l| ui.painter().layout_no_wrap((*l).to_string(), font.clone(), t.text).size().x + 24.0).sum::<f32>() + 4.0;
    let chosen = if wide <= ui.available_width() {
        widgets::segmented(ui, t, "review-segments", &labels, at)
    } else {
        let mut chosen = at;
        let r = egui::ComboBox::from_id_salt("review-segments")
            .selected_text(labels.get(at).copied().unwrap_or_default())
            .show_choices(ui, |ui| {
                for (i, label) in labels.iter().enumerate() {
                    ui.selectable_value(&mut chosen, i, *label);
                }
            })
            .response
            .accessible_name(tl!("Show"));
        let indices: Vec<usize> = (0..labels.len()).collect();
        crate::drop_down::keys(ui, &r, &mut chosen, &indices);
        (chosen != at).then_some(chosen)
    };
    if let Some(k) = chosen.and_then(|i| shown.get(i)) {
        picked.segment = *k;
    }
    ui.add_space(crate::sizes::GAP_S);
}

/// A tick for a change that may be approved with others, named by what it does.
pub(super) fn tick(ui: &mut Ui, picked: &mut Picked, (chat, call): (&str, &str), what: &str) {
    let key = (chat.to_string(), call.to_string());
    let mut on = picked.ticked.contains(&key);
    let r = ui.add(egui::Checkbox::without_text(&mut on));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, what));
    if r.changed() {
        if on {
            picked.ticked.insert(key);
        } else {
            picked.ticked.remove(&key);
        }
    }
}

/// Approve selected (n) and Decline selected, while any change may be ticked: both send the set
/// ticked as it's shown, by chat and call (`ToDecision::Together`), never "everything".
pub(super) fn decide_ticked(ui: &mut Ui, t: &Tokens, picked: &mut Picked, acts: &mut Vec<Action>) {
    let n = picked.ticked.len();
    ui.horizontal_wrapped(|ui| {
        let approve = widgets::primary_button(ui, &tf!("Approve selected ({n})", n = n), t, n > 0).clicked();
        // Its pair's height, and quiet as it is while nothing is ticked (egui's own was shorter,
        // and in the dark Approve's quiet look stood out beside it).
        let decline = widgets::secondary_button(ui, tl!("Decline selected"), t, n > 0).clicked();
        if !(approve || decline) || n == 0 {
            return;
        }
        let items = picked.ticked();
        picked.ticked.clear();
        acts.push(Action::Decision(super::ToDecision::Together { chat: None, items, approve }));
    });
    ui.add_space(crate::sizes::GAP_S);
}

/// Whether what `a` made Undo can still put back from its chat: made, it left records to undo
/// it by, and isn't undone. A folder or rule made, or a compose opened, left none: undone from
/// here, it would be said undone and stay.
fn undoable(s: &Session, a: &Approved) -> bool {
    let Some(chat) = s.ai.assistant.chat(&a.chat) else { return false };
    let made = chat.changesets.iter().rev().flat_map(|set| set.made.iter().rev()).find(|m| m.call == a.call);
    chat.run(&a.call).is_some_and(|r| r.state == RunState::Done) && made.is_some_and(|m| !m.undone && !m.undo.is_empty())
}

/// What was approved from here lately and Undo can still put back: each with Undo, and Undo
/// all.
pub(super) fn approved_lately(ui: &mut Ui, s: &Session, t: &Tokens, picked: &mut Picked, acts: &mut Vec<Action>) {
    picked.settle(s);
    let done: Vec<&Approved> = picked.approved.iter().filter(|a| undoable(s, a)).collect();
    if done.is_empty() {
        return;
    }
    ui.add_space(crate::sizes::GAP_S);
    ui.label(RichText::new(tl!("Approved just now")).small().color(t.dim));
    let undo = |a: &Approved| Action::Run("assistant.undoMade", json!({"chat": a.chat, "call": a.call}));
    for (n, a) in done.iter().enumerate() {
        ui.push_id(("review-approved", n), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::Label::new(RichText::new(&a.what).small().color(t.text)).wrap());
                let r = ui.small_button(tl!("Undo"));
                widgets::named(ui, &r, &tf!("Undo: {change}", change = a.what), true, None);
                if r.clicked() {
                    acts.push(undo(a));
                }
            });
        });
    }
    if done.len() > 1 && ui.small_button(tl!("Undo all")).clicked() {
        acts.extend(done.iter().map(|a| undo(a)));
    }
}
