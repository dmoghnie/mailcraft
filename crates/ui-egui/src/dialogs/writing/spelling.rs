//! The Spelling window (F7, as Outlook's): the message's misspelled words one by one, the
//! subject's first, each in its sentence with the dictionary's suggestions, to change (there or
//! everywhere), leave (there or everywhere) or add to the dictionary. The changes are
//! `compose.spelling`'s. Opened by Send when spelling is checked before sending and the message
//! has misspelled words, it sends once they're dealt with, or anyway.

use egui::text::{LayoutJob, TextFormat};
use serde_json::Value;

use super::*;
use crate::rich_edit::spelling::{self, Field, Mistake, Mistakes};

/// The longest word put in a misspelled one's place (`compose.spelling` takes no longer).
const TO_MAX: usize = 100;

/// The Spelling window: the message it goes through, how far it's gone, and what's shown.
#[derive(Clone, Debug)]
pub struct SpellingForm {
    /// The message being written it's for.
    compose: u64,
    /// Where the next misspelled word is looked for from: the field and the character.
    from: (Field, usize),
    /// The misspelled words of its subject and text, worked out again as they change.
    mistakes: Mistakes,
    /// The word shown, and the dictionary's suggestions for it.
    shown: Option<(Mistake, Vec<String>)>,
    /// What it's changed to: a suggestion picked, or typed.
    to: String,
    /// Opened by Send (spelling checked before sending): Send's params, to send it with.
    send: Option<Value>,
}

impl SpellingForm {
    /// The window for message `c`, from its start; `send`: opened by Send, with its params.
    pub fn new(c: &Compose, send: Option<Value>) -> SpellingForm {
        let mut mistakes = Mistakes::default();
        mistakes.follow(&c.subject, &c.body);
        SpellingForm { compose: c.id, from: (Field::Subject, 0), mistakes, shown: None, to: String::new(), send }
    }

    /// Whether the message has misspelled words to go through.
    pub fn has_mistakes(&self) -> bool {
        self.mistakes.any()
    }

    /// The misspelled word shown (tests).
    #[cfg(test)]
    pub(crate) fn shown_word(&self) -> Option<&str> {
        self.shown.as_ref().map(|(m, _)| m.word.as_str())
    }
}

impl Dialog {
    /// The Spelling window for message `c` (F7), from its start.
    pub fn spelling(c: &Compose) -> Dialog {
        Dialog::Spelling(Box::new(SpellingForm::new(c, None)))
    }
}

/// The subject or the text of `c`.
fn text_of(c: &Compose, field: Field) -> &str {
    match field {
        Field::Subject => &c.subject,
        Field::Body => &c.body,
    }
}

pub(super) fn draw(ui: &mut Ui, f: &mut SpellingForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_M);
    title(ui, t, "Spelling");
    // The message gone (sent, discarded): nothing left to go through.
    let Some(c) = s.all_composes().find(|c| c.id == f.compose) else { return false };
    f.mistakes.follow(&c.subject, &c.body);
    let next = f.mistakes.next(&c.subject, &c.body, f.from);
    if next.as_ref() != f.shown.as_ref().map(|(m, _)| m) {
        f.shown = next.map(|m| {
            let suggestions = m.suggestions();
            f.to = suggestions.first().cloned().unwrap_or_else(|| m.word.clone());
            (m, suggestions)
        });
    }
    match f.shown.clone() {
        Some((m, suggestions)) => mistake(ui, f, c, (&m, &suggestions), t, acts),
        None => done(ui, f, c, t, acts),
    }
}

