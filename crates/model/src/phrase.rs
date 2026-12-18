//! What MailCraft says in its own words, kept apart from what it says it of: a template in
//! English ("Move {which} to {place}") and the values filled in, each a piece of data shown as it
//! is (a subject, an address, a folder's name) or another phrase. The engine's English text, for
//! the model, the CLI and outside agents, is [`Phrase::text`]; the window says the same in its
//! language, the template translated by its English and each phrase in it too, the data never.
//!
//! A template is always written in the code ([`phrase!`](crate::phrase!) takes a literal), so the
//! window's tests can find every one and check each catalog has it.

use serde::{Deserialize, Serialize};

/// The most phrases one may hold, one inside another: one read back from a file is hostile.
pub const PHRASE_DEPTH_MOST: usize = 8;

/// A template and its values.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Phrase {
    /// What tells it apart from the same English said elsewhere ("3 messages" inside a line,
    /// not on its own), for a catalog to translate each as it reads there; none for most.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub context: String,
    /// English, with `{name}` where each value goes.
    pub template: String,
    /// The values, by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<(String, Part)>,
}

/// A value in a phrase.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    /// Data, shown as it is in every language: a subject, an address, a name.
    Text(String),
    /// A count, written as the language writes numbers.
    Number(u64),
    /// A folder's name as MailCraft names it ("Archive", "Deleted Items"), or as the person
    /// named it: the window translates its own names alone.
    Folder(String),
    /// A category's name: one of those MailCraft starts with is translated, any other shown as
    /// it's named.
    Category(String),
    /// A date or time as `dates` writes it, its day and month names translated.
    Date(String),
    /// A loop's reason in MailCraft's words (`loops::reasons`), translated by its template.
    Reason(String),
    /// A command's label, as the ribbon says it.
    Command(String),
    /// Words of MailCraft's own, themselves a phrase.
    Phrase(Phrase),
}

impl Part {
    /// The value in English.
    fn text_at(&self, depth: usize) -> String {
        match self {
            Part::Text(s) | Part::Folder(s) | Part::Category(s) | Part::Date(s) | Part::Reason(s) | Part::Command(s) => s.clone(),
            Part::Number(n) => n.to_string(),
            Part::Phrase(p) => p.text_at(depth.saturating_add(1)),
        }
    }
}

impl From<String> for Part {
    fn from(s: String) -> Self {
        Part::Text(s)
    }
}

impl From<&String> for Part {
    fn from(s: &String) -> Self {
        Part::Text(s.clone())
    }
}

impl From<&str> for Part {
    fn from(s: &str) -> Self {
        Part::Text(s.to_string())
    }
}

impl From<Phrase> for Part {
    fn from(p: Phrase) -> Self {
        Part::Phrase(p)
    }
}

impl From<usize> for Part {
    fn from(n: usize) -> Self {
        Part::Number(u64::try_from(n).unwrap_or(u64::MAX))
    }
}

impl From<u64> for Part {
    fn from(n: u64) -> Self {
        Part::Number(n)
    }
}

impl From<u32> for Part {
    fn from(n: u32) -> Self {
        Part::Number(u64::from(n))
    }
}

impl From<i64> for Part {
    fn from(n: i64) -> Self {
        u64::try_from(n).map_or_else(|_| Part::Text(n.to_string()), Part::Number)
    }
}

impl Phrase {
    /// `template` with `args`: use [`phrase!`](crate::phrase!), which takes the template as a
    /// literal, so that every template can be found in the code.
    #[doc(hidden)]
    pub fn new(context: &'static str, template: &'static str, args: Vec<(&'static str, Part)>) -> Phrase {
        Phrase { context: context.to_string(), template: template.to_string(), args: args.into_iter().map(|(k, v)| (k.to_string(), v)).collect() }
    }

    /// Text that isn't MailCraft's words (a tool's name, what a server said, a line from before
    /// lines were phrases), shown as it is in every language.
    pub fn plain(text: impl Into<String>) -> Phrase {
        Phrase { context: String::new(), template: "{text}".into(), args: vec![("text".into(), Part::Text(text.into()))] }
    }

    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        self.template.is_empty() || self.text().is_empty()
    }

