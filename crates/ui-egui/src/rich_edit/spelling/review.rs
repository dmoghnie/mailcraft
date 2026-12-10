//! What the Spelling window (F7) goes through: the message's misspelled words in order, the
//! subject's first and then the text's, each with the sentence it's in. They're found as the
//! words underlined as you type are (none in a quoted line or a quoted original's header), even
//! with that turned off. Not in text the editor keeps unseen under what it draws over it (an HTML
//! signature, a pasted table): the person can't see it, and a change there turns the signature
//! or the table back into its text. Nor in the original under a reply or forward: the other
//! person's words and names, as they wrote them.

use std::ops::Range;

use mailcraft_engine::Compose;

use super::{Marks, SUGGESTIONS, language};

/// The most characters of a word's sentence shown on either side of it.
const SENTENCE_SIDE: usize = 80;

/// Where a misspelled word is: the subject or the message's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Field {
    Subject,
    Body,
}

/// A misspelled word: where it is (its characters) and as it's written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mistake {
    pub(crate) field: Field,
    pub(crate) range: Range<usize>,
    pub(crate) word: String,
}

impl Mistake {
    /// The dictionary's suggestions for it.
    pub(crate) fn suggestions(&self) -> Vec<String> {
        craft_proof::suggest_in(&self.word, SUGGESTIONS, language())
    }
}

/// The misspelled words of a message's subject and text, kept from one look to the next (a
/// change checks only the lines it changed).
#[derive(Clone, Debug, Default)]
pub(crate) struct Mistakes {
    subject: Marks,
    body: Marks,
    /// The characters of the text left out ([`unseen`]).
    unseen: Vec<Range<usize>>,
}

impl Mistakes {
    /// Worked out again for message `c`'s subject and text as they are now.
    pub(crate) fn follow(&mut self, c: &Compose) {
        self.subject.check(&c.subject, None);
        self.body.check(&c.body, None);
        self.unseen = unseen(c);
    }

    /// The misspelled words of `field`, by character: the text's, but those left out.
    fn of(&self, field: Field) -> impl Iterator<Item = &Range<usize>> {
        let (marks, unseen) = match field {
            Field::Subject => (&self.subject, &[][..]),
            Field::Body => (&self.body, &self.unseen[..]),
        };
        marks.marks.iter().filter(move |r| !unseen.iter().any(|u| r.start < u.end && u.start < r.end))
    }

    /// Whether there are any.
    pub(crate) fn any(&self) -> bool {
        self.of(Field::Subject).next().is_some() || self.of(Field::Body).next().is_some()
    }

    /// The first misspelled word at or after character `from.1` of field `from.0`, the subject
    /// coming before the text.
    pub(crate) fn next(&self, subject: &str, body: &str, from: (Field, usize)) -> Option<Mistake> {
        [(Field::Subject, subject), (Field::Body, body)].into_iter().filter(|(field, _)| *field >= from.0).find_map(|(field, text)| {
            let at = if field == from.0 { from.1 } else { 0 };
            let range = self.of(field).find(|r| r.start >= at)?.clone();
            Some(Mistake { field, word: chars(text, range.clone()), range })
        })
    }

    /// Where `word` is misspelled, as it's written there (Change all): the characters it starts
    /// at in the subject and in the text.
    pub(crate) fn places(&self, subject: &str, body: &str, word: &str) -> (Vec<usize>, Vec<usize>) {
        let of = |field: Field, text: &str| -> Vec<usize> {
            self.of(field).filter(|r| r.len() == word.chars().count() && chars(text, (*r).clone()) == word).map(|r| r.start).collect()
        };
        (of(Field::Subject, subject), of(Field::Body, body))
    }
}

/// The characters of `c`'s text the Spelling window leaves out: what the editor keeps unseen
/// under an HTML signature or a pasted table it draws in its place
/// (`reading/signature_card.rs`, `reading/compose/tables.rs`), as the person can't see a word
/// there, and once that text is changed the signature or table is its plain text again; and the
/// original under a reply or forward, to its end (its header's names, and what the other person
/// wrote, which a plain-text original has in the text unquoted).
fn unseen(c: &Compose) -> Vec<Range<usize>> {
    let original = c.original_at().map(|at| at..c.body.chars().count());
    c.table_places().into_iter().map(|(_, r)| r).chain(c.signature_place()).chain(original).collect()
}

/// The characters of `text` in `range`.
fn chars(text: &str, range: Range<usize>) -> String {
    text.chars().skip(range.start).take(range.end.saturating_sub(range.start)).collect()
}

