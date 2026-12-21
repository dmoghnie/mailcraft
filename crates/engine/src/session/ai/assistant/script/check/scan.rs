//! A script read as its words and marks, without running or compiling it, for the habits of
//! JavaScript, Python and Rust that Rhai refuses ([`Habit`]): each place one is found, by line
//! and column. Rhai's compiler stops at its first error; this goes through the whole script, so
//! every `null` and every wrong escape is said at once. It's a reading by its marks, not a
//! parse: what it finds is said only of a script that doesn't compile, or as something worth a
//! look ([`Habit::compiles`]).

mod habits;
mod read;

pub(super) use self::habits::{Habit, Spotted};
use self::read::{FOUND_MOST, Kind, TEXT_MOST, Token, read};

/// What's open around a place in the script.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    /// A call's arguments, or (`declared`) a function's own parameters.
    Call {
        declared: bool,
    },
    Paren,
    Bracket,
    Block,
    Switch,
    Map,
}

/// The words after which a `(` opens no call.
const NOT_CALLED: [&str; 12] = ["if", "while", "for", "switch", "in", "return", "catch", "else", "let", "const", "throw", "do"];

/// As long as `was`, in characters: `with`, then blanks.
fn padded(with: &str, was: &str) -> Option<String> {
    let room = was.chars().count().checked_sub(with.chars().count())?;
    Some(format!("{with}{}", " ".repeat(room)))
}

/// A word that's a habit wherever it stands as a name: the habit, and what as long compiles.
fn word_habit(word: &str) -> Option<(Habit, Option<String>)> {
    Some(match word {
        "null" | "None" | "nil" | "undefined" | "NULL" | "Nil" => (Habit::Null, padded("()", word)),
        "True" => (Habit::Bool, Some("true".into())),
        "False" => (Habit::Bool, Some("false".into())),
        "and" => (Habit::Logic, padded("&&", word)),
        "or" => (Habit::Logic, Some("||".into())),
        "not" => (Habit::Logic, padded("!", word)),
        "elif" | "elsif" | "elseif" => (Habit::ElseIf, None),
        _ => return None,
    })
}

/// The script's tokens gone through in order, with what's open around each.
struct Walk<'a> {
    tokens: &'a [Token],
    open: Vec<Open>,
    /// How much was open where `switch` stood: its own block is the next opened there.
    switch_at: Option<usize>,
    found: Vec<Spotted>,
}

