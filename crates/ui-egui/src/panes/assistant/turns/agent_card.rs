//! The card of an agent MailCraft's AI proposes in a chat (issue #236, design 6.5): its name,
//! what it's for, when it would run and the model it would ask, whose mail it would read and
//! that nothing is granted yet, and its instructions, folded. **Approve** makes it as the card
//! says, with nothing granted; **Review first** opens the agent's editor filled in with it,
//! where the person may change it and grant what they choose before saving. There is no
//! "Always allow this": making an agent is never done unasked.

use egui::{Margin, RichText, Ui};
use mailcraft_engine::{AgentProposal, Chat, ReviewItem, RunState, Session, ToolRun};
use serde_json::json;

use crate::dialogs::AgentForm;
use crate::theme::Tokens;
use crate::widgets::ButtonKind;
use crate::{Action, Dialog, icons, sizes, widgets};

/// How much of why it couldn't be made is said, in characters.
const WHY_MOST: usize = 200;

/// What the card is called: the agent it would make.
pub(in crate::panes::assistant) fn title(p: &AgentProposal) -> String {
    tf!("Create the agent “{name}”", name = p.name)
}

/// The model the agent would ask (the chat model, until the person picks another), and where
/// that runs: nothing where no model is set up.
fn model_said(s: &Session) -> Option<String> {
    let model = s.assistant_model(&Chat::default()).ok()?;
    Some(format!("{} · {}", model.name, super::super::agents::model_where_said(&model)))
}

/// The card of agent `p`, proposed by `run` of chat `chat` (`item`: as the review inbox lists
/// it). It says why it's asked and, folded, who is behind it, as any change's card does.
pub(super) fn card(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    chat: &Chat,
    (run, item): (&ToolRun, Option<&ReviewItem>),
    p: &AgentProposal,
    acts: &mut Vec<Action>,
) {
    let (color, state) = match run.state {
        RunState::Done => (t.ok, tl!("Done")),
        RunState::Declined => (t.faint, tl!("Declined")),
        RunState::Failed => (t.warn, tl!("Couldn't be done")),
        // In the text's colour: the accent is the card's main button's alone.
        _ => (t.text, tl!("Needs your approval")),
    };
    ui.add_space(sizes::GAP_S / 2.0);
    let (fill, line) = t.card();
    let frame = egui::Frame::new().fill(fill).stroke(line).corner_radius(6).inner_margin(Margin::symmetric(8, 6));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, super::tool_icon(&run.tool), color);
            ui.label(RichText::new(title(p)).small().strong().color(t.text));
            ui.label(RichText::new(state).small().color(color));
        });
        let quiet = |ui: &mut Ui, text: &str| {
            ui.add(egui::Label::new(RichText::new(text).small().color(t.dim)).wrap());
        };
        if !p.about.is_empty() {
            quiet(ui, &p.about);
        }
        // When it would run, and the model it would ask.
        let runs = p.schedule.as_ref().and_then(|(job, cron)| crate::dialogs::proposed_runs_said(s, job, cron));
        let how: Vec<String> = runs.into_iter().chain(model_said(s)).collect();
        if !how.is_empty() {
            quiet(ui, &how.join(" · "));
        }
        let names: Vec<String> = p.accounts.iter().map(|id| super::super::agents::account_said(s, id)).collect();
        let reads = if names.is_empty() { tl!("Reads no mail").to_string() } else { tf!("Reads: {accounts}", accounts = names.join(", ")) };
        quiet(ui, &format!("{reads} · {}", tl!("No grants yet")));
        egui::CollapsingHeader::new(RichText::new(tl!("Instructions")).small().color(t.dim))
            .id_salt(("assistant-agent-instructions", &chat.id, &run.call))
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&p.instructions).small().color(t.dim)).wrap().selectable(true));
            });
        if run.state == RunState::Failed && !run.result.is_empty() {
            ui.add(egui::Label::new(RichText::new(widgets::shorten(&run.result, WHY_MOST)).small().color(t.faint)).wrap());
        }
        super::always::why_asked(ui, t, run, item, acts);
        super::behind(ui, s, t, chat, run, item);
        if run.state != RunState::Proposed {
            return;
        }
        ui.add_space(sizes::GAP_S / 2.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::pane_button(ui, ButtonKind::Primary, tl!("Approve"), t, true).clicked() {
                acts.push(Action::Run("assistant.decide", json!({"chat": chat.id, "call": run.call, "approve": true})));
            }
            if widgets::pane_button(ui, ButtonKind::Secondary, tl!("Decline"), t, true).clicked() {
                acts.push(Action::Run("assistant.decide", json!({"chat": chat.id, "call": run.call, "approve": false})));
            }
            if ui.button(tl!("Review first")).clicked() {
                acts.push(Action::Dialog(Dialog::Agent(Box::new(AgentForm::proposed(p, &chat.id, &run.call)))));
            }
        });
    });
}
