//! A script's characters read into its words and marks, each with its line and column: what a
//! string or a comment holds is passed over, but for what's wrong in a string itself (an escape
//! Rhai refuses, a line that ends in it, a string between single quotes).

use super::habits::{Habit, Spotted};

/// The most places found: a script of nothing but habits needn't list them all.
pub(super) const FOUND_MOST: usize = 200;
/// The most said of what's written at a place, in characters.
pub(super) const TEXT_MOST: usize = 24;

/// What a token is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Word,
    Number,
    /// A string, a character or a comment's place is not kept: only that a value was there.
    Text,
    Mark,
}

/// A word or a mark of the script, and where it is.
#[derive(Clone, Debug)]
pub(super) struct Token {
    pub(super) kind: Kind,
    pub(super) text: String,
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) at: usize,
}

impl Token {
    pub(super) fn is(&self, mark: &str) -> bool {
        self.kind == Kind::Mark && self.text == mark
    }

    pub(super) fn word(&self, word: &str) -> bool {
        self.kind == Kind::Word && self.text == word
    }
}

/// The marks of more than one character, the longest first.
const MARKS: [&str; 30] = [
    "===", "!==", "..=", "<<=", ">>=", "**=", "=>", "==", "!=", "<=", ">=", "?.", "??", "?[", "::", "->", "++", "--", "#{", "..", "&&", "||", "+=",
    "-=", "*=", "/=", "%=", "<<", ">>", "**",
];

/// A script's characters read in turn, with the line and column of each.
struct Reader {
    chars: Vec<char>,
    at: usize,
    line: usize,
    column: usize,
    found: Vec<Spotted>,
}