impl Walk<'_> {
    fn at(&self, i: usize) -> Option<&Token> {
        self.tokens.get(i)
    }

    fn before(&self, i: usize) -> Option<&Token> {
        i.checked_sub(1).and_then(|j| self.at(j))
    }

    fn after(&self, i: usize) -> Option<&Token> {
        self.at(i.saturating_add(1))
    }

    fn find(&mut self, habit: Habit, i: usize, fix: Option<String>) {
        let Some(t) = self.tokens.get(i) else { return };
        let (len, text) = (t.text.chars().count(), t.text.chars().take(TEXT_MOST).collect());
        self.found.push(Spotted { line: t.line, column: t.column, habit, text, at: t.at, len, fix });
    }

    /// The word at `i`, where it's a field's name (`m.null`) or a map's key (`#{not: 1}`): no
    /// habit, but for a count asked as JavaScript asks it.
    fn name(&mut self, i: usize, word: &str) {
        if !self.before(i).is_some_and(|b| b.is(".")) {
            return;
        }
        match word {
            "length" => self.find(Habit::Length, i, None),
            "len" if !self.after(i).is_some_and(|a| a.is("(")) => self.find(Habit::Len, i, None),
            _ => {}
        }
    }

    /// The word at `i`.
    fn word(&mut self, i: usize, word: &str) {
        let top = self.open.last().copied();
        let (before, after) = (self.before(i), self.after(i));
        let follows = |w: &str| before.is_some_and(|b| b.word(w));
        let next = |mark: &str| after.is_some_and(|a| a.is(mark));
        let between_values = before.is_some_and(|b| b.kind != Kind::Mark || b.is(")") || b.is("]"));
        let starts_value = after.is_some_and(|a| a.kind != Kind::Mark || a.is("(") || a.is("!") || a.is("-") || a.is("["));
        let argument = matches!(top, Some(Open::Call { .. })) && before.is_some_and(|b| b.is("(") || b.is(","));
        let declares = after.is_some_and(|a| a.kind == Kind::Word || a.is("("));
        match word {
            "switch" => self.switch_at = Some(self.open.len()),
            "function" if declares => self.find(Habit::Function, i, padded("fn", word)),
            "def" | "lambda" | "func" if declares => self.find(Habit::Function, i, None),
            "var" if after.is_some_and(|a| a.kind == Kind::Word) => self.find(Habit::Var, i, Some("let".into())),
            "and" | "or" if !between_values => {}
            "not" if !starts_value => {}
            // let x: int
            _ if next(":") && (follows("let") || follows("const")) => self.find(Habit::Type, i.saturating_add(1), None),
            // f(key: value), and fn f(a: int)
            _ if argument && next(":") => {
                let declared = top == Some(Open::Call { declared: true });
                self.find(if declared { Habit::Type } else { Habit::NamedArgument }, i, None);
            }
            // f(key=value)
            _ if argument && top == Some(Open::Call { declared: false }) && next("=") => self.find(Habit::NamedArgument, i, None),
            _ => {
                if let Some((habit, fix)) = word_habit(word) {
                    self.find(habit, i, fix);
                }
            }
        }
    }

    /// A `(` at `i`: a call's, a function's own, or neither.
    fn paren(&mut self, i: usize) {
        let before = self.before(i);
        let called = before.is_some_and(|b| b.kind == Kind::Word && !NOT_CALLED.contains(&b.text.as_str()));
        let declared = called && i.checked_sub(2).and_then(|j| self.at(j)).is_some_and(|w| w.word("fn"));
        // for (let i = 0; …): a loop as C writes it. for (x, i) in list is Rhai's own.
        let c_for = before.is_some_and(|b| b.word("for"))
            && (self.after(i).is_some_and(|a| ["let", "var", "int", "const"].contains(&a.text.as_str()))
                || self.at(i.saturating_add(2)).is_some_and(|a| a.is("=")));
        if c_for {
            self.find(Habit::CFor, i, None);
        }
        self.open.push(if called { Open::Call { declared } } else { Open::Paren });
    }

    /// A `{` at `i`: a switch's cases, or a block; or a map as JavaScript and Python write one
    /// (`{key: value}`, `{"key": value}`).
    fn brace(&mut self, i: usize) {
        let switch = self.switch_at == Some(self.open.len());
        if switch {
            self.switch_at = None;
        }
        let keyed = self.after(i).is_some_and(|a| a.kind != Kind::Mark) && self.at(i.saturating_add(2)).is_some_and(|a| a.is(":"));
        if keyed && !switch {
            self.find(Habit::MapLiteral, i, None);
        }
        self.open.push(if switch { Open::Switch } else { Open::Block });
    }

    /// The mark at `i`.
    fn mark(&mut self, i: usize, mark: &str) {
        let after_value = self.before(i).is_some_and(|b| b.kind == Kind::Word || b.is(")") || b.is("]"));
        match mark {
            "(" => self.paren(i),
            "{" => self.brace(i),
            "[" | "?[" => self.open.push(Open::Bracket),
            "#{" => self.open.push(Open::Map),
            ")" | "]" | "}" => {
                self.open.pop();
            }
            "?" => self.find(Habit::Ternary, i, None),
            "?." | "??" => self.find(Habit::Guard, i, None),
            "=>" if self.open.last() != Some(&Open::Switch) => self.find(Habit::Arrow, i, None),
            "===" => self.find(Habit::StrictEquals, i, Some("== ".into())),
            "!==" => self.find(Habit::StrictEquals, i, Some("!= ".into())),
            "++" | "--" if after_value => self.find(Habit::Increment, i, None),
            "->" if self.before(i).is_some_and(|b| b.is(")")) => self.find(Habit::Type, i, None),
            "::" => self.find(Habit::Path, i, None),
            _ => {}
        }
    }

    /// Whether the word at `i` is a field's name or a map's key.
    fn named(&self, i: usize) -> bool {
        let field = self.before(i).is_some_and(|b| b.is(".") || b.is("?."));
        field || (self.open.last() == Some(&Open::Map) && self.after(i).is_some_and(|a| a.is(":")))
    }
}

/// Every habit found in `source`, in the order they're written.
pub(super) fn scan(source: &str) -> Vec<Spotted> {
    let (tokens, in_strings) = read(source);
    let mut walk = Walk { tokens: &tokens, open: Vec::new(), switch_at: None, found: in_strings };
    for (i, t) in tokens.iter().enumerate() {
        if walk.found.len() >= FOUND_MOST {
            break;
        }
        match t.kind {
            Kind::Word if walk.named(i) => walk.name(i, &t.text),
            Kind::Word => walk.word(i, &t.text),
            Kind::Mark => walk.mark(i, &t.text),
            Kind::Number | Kind::Text => {}
        }
    }
    let mut found = walk.found;
    found.sort_by_key(|f| (f.line, f.column));
    found
}

/// `source` with each habit in `found` that has one replaced by what compiles in its place, as
/// long as it was (a `#` comment's line alone grows, by one character): the compiler, run on
/// it, stops at the first error past them, at the place it has in `source`.
pub(super) fn mended(source: &str, found: &[&Spotted]) -> String {
    let mut chars: Vec<String> = source.chars().map(String::from).collect();
    for f in found {
        let Some(fix) = &f.fix else { continue };
        for (n, slot) in chars.iter_mut().skip(f.at).take(f.len.max(1)).enumerate() {
            *slot = if n == 0 { fix.clone() } else { String::new() };
        }
    }
    chars.concat()
}
