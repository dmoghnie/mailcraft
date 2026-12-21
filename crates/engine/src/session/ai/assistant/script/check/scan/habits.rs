//! The habits of JavaScript, Python and Rust that Rhai refuses, or takes otherwise than their
//! writer meant: what each is, and what to write instead.

/// A habit from another language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::session::ai::assistant::script::check) enum Habit {
    Null,
    Ternary,
    Arrow,
    NamedArgument,
    Type,
    Escape,
    LineInString,
    Quotes,
    Function,
    Var,
    Logic,
    Bool,
    ElseIf,
    StrictEquals,
    Increment,
    HashComment,
    MapLiteral,
    CFor,
    Path,
    /// `.length`, and `.len` without its `()`: they compile, and fail as they run.
    Length,
    Len,
    /// `?.` and `??`: they compile, and guard less than in JavaScript.
    Guard,
}

impl Habit {
    /// What to write instead.
    pub(in crate::session::ai::assistant::script::check) fn hint(self) -> &'static str {
        match self {
            Habit::Null => "Rhai has no null: nothing is (), tested with x == (). parse_json gives () for a JSON null.",
            Habit::Ternary => "Rhai has no ?: operator: if is an expression, let x = if c { a } else { b };",
            Habit::Arrow => "A function is |x| x + 1 or |a, b| { … }, never =>: list.map(|m| m.id). (=> is only for a switch's cases.)",
            Habit::NamedArgument => "Rhai has no named arguments: a tool takes ONE map, find_messages(#{query: \"x\", limit: 5}).",
            Habit::Type => "Rhai has no type annotations: let x = 1; fn f(a, b) { … }",
            Habit::Escape => {
                "In a \"string\" only \\\\ \\\" \\n \\r \\t \\xHH and \\uHHHH are escapes: write \\\\ for a backslash, or use a `backtick string`, which takes every character as it is."
            }
            Habit::LineInString => {
                "A \"string\" ends on the line it began: write \\n for a line break, or use a `backtick string`, which may span lines."
            }
            Habit::Quotes => "'x' is one character: a string is \"double quoted\" or `in backticks`.",
            Habit::Function => "A function is fn name(a, b) { … }, declared at the top level; a closure is |a, b| { … }.",
            Habit::Var => "A variable is declared with let (const for one that never changes).",
            Habit::Logic => "Rhai writes && for and, || for or, ! for not.",
            Habit::Bool => "true and false are lower-case.",
            Habit::ElseIf => "Rhai writes else if.",
            Habit::StrictEquals => "Rhai compares with == and !=.",
            Habit::Increment => "Rhai has no ++ or --: x += 1;",
            Habit::HashComment => "A comment starts with //, or sits between /* and */.",
            Habit::MapLiteral => "A map is written #{key: value}, with the # before the brace.",
            Habit::CFor => "A loop is for x in list { … } or for i in 0..n { … }; while c { … } for the rest.",
            Habit::Path => "Rhai has no :: paths, generics or modules here: call functions by their names.",
            Habit::Length => "Rhai counts with .len(): list.len(), text.len(), map.len().",
            Habit::Len => "Write .len() with its (): on a map, .len reads a field named len.",
            Habit::Guard => {
                "?. and ?? guard only a value that is (): a field a map hasn't got is still an error. Test it first: if \"name\" in m { m.name } else { \"\" }"
            }
        }
    }

    /// Whether a script with it still compiles: said as worth a look, not as an error.
    pub(in crate::session::ai::assistant::script::check) fn compiles(self) -> bool {
        matches!(self, Habit::Length | Habit::Len | Habit::Guard)
    }
}

/// A place a habit was found: its line and column, from 1 (in characters), and what's there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::session::ai::assistant::script::check) struct Spotted {
    pub(in crate::session::ai::assistant::script::check) line: usize,
    pub(in crate::session::ai::assistant::script::check) column: usize,
    pub(in crate::session::ai::assistant::script::check) habit: Habit,
    /// What's written there, as it is.
    pub(in crate::session::ai::assistant::script::check) text: String,
    /// Where it is in the script's characters, how many it takes there, and what compiles in
    /// their place.
    pub(in crate::session::ai::assistant::script::check) at: usize,
    pub(in crate::session::ai::assistant::script::check) len: usize,
    pub(in crate::session::ai::assistant::script::check) fix: Option<String>,
}
