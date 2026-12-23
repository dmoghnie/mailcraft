//! What changed in a draft the model wrote again (fork issue 190): asked to change a draft, the
//! model proposes the message anew, and its card says what's different from the one before,
//! under the message, unfolded. Who it's to, who is copied and its subject say what they
//! were; its text is marked word by word, what was added underlined and what was removed struck
//! through (never by colour alone). The draft before is the last one written earlier in the
//! chat that is the same message: it answers the same one, or has its subject or the people it's
//! to. Nothing is shown for a first draft, or one written again unchanged.

use egui::text::{LayoutJob, TextFormat};
use egui::{RichText, Stroke, Ui};
use mailcraft_engine::{Chat, RunState, ToolRun};
use serde_json::Value;

use crate::theme::Tokens;

/// The most words of each text compared word by word: past it, the card only says it changed.
const WORDS_MOST: usize = 400;

/// A stretch of a text compared with the one before: a word with the space after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Piece<'a> {
    Same(&'a str),
    Added(&'a str),
    Removed(&'a str),
}

/// Text `after` compared with `before`, word by word: the longest run of words they share, in
/// order, kept, the rest of `before` removed and the rest of `after` added. None where either
/// has more than [`WORDS_MOST`] words.
pub(super) fn compared<'a>(before: &'a str, after: &'a str) -> Option<Vec<Piece<'a>>> {
    let a: Vec<&str> = before.split_inclusive(char::is_whitespace).collect();
    let b: Vec<&str> = after.split_inclusive(char::is_whitespace).collect();
    if a.len() > WORDS_MOST || b.len() > WORDS_MOST {
        return None;
    }
    // The same word whatever space follows it: a line broken elsewhere isn't a change.
    let same = |x: &str, y: &str| x.trim_end() == y.trim_end();
    let width = b.len().saturating_add(1);
    let at = |i: usize, j: usize| i.saturating_mul(width).saturating_add(j);
    // `longest[at(i, j)]`: how many words `a` from `i` on and `b` from `j` on share, in order.
    let mut longest = vec![0u16; a.len().saturating_add(1).saturating_mul(width)];
    for (i, x) in a.iter().enumerate().rev() {
        for (j, y) in b.iter().enumerate().rev() {
            let shared = |i: usize, j: usize| longest.get(at(i, j)).copied().unwrap_or(0);
            let n = if same(x, y) {
                shared(i.saturating_add(1), j.saturating_add(1)).saturating_add(1)
            } else {
                shared(i.saturating_add(1), j).max(shared(i, j.saturating_add(1)))
            };
            if let Some(cell) = longest.get_mut(at(i, j)) {
                *cell = n;
            }
        }
    }
    let shared = |i: usize, j: usize| longest.get(at(i, j)).copied().unwrap_or(0);
    let (mut i, mut j) = (0usize, 0usize);
    let mut pieces = Vec::with_capacity(a.len().saturating_add(b.len()));
    loop {
        match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) if same(x, y) => {
                pieces.push(Piece::Same(y));
                (i, j) = (i.saturating_add(1), j.saturating_add(1));
            }
            // What was removed is said before what took its place.
            (Some(x), Some(_)) if shared(i.saturating_add(1), j) >= shared(i, j.saturating_add(1)) => {
                pieces.push(Piece::Removed(x));
                i = i.saturating_add(1);
            }
            (Some(x), None) => {
                pieces.push(Piece::Removed(x));
                i = i.saturating_add(1);
            }
            (_, Some(y)) => {
                pieces.push(Piece::Added(y));
                j = j.saturating_add(1);
            }
            (None, None) => break,
        }
    }
    Some(pieces)
}

/// A text field of a draft's input, trimmed; empty when it has none.
fn field(input: &Value, key: &str) -> String {
    input.get(key).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string()
}

/// The draft `run` (written with `input`) writes again: the last message written earlier in
/// the chat that is the same one (it answers the same message, or has its subject or who it's
/// to), as it was written. One put off, never shown, isn't it.
pub(super) fn before<'a>(chat: &'a Chat, run: &ToolRun, input: &Value) -> Option<&'a Value> {
    let same = |earlier: &Value| {
        ["reply_to", "subject", "to"].iter().any(|key| {
            let now = field(input, key);
            !now.is_empty() && now == field(earlier, key)
        })
    };
    let earlier = chat.runs.iter().take_while(|r| r.call != run.call).filter(|r| r.tool == super::super::trail::WRITE && r.state != RunState::PutOff);
    earlier.filter_map(|r| chat.proposed_input(&r.call)).filter(|v| same(v)).last()
}