/// The sentence the word at `range` of `text` is in, in three parts: what's before it, the word,
/// and what's after, as far as the sentence's ends (a full stop, a question or exclamation mark,
/// a line's end), at most [`SENTENCE_SIDE`] characters each side (`…` where it's cut).
pub(crate) fn sentence(text: &str, range: Range<usize>) -> (String, String, String) {
    let all: Vec<char> = text.chars().collect();
    if range.start > range.end || range.end > all.len() {
        return (String::new(), String::new(), String::new());
    }
    let (start, end) = (range.start, range.end);
    let ends = |c: &char| matches!(c, '.' | '!' | '?' | '\n');
    let before_at = all.get(..start).unwrap_or_default().iter().rposition(ends).map_or(0, |i| i + 1);
    let after_at = all.get(end..).unwrap_or_default().iter().position(ends).map_or(all.len(), |i| end + i + 1);
    let mut before: String = all.get(before_at.max(start.saturating_sub(SENTENCE_SIDE))..start).unwrap_or_default().iter().collect();
    if start.saturating_sub(before_at) > SENTENCE_SIDE {
        before.insert(0, '…');
    }
    let mut after: String = all.get(end..after_at.min(end.saturating_add(SENTENCE_SIDE))).unwrap_or_default().iter().collect();
    if after_at.saturating_sub(end) > SENTENCE_SIDE {
        after.push('…');
    }
    let word = all.get(start..end).unwrap_or_default().iter().collect();
    (before.trim_start().to_string(), word, after.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn english() {
        crate::i18n::set_current(crate::i18n::Lang::EN);
        super::super::follow(true, &BTreeSet::new());
    }

    /// A message being written with this subject and text.
    fn writing(subject: &str, body: &str) -> Compose {
        Compose { subject: subject.into(), body: body.into(), ..Default::default() }
    }

    #[test]
    fn the_misspelled_words_are_gone_through_in_order() {
        english();
        let (subject, body) = ("Abuot the plan", "See you tomorow.\n> I wrot this\nWe recieve it tomorow.");
        let mut m = Mistakes::default();
        m.follow(&writing(subject, body));
        assert!(m.any());
        let mut seen = Vec::new();
        let mut from = (Field::Subject, 0);
        while let Some(w) = m.next(subject, body, from) {
            from = (w.field, w.range.end);
            seen.push((w.field, w.word));
        }
        assert_eq!(
            seen,
            [
                (Field::Subject, "Abuot".to_string()),
                (Field::Body, "tomorow".into()),
                (Field::Body, "recieve".into()),
                (Field::Body, "tomorow".into())
            ],
            "the quoted line left alone"
        );
        // Change all: each place it's misspelled, as it's written.
        assert_eq!(m.places(subject, body, "tomorow"), (vec![], vec![8, 45]));
        assert_eq!(m.places(subject, body, "Abuot"), (vec![0], vec![]));
        let w = m.next(subject, body, (Field::Body, 0)).expect("a word");
        assert!(w.suggestions().iter().any(|s| s == "tomorrow"), "{:?}", w.suggestions());

        // Checked when asked, even with spelling as you type turned off.
        super::super::follow(false, &BTreeSet::new());
        let mut off = Mistakes::default();
        off.follow(&writing(subject, body));
        assert!(off.any());
        super::super::follow(true, &BTreeSet::new());

        let mut none = Mistakes::default();
        none.follow(&writing("Plans", "See you tomorrow."));
        assert!(!none.any() && none.next("Plans", "See you tomorrow.", (Field::Subject, 0)).is_none());
    }

    #[test]
    fn a_word_is_shown_in_its_sentence() {
        let text = "Hello there. See you tomorow at noon! Bye";
        assert_eq!(sentence(text, 21..28), ("See you ".into(), "tomorow".into(), " at noon!".into()));
        assert_eq!(sentence("tomorow", 0..7), (String::new(), "tomorow".into(), String::new()));
        // A line is a sentence's end too.
        assert_eq!(sentence("Hi\nwrld here\nnext", 3..7), (String::new(), "wrld".into(), " here".into()));
        // A long one is cut.
        let long = format!("{} wrod {}", "a".repeat(200), "b".repeat(200));
        let (before, word, after) = sentence(&long, 201..205);
        assert_eq!(word, "wrod");
        assert!(before.starts_with('…') && before.chars().count() <= SENTENCE_SIDE + 1, "{before}");
        assert!(after.ends_with('…') && after.chars().count() <= SENTENCE_SIDE + 1, "{after}");
        // Out of the text: nothing, no panic.
        assert_eq!(sentence("abc", 10..20), (String::new(), String::new(), String::new()));
    }
}