impl Reader {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at.saturating_add(ahead)).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.at = self.at.saturating_add(1);
        if c == '\n' {
            self.line = self.line.saturating_add(1);
            self.column = 1;
        } else {
            self.column = self.column.saturating_add(1);
        }
        Some(c)
    }

    /// A habit found at `place`, taking `len` characters there; `text` is what's said of it.
    fn find(&mut self, habit: Habit, (line, column, at): (usize, usize, usize), (text, len): (&str, usize), fix: Option<String>) {
        if self.found.len() < FOUND_MOST {
            self.found.push(Spotted { line, column, habit, text: text.chars().take(TEXT_MOST).collect(), at, len, fix });
        }
    }

    /// A `"string"` opened at `opened`, read past its end: each escape Rhai refuses, and a line
    /// that ends in it (said once, where it opened; it's read on to its other quote, as text
    /// meant to span lines).
    fn string(&mut self, opened: (usize, usize, usize)) {
        let mut broken = false;
        while let Some(c) = self.next() {
            match c {
                // Doubled, it's a quote in the string.
                '"' if self.peek(0) == Some('"') => {
                    self.next();
                }
                '"' => return,
                '\\' => {
                    let place = (self.line, self.column.saturating_sub(1), self.at.saturating_sub(1));
                    match self.next() {
                        Some('\\' | '"' | 'n' | 'r' | 't' | 'x' | 'u' | 'U' | '\n') | None => {}
                        // The backslash blanked, what follows it is a character of the string.
                        Some(other) => self.find(Habit::Escape, place, (&format!("\\{other}"), 1), Some(" ".into())),
                    }
                }
                '\n' if !broken => {
                    broken = true;
                    self.find(Habit::LineInString, opened, ("\"", 1), None);
                }
                _ => {}
            }
        }
    }

    /// A string in backticks, read past its end: every character as it is.
    fn backticks(&mut self) {
        while let Some(c) = self.next() {
            if c == '`' {
                if self.peek(0) != Some('`') {
                    return;
                }
                self.next();
            }
        }
    }

    /// A raw string (`#"…"#`, with as many `#` after as before), read past its end.
    fn raw(&mut self, hashes: usize) {
        while let Some(c) = self.next() {
            if c == '"' && (0..hashes).all(|n| self.peek(n) == Some('#')) {
                for _ in 0..hashes {
                    self.next();
                }
                return;
            }
        }
    }

    /// What's between single quotes, read past its end: one character, or a string written as
    /// JavaScript and Python write one.
    fn character(&mut self, place: (usize, usize, usize)) {
        let mut inside = String::new();
        let mut escaped = false;
        while let Some(c) = self.peek(0) {
            if c == '\n' {
                break;
            }
            self.next();
            if c == '\'' && !escaped {
                let chars = inside.chars().count();
                let long = chars > 1 && !inside.starts_with('\\');
                // Quoted the other way, it's a string: as long, where it holds no quote of its own.
                let fix = (long && !inside.contains(['"', '\\'])).then(|| format!("\"{inside}\""));
                if long {
                    self.find(Habit::Quotes, place, (&format!("'{inside}'"), chars.saturating_add(2)), fix);
                }
                return;
            }
            escaped = c == '\\' && !escaped;
            inside.push(c);
        }
    }

    /// A comment from `//` to its line's end, or between `/*` and `*/` (one in another too).
    fn comment(&mut self, block: bool) {
        let mut depth = 1usize;
        while let Some(c) = self.peek(0) {
            if !block && c == '\n' {
                return;
            }
            self.next();
            if block && c == '*' && self.peek(0) == Some('/') {
                self.next();
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return;
                }
            } else if block && c == '/' && self.peek(0) == Some('*') {
                self.next();
                depth = depth.saturating_add(1);
            }
        }
    }

    /// The script's words and marks, in order; what a string or a comment holds is passed over.
    fn tokens(&mut self) -> Vec<Token> {
        let mut out = Vec::new();
        while let Some(c) = self.peek(0) {
            if c.is_whitespace() {
                self.next();
                continue;
            }
            let (line, column, at) = (self.line, self.column, self.at);
            let token = |kind: Kind, text: String| Token { kind, text, line, column, at };
            if c == '/' && matches!(self.peek(1), Some('/' | '*')) {
                let block = self.peek(1) == Some('*');
                self.next();
                self.next();
                self.comment(block);
            } else if c == '"' {
                self.next();
                self.string((line, column, at));
                out.push(token(Kind::Text, String::new()));
            } else if c == '`' {
                self.next();
                self.backticks();
                out.push(token(Kind::Text, String::new()));
            } else if c == '\'' {
                self.next();
                self.character((line, column, at));
                out.push(token(Kind::Text, String::new()));
            } else if c == '#' && self.raw_opens().is_some() {
                let hashes = self.raw_opens().unwrap_or(1);
                for _ in 0..=hashes {
                    self.next();
                }
                self.raw(hashes);
                out.push(token(Kind::Text, String::new()));
            } else if c == '#' && self.peek(1) != Some('{') {
                // A comment as Python writes one: the rest of its line is its words, not code.
                // The line after it grows by a character, which moves no code.
                self.find(Habit::HashComment, (line, column, at), ("#", 1), Some("//".into()));
                self.comment(false);
            } else if c.is_alphabetic() || c == '_' {
                let mut word = String::new();
                while let Some(c) = self.peek(0).filter(|c| c.is_alphanumeric() || *c == '_') {
                    word.push(c);
                    self.next();
                }
                out.push(token(Kind::Word, word));
            } else if c.is_ascii_digit() {
                let mut number = String::new();
                // A number's own point, never a range's two.
                while let Some(c) = self.peek(0).filter(|c| c.is_alphanumeric() || *c == '_' || (*c == '.' && self.peek(1) != Some('.'))) {
                    // 1.len(): a method, not a fraction.
                    if c == '.' && !self.peek(1).is_some_and(|d| d.is_ascii_digit()) {
                        break;
                    }
                    number.push(c);
                    self.next();
                }
                out.push(token(Kind::Number, number));
            } else {
                let rest: String = (0..3).filter_map(|n| self.peek(n)).collect();
                let mark = MARKS.iter().find(|m| rest.starts_with(**m)).map_or_else(|| c.to_string(), |m| (*m).to_string());
                for _ in mark.chars() {
                    self.next();
                }
                out.push(token(Kind::Mark, mark));
            }
        }
        out
    }

    /// How many `#` open a raw string here (`#"`, `##"`…), if one does.
    fn raw_opens(&self) -> Option<usize> {
        let hashes = (0..8).take_while(|n| self.peek(*n) == Some('#')).count();
        (hashes > 0 && self.peek(hashes) == Some('"')).then_some(hashes)
    }
}

/// `source` as its words and marks, in order, and what was found wrong in its strings.
pub(super) fn read(source: &str) -> (Vec<Token>, Vec<Spotted>) {
    let mut reader = Reader { chars: source.chars().collect(), at: 0, line: 1, column: 1, found: Vec::new() };
    let tokens = reader.tokens();
    (tokens, reader.found)
}
