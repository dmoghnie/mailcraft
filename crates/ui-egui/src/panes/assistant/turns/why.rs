//! **Why this action?** under a proposal's card (fork issue 190), folded: each value the model
//! put in the change, and where the engine found it in the chat before it was proposed
//! (`Session::proposal_why`): typed by the person, in what they pointed at, in what a step of
//! the chat read (opened by a click where the message can be told), in memory; or found
//! nowhere: the model's own wording, or a fact with nothing behind it, said in the warning's
//! colour to be checked. It says where a value is, never that it's right. Looked up once the
//! fold is opened, and again only when the chat changed.

use std::sync::Arc;

use egui::{RichText, Ui};
use mailcraft_engine::{Chat, FieldFrom, FieldWhy, Session, ToolRun};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, sizes};

/// A proposal's values as last looked up, with how the chat stood then: when it last changed,
/// and its turns.
type Kept = (i64, usize, Arc<Vec<FieldWhy>>);

/// Proposal `call`'s values and where each is found, looked up when the chat changed.
fn values(ui: &Ui, s: &Session, chat: &Chat, call: &str) -> Arc<Vec<FieldWhy>> {
    let key = egui::Id::unique(("assistant-why-values", &chat.id, call));
    let stands = (chat.updated, chat.turns.len());
    if let Some((updated, turns, kept)) = ui.data(|d| d.get_temp::<Kept>(key))
        && (updated, turns) == stands
    {
        return kept;
    }
    let found = Arc::new(s.proposal_why(&chat.id, call));
    ui.data_mut(|d| d.insert_temp::<Kept>(key, (stands.0, stands.1, found.clone())));
    found
}

/// A field as its row names it: the words a draft's card uses where it has them, else the
/// tool's own name for it, as words.
fn field_said(field: &str) -> String {
    match field {
        "to" => tl!("To:").to_string(),
        "cc" => tl!("Cc:").to_string(),
        "subject" => tl!("Subject:").to_string(),
        other => {
            let words = other.replace('_', " ");
            let mut letters = words.chars();
            let first: String = letters.next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            format!("{first}{}:", letters.as_str())
        }
    }
}

/// Where a value is found, said; and whether it's said as a warning (nothing supports it).
fn from_said(chat: &Chat, from: &FieldFrom) -> (String, bool) {
    match from {
        // An automation's chat begins with its instructions, which the person wrote.
        FieldFrom::Typed if chat.automation.is_some() => (tl!("In the automation's instructions, or what you typed").to_string(), false),
        FieldFrom::Typed => (tl!("You typed it").to_string(), false),
        FieldFrom::Pointed { .. } => (tl!("In what you pointed at").to_string(), false),
        FieldFrom::Read { call, .. } => match call.as_deref().and_then(|c| chat.run(c)) {
            Some(run) => (tf!("From a step of this chat: {what}", what = super::run_line(run)), false),
            None => (tl!("Found in this chat").to_string(), false),
        },
        FieldFrom::Remembered => (tl!("In what MailCraft's AI remembers").to_string(), false),
        FieldFrom::Inferred => (tl!("Written by the model: not in what you typed or what this chat read").to_string(), false),
        FieldFrom::Unsupported => (tl!("No source found: not in what you typed or what this chat read. Check it").to_string(), true),
    }
}

/// What a click on a value's source opens, as a link of the chat.
fn link_of(from: &FieldFrom) -> Option<&str> {
    match from {
        FieldFrom::Pointed { link } | FieldFrom::Read { link, .. } => link.as_deref(),
        _ => None,
    }
}

/// **Why this action?**, folded, for proposal `run` of `chat`.
pub(in crate::panes::assistant) fn show(ui: &mut Ui, s: &Session, t: &Tokens, chat: &Chat, run: &ToolRun, acts: &mut Vec<Action>) {
    let header = RichText::new(tl!("Why this action?")).small().color(t.dim);
    egui::CollapsingHeader::new(header).id_salt(("assistant-why", &chat.id, &run.call)).show(ui, |ui| {
        let values = values(ui, s, chat, &run.call);
        if values.is_empty() {
            ui.label(RichText::new(tl!("This proposal holds no value to look for")).small().color(t.dim));
            return;
        }
        let about = tl!("Where each value of this proposal is found in this chat. It says where a value is, not that it's right");
        ui.add(egui::Label::new(RichText::new(about).small().color(t.dim)).wrap());
        for value in values.iter() {
            ui.add_space(sizes::GAP_S / 2.0);
            // Something the chat found has no value to show: its link opens it.
            let line = format!("{} {}", field_said(&value.field), value.value);
            ui.add(egui::Label::new(RichText::new(line.trim_end()).small().color(t.text)).wrap());
            let (said, unsupported) = from_said(chat, &value.from);
            ui.horizontal_wrapped(|ui| {
                if unsupported {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Warning, t.warn);
                }
                ui.label(RichText::new(said).small().color(if unsupported { t.warn } else { t.dim }));
                if let Some(link) = link_of(&value.from)
                    && ui.link(RichText::new(tl!("Open where it's found")).small()).clicked()
                {
                    acts.push(Action::Run("assistant.open", json!({"chat": chat.id, "link": link})));
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::field_said;

    #[test]
    fn a_field_is_named_in_words() {
        assert_eq!(field_said("to"), "To:");
        assert_eq!(field_said("reply_to"), "Reply to:");
        assert_eq!(field_said("amount"), "Amount:");
        assert_eq!(field_said(""), ":");
    }
}