/// A misspelled word: in its sentence, what can be done about it, and the window's buttons.
fn mistake(ui: &mut Ui, f: &mut SpellingForm, c: &Compose, (m, suggestions): (&Mistake, &[String]), t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let live = !c.sending;
    if m.field == Field::Subject {
        label_over(ui, t, "Not in the dictionary, in the subject");
    } else {
        label_over(ui, t, "Not in the dictionary");
    }
    in_its_sentence(ui, t, text_of(c, m.field), m);
    ui.add_space(crate::sizes::GAP_S);
    ui.horizontal_wrapped(|ui| {
        // Left as it is here; everywhere until MailCraft closes; for good.
        if widgets::secondary_button(ui, "Ignore", t, live).clicked() {
            f.from = (m.field, m.range.end);
        }
        if widgets::secondary_button(ui, "Ignore all", t, live).clicked() {
            spelling::ignore(&m.word);
        }
        if widgets::secondary_button(ui, "Add to dictionary", t, live).clicked() {
            acts.push(Action::Run("spelling.addWord", json!({ "word": m.word })));
            f.from = (m.field, m.range.end);
        }
    });
    ui.add_space(crate::sizes::GAP_M);
    label_over(ui, t, "Suggestions");
    let mut change = false;
    if suggestions.is_empty() {
        ui.label(RichText::new(tl!("No suggestions")).color(t.dim));
    }
    for s in suggestions {
        let r = ui.add_enabled(live, egui::Button::selectable(f.to == *s, s.as_str()).min_size(vec2(ui.available_width(), 0.0)));
        if r.clicked() {
            f.to.clone_from(s);
        }
        change |= r.double_clicked();
    }
    ui.add_space(crate::sizes::GAP_S);
    let l = ui.label(RichText::new(tl!("Change to")).size(crate::sizes::BODY).color(t.text));
    let r = ui.add_enabled(live, crate::widgets::line_edit(&mut f.to).desired_width(f32::INFINITY)).labelled_by(l.id);
    change |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let to = f.to.trim().to_string();
    let can = live && !to.is_empty() && to != m.word && to.chars().count() <= TO_MAX && !to.chars().any(char::is_control);
    ui.add_space(crate::sizes::GAP_S);
    let mut all = false;
    ui.horizontal(|ui| {
        change |= widgets::primary_button(ui, "Change", t, can).clicked();
        all = widgets::secondary_button(ui, "Change all", t, can).clicked();
    });
    if can && (change || all) {
        change_word(f, c, m, &to, all, acts);
    }
    ui.add_space(crate::sizes::GAP_S);
    let Some(p) = f.send.clone() else { return close_row(ui) };
    button_row(ui, |ui| {
        let cancel = widgets::secondary(ui, "Cancel").clicked();
        if widgets::secondary_button(ui, "Send anyway", t, live).clicked() {
            acts.push(Action::SendSpelled(p));
            return false;
        }
        !cancel
    })
}

/// `m` changed to `to` (`all`: everywhere it's misspelled so), and the window on past it.
fn change_word(f: &mut SpellingForm, c: &Compose, m: &Mistake, to: &str, all: bool, acts: &mut Vec<Action>) {
    let (word_n, to_n) = (m.word.chars().count(), to.chars().count());
    let (subject, body) = if all {
        f.mistakes.places(&c.subject, &c.body, &m.word)
    } else if m.field == Field::Subject {
        (vec![m.range.start], Vec::new())
    } else {
        (Vec::new(), vec![m.range.start])
    };
    // Where it starts once those before it in its field are changed too.
    let before = if m.field == Field::Subject { &subject } else { &body }.iter().filter(|at| **at < m.range.start).count();
    let start = m.range.start.saturating_sub(before.saturating_mul(word_n)).saturating_add(before.saturating_mul(to_n));
    acts.push(Action::Run("compose.spelling", json!({ "word": m.word, "to": to, "subject": subject, "body": body })));
    f.from = (m.field, start.saturating_add(to_n));
}

/// The sentence the word is in, the word in red.
fn in_its_sentence(ui: &mut Ui, t: &Tokens, text: &str, m: &Mistake) {
    let (before, word, after) = spelling::sentence(text, m.range.clone());
    egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(crate::sizes::CONTROL_RADIUS).inner_margin(Margin::same(8)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            let plain = TextFormat::simple(theme::regular(crate::sizes::BODY), t.text);
            let marked = TextFormat {
                font_id: theme::semibold(crate::sizes::BODY),
                color: t.danger,
                underline: egui::Stroke::new(1.0, t.danger),
                ..Default::default()
            };
            let mut job = LayoutJob::default();
            job.append(&before, 0.0, plain.clone());
            job.append(&word, 0.0, marked);
            job.append(&after, 0.0, plain);
            ui.add(egui::Label::new(job).wrap());
        },
    );
}

/// No misspelled words left (or none to be found, with no dictionary): said, and sent when it
/// was opened by Send.
fn done(ui: &mut Ui, f: &SpellingForm, c: &Compose, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let said = if spelling::has_dictionary(spelling::language()) {
        tl!("There are no more misspelled words.").to_string()
    } else {
        tf!("There's no spelling dictionary for {language} on this computer.", language = crate::i18n::current().name())
    };
    ui.add(egui::Label::new(RichText::new(said).color(t.dim)).wrap());
    ui.add_space(crate::sizes::GAP_S);
    let Some(p) = f.send.clone() else { return close_row(ui) };
    let (send, cancel) = buttons(ui, t, "Send", !c.sending);
    if send {
        acts.push(Action::SendSpelled(p));
        return false;
    }
    !cancel
}