/// `pieces` as one text, wrapped at `width`: what was added underlined in the colour things
/// done have, what was removed struck through and faint.
fn marked(ui: &Ui, t: &Tokens, pieces: &[Piece<'_>], width: f32) -> LayoutJob {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    for piece in pieces {
        let (text, format) = match piece {
            Piece::Same(text) => (text, TextFormat { font_id: font.clone(), color: t.text, ..Default::default() }),
            Piece::Added(text) => (text, TextFormat { font_id: font.clone(), color: t.ok, underline: Stroke::new(1.0, t.ok), ..Default::default() }),
            Piece::Removed(text) => {
                (text, TextFormat { font_id: font.clone(), color: t.faint, strikethrough: Stroke::new(1.0, t.faint), ..Default::default() })
            }
        };
        job.append(text, 0.0, format);
    }
    job
}

/// What changed from the draft before, under the draft `run` wrote with `input`: nothing for
/// a first draft, or one written again as it was.
pub(super) fn show(ui: &mut Ui, t: &Tokens, chat: &Chat, run: &ToolRun, input: &Value) {
    let Some(earlier) = before(chat, run, input) else { return };
    let labels = [("to", tl!("To:")), ("cc", tl!("Cc:")), ("subject", tl!("Subject:"))];
    let fields: Vec<(&str, String)> = labels
        .into_iter()
        .filter_map(|(key, label)| {
            let was = field(earlier, key);
            (was != field(input, key)).then_some((label, was))
        })
        .collect();
    let (was, now) = (field(earlier, "body"), field(input, "body"));
    let text = (was != now).then(|| compared(&was, &now));
    if fields.is_empty() && text.is_none() {
        return;
    }
    ui.add_space(4.0);
    let header = RichText::new(tl!("What changed from the draft before")).small().color(t.dim);
    egui::CollapsingHeader::new(header).id_salt(("assistant-draft-changed", &chat.id, &run.call)).default_open(true).show(ui, |ui| {
        for (label, was) in &fields {
            let line = if was.is_empty() {
                tf!("{field} was empty", field = *label)
            } else {
                tf!("{field} was {before}", field = *label, before = was.as_str())
            };
            ui.add(egui::Label::new(RichText::new(line).small().color(t.dim)).wrap());
        }
        match &text {
            Some(Some(pieces)) => {
                let job = marked(ui, t, pieces, ui.available_width());
                ui.label(job);
                ui.label(RichText::new(tl!("Added text is underlined, removed text is struck through")).small().color(t.faint));
            }
            Some(None) => {
                ui.label(RichText::new(tl!("The text changed: it's too long to mark word by word")).small().color(t.dim));
            }
            None => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Piece, compared};

    fn said(pieces: &[Piece<'_>]) -> String {
        pieces
            .iter()
            .map(|p| match p {
                Piece::Same(w) => w.trim_end().to_string(),
                Piece::Added(w) => format!("+{}", w.trim_end()),
                Piece::Removed(w) => format!("-{}", w.trim_end()),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn a_text_written_again_is_marked_word_by_word() {
        let pieces = compared("Thursday at 2 works for me.", "Friday at 3 works for me, Ada.").unwrap();
        assert_eq!(said(&pieces), "-Thursday +Friday at -2 +3 works for -me. +me, +Ada.");
        // The same words on other lines: nothing changed.
        let same = compared("One two\nthree", "One two three").unwrap();
        assert!(same.iter().all(|p| matches!(p, Piece::Same(_))), "{same:?}");
        // All new, all gone, and nothing at all.
        assert_eq!(said(&compared("", "Hello there").unwrap()), "+Hello +there");
        assert_eq!(said(&compared("Hello there", "").unwrap()), "-Hello -there");
        assert!(compared("", "").unwrap().is_empty());
    }

    #[test]
    fn a_very_long_text_is_not_marked() {
        let long = "word ".repeat(super::WORDS_MOST + 1);
        assert!(compared(&long, "word").is_none());
        assert!(compared("word", &long).is_none());
        assert!(compared(&"word ".repeat(super::WORDS_MOST), "word").is_some());
    }
}
