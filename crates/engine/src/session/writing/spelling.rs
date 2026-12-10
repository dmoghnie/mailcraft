//! A misspelled word changed in the message being written (the Spelling window's Change and
//! Change all): another put in its place at each place given, in the subject or the text, the
//! text's look kept. Which words are misspelled is the window's to find: the spelling checker
//! is the interface's (`craft-proof`), not the engine's.

use super::*;

/// The most places one change takes, in each of the subject and the text.
pub const CHANGE_PLACES_MAX: usize = 1_000;
/// The longest word changed: as long as a line the interface's spelling checker reads (20,000
/// characters), so every word it marks can be changed. Capped as a command's input; the cost
/// stays the text's, the places given being apart by the word's length.
const CHANGED_WORD_MAX: usize = 20_000;
/// The longest word put in its place.
const CHANGED_TO_MAX: usize = 100;

/// Where a character of the changed text comes from: one kept from the text, or one put in for
/// the word at a place (which gives it its look).
#[derive(Clone, Copy)]
enum Source {
    Kept(usize),
    Put(usize),
}

impl Compose {
    /// Put `to` in the place of `word` at each character of the subject and the text given
    /// (where the word starts). Every place is checked first: where the word isn't, nothing
    /// changes, and the error says so. How many places were changed.
    pub fn change_words(&mut self, word: &str, to: &str, subject: &[usize], body: &[usize]) -> Result<usize, String> {
        let word: Vec<char> = word.chars().collect();
        if word.is_empty() || word.len() > CHANGED_WORD_MAX || word.iter().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(format!("`word` is one word, at most {CHANGED_WORD_MAX} characters"));
        }
        if to.is_empty() || to.chars().count() > CHANGED_TO_MAX || to.chars().any(char::is_control) {
            return Err(format!("`to` is a word or two, at most {CHANGED_TO_MAX} characters"));
        }
        let (subject, body) = (places(subject, word.len())?, places(body, word.len())?);
        if subject.is_empty() && body.is_empty() {
            return Err("give the places to change, in `subject` or `body`".into());
        }
        let new_subject = changed(&self.subject, &word, to, &subject)?;
        let new_body = changed(&self.body, &word, to, &body)?;
        if let Some((text, _)) = new_subject {
            self.subject = text;
        }
        if let Some((new_body, sources)) = new_body {
            self.styles.fit(&self.body);
            let mut looks = Vec::with_capacity(sources.len());
            for s in sources {
                looks.push(match s {
                    Source::Kept(i) => self.styles.chars.get(i).copied().unwrap_or(0),
                    // The word's own look, as its first character has it (never a picture's).
                    Source::Put(at) => {
                        let look = self.styles.style(at).for_typing();
                        self.styles.intern(look)
                    }
                });
            }
            self.body = new_body;
            self.styles.chars = looks;
            self.styles.fit(&self.body);
        }
        Ok(subject.len() + body.len())
    }
}

/// The places given, in order and once each: at most [`CHANGE_PLACES_MAX`], none inside
/// another's word (`len` characters long).
fn places(at: &[usize], len: usize) -> Result<Vec<usize>, String> {
    if at.len() > CHANGE_PLACES_MAX {
        return Err(format!("at most {CHANGE_PLACES_MAX} places are changed at once"));
    }
    let mut at = at.to_vec();
    at.sort_unstable();
    at.dedup();
    if at.windows(2).any(|w| w.get(1).copied().unwrap_or(0).saturating_sub(w.first().copied().unwrap_or(0)) < len) {
        return Err("the places given overlap".into());
    }
    Ok(at)
}

/// `text` with `to` in the place of `word` at each of `at` (characters, in order, apart), and
/// where each of its characters comes from (`None`: no places, nothing changed); an error when
/// the word isn't at one of them.
fn changed(text: &str, word: &[char], to: &str, at: &[usize]) -> Result<Option<(String, Vec<Source>)>, String> {
    if at.is_empty() {
        return Ok(None);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut sources = Vec::with_capacity(chars.len());
    let mut from = 0;
    for &a in at {
        let end = a.saturating_add(word.len());
        if chars.get(a..end) != Some(word) {
            return Err(format!("the word isn't at character {a} any more"));
        }
        for (i, c) in chars.iter().enumerate().take(a).skip(from) {
            out.push(*c);
            sources.push(Source::Kept(i));
        }
        for c in to.chars() {
            out.push(c);
            sources.push(Source::Put(a));
        }
        from = end;
    }
    for (i, c) in chars.iter().enumerate().skip(from) {
        out.push(*c);
        sources.push(Source::Kept(i));
    }
    Ok(Some((out, sources)))
}