    /// It in English.
    pub fn text(&self) -> String {
        self.text_at(0)
    }

    fn text_at(&self, depth: usize) -> String {
        if depth > PHRASE_DEPTH_MOST {
            return String::new();
        }
        fill(&self.template, |name| self.args.iter().find(|(k, _)| k == name).map(|(_, v)| v.text_at(depth)))
    }

    /// It where it holds words of MailCraft's own, for the window to translate; none where it's
    /// only data ([`Phrase::plain`]), which says its English as it is.
    pub fn worded(self) -> Option<Phrase> {
        Some(self).filter(|p| p.says_words(0))
    }

    fn says_words(&self, depth: usize) -> bool {
        depth <= PHRASE_DEPTH_MOST
            && (Phrase::is_worded(&self.template)
                || self.args.iter().any(|(_, v)| matches!(v, Part::Phrase(p) if p.says_words(depth.saturating_add(1)))))
    }

    /// Whether its template is MailCraft's words, for a catalog to translate: anything but
    /// spaces outside its `{name}` placeholders (a colon, quotation marks: each language writes
    /// its own).
    pub fn is_worded(template: &str) -> bool {
        fill(template, |_| Some(String::new())).chars().any(|c| !c.is_whitespace())
    }
}

impl From<&Phrase> for Phrase {
    fn from(p: &Phrase) -> Self {
        p.clone()
    }
}

impl std::fmt::Display for Phrase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

/// `template` with each `{name}` filled in by `value`, in one pass (a value is never read as a
/// template); one `value` has none for, and an unclosed brace, kept as they are.
pub fn fill(template: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((name, tail)) = after.split_once('}') else {
            out.push('{');
            out.push_str(after);
            return out;
        };
        match value(name) {
            Some(v) => out.push_str(&v),
            None => {
                out.push('{');
                out.push_str(name);
                out.push('}');
            }
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// A [`Phrase`]: `phrase!("Move {which} to {place}", which = w, place = Part::Folder(f))`, each
/// value anything a [`Part`] is made from (text is data; a phrase, words of MailCraft's own).
/// `phrase!(in "which", "{n} messages", n = 3)` gives it a context.
#[macro_export]
macro_rules! phrase {
    (in $context:literal, $template:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::phrase::Phrase::new($context, $template, vec![$((stringify!($name), $crate::phrase::Part::from($value))),*])
    };
    ($template:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::phrase::Phrase::new("", $template, vec![$((stringify!($name), $crate::phrase::Part::from($value))),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phrase_says_its_english_with_its_values() {
        let which = phrase!("{n} messages", n = 3usize);
        let p = phrase!("Move {which} to {place}", which = which, place = Part::Folder("Archive".into()));
        assert_eq!(p.text(), "Move 3 messages to Archive");
        // A value is never read as a template.
        assert_eq!(phrase!("Read {subject}", subject = "{which} {x").text(), "Read {which} {x");
        assert_eq!(Phrase::plain("move_messages").text(), "move_messages");
        assert!(!Phrase::is_worded("{text} {x}") && Phrase::is_worded("“{subject}”") && Phrase::is_worded("{a}: {b}"));
        assert_eq!(phrase!(in "which", "{n} messages", n = 2usize).context, "which");
        assert_eq!(Phrase::plain("x").worded(), None);
        assert!(phrase!("{call}: {args}", call = phrase!("Run a script"), args = "{}").worded().is_some());
    }

    #[test]
    fn a_phrase_kept_reads_back_and_a_deep_one_stops() {
        let p = phrase!("Delete {which}", which = phrase!("“{subject}”", subject = "Invoice"));
        let kept = serde_json::to_string(&p).unwrap_or_default();
        assert_eq!(serde_json::from_str::<Phrase>(&kept).ok(), Some(p));
        let mut deep = phrase!("end");
        for _ in 0..40 {
            deep = phrase!("a {x}", x = deep);
        }
        assert!(deep.text().len() < 40, "{}", deep.text());
        // An old or damaged one reads as nothing rather than failing.
        assert_eq!(serde_json::from_str::<Phrase>("{}").ok(), Some(Phrase::default()));
    }
}
