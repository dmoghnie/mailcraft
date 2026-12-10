//! Rules on any header by its name (`X-Mailer`, a service's own header): which names are header
//! names, which of a message's headers the list's entries keep for them (only those some rule
//! names, few and short, never all of them), and the values an entry kept.

use super::{Condition, Rule};
use crate::Summary;

/// The longest header name a rule may look at (RFC 5322 allows a line's worth; real ones are
/// a few dozen characters).
pub const HEADER_NAME_MAX: usize = 64;
/// The most header names rules may ask the list's entries to keep, all rules together.
pub const KEPT_HEADER_NAMES: usize = 16;
/// The most headers one entry keeps (a header a message has more than once counts each time).
pub const KEPT_HEADERS: usize = 32;
/// The most of one header's value an entry keeps, in characters.
pub const KEPT_HEADER_CHARS: usize = 256;

/// Whether `name` is a header's name (RFC 5322 §2.2: printable ASCII but the colon, no space),
/// no longer than [`HEADER_NAME_MAX`].
pub fn header_name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= HEADER_NAME_MAX && name.bytes().all(|b| (33..=126).contains(&b) && b != b':')
}

/// The header names `rules` look at, as entries keep them: lower case, each once, sorted, and
/// no more than [`KEPT_HEADER_NAMES`] (the rules here never have more: `Session` refuses them).
pub fn rule_header_names(rules: &[Rule]) -> Vec<String> {
    let mut names: Vec<String> = rules.iter().flat_map(|r| r.filter.header_names()).collect();
    names.sort();
    names.dedup();
    names.truncate(KEPT_HEADER_NAMES);
    names
}

/// `names` as the cache keeps them: header names only, lower case, each once, at most
/// [`KEPT_HEADER_NAMES`] (what's past them, or isn't a name, is left out).
pub fn kept_header_names(names: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = names.iter().map(|n| n.trim()).filter(|n| header_name_ok(n)).map(str::to_ascii_lowercase).collect();
    kept.sort();
    kept.dedup();
    kept.truncate(KEPT_HEADER_NAMES);
    kept
}

/// A header's value as an entry keeps it: on one line, its spaces collapsed, control
/// characters gone, at most [`KEPT_HEADER_CHARS`] characters.
pub fn kept_header_value(value: &str) -> String {
    value
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(KEPT_HEADER_CHARS)
        .collect()
}

impl Condition {
    /// The header names its tests look at, lower case (a name that isn't one left out).
    pub fn header_names(&self) -> Vec<String> {
        self.tests()
            .into_iter()
            .filter_map(|t| match t {
                Condition::Header { name, .. } | Condition::HeaderExists { name } => Some(name.trim()),
                _ => None,
            })
            .filter(|n| header_name_ok(n))
            .map(str::to_ascii_lowercase)
            .collect()
    }

    /// Whether a header it looks at isn't named as a header can be.
    pub(super) fn bad_header_name(&self) -> bool {
        self.tests().into_iter().any(|t| match t {
            Condition::Header { name, .. } | Condition::HeaderExists { name } => !header_name_ok(name.trim()),
            _ => false,
        })
    }
}

impl Summary {
    /// The values kept of its header `name` (any case), each time the message has it.
    pub fn header_values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        let name = name.trim();
        self.headers.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// Whether its header `name` (any case) was read ([`Summary::headers_read`]): what
    /// [`Summary::header_values`] gives is then all it has, none when it hasn't one.
    pub fn header_read(&self, name: &str) -> bool {
        let name = name.trim();
        self.headers_read.split(' ').any(|n| !n.is_empty() && n.eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::organize::{RuleAction, TextOp};

    fn header(name: &str, value: &str, op: TextOp) -> Condition {
        Condition::Header { name: name.into(), value: value.into(), op }
    }

    fn rule(filter: Condition) -> Rule {
        Rule { name: "R".into(), enabled: true, account: None, filter, actions: vec![RuleAction::Flag], stop: false, sent: false }
    }

    /// A header name is printable ASCII without a colon or a space, and not too long.
    #[test]
    fn header_names_are_checked() {
        for ok in ["X-Mailer", "x-spam-flag", "List-Unsubscribe-Post", "X_Odd!Name~"] {
            assert!(header_name_ok(ok), "{ok}");
        }
        let long = "X".repeat(HEADER_NAME_MAX + 1);
        for bad in ["", "X Mailer", "X-Mailer:", "Zoë", "X-\tTab", "X-\r\nInjected", long.as_str()] {
            assert!(!header_name_ok(bad), "{bad:?}");
        }
    }

    /// The names rules look at, each once and in lower case; a name that isn't one isn't kept,
    /// and a rule looking at one is refused.
    #[test]
    fn the_names_rules_look_at() {
        let rules = [
            rule(Condition::all(vec![header("X-Mailer", "Acme", TextOp::Contains), Condition::HeaderExists { name: "X-Spam".into() }])),
            rule(Condition::Not { of: Box::new(header("x-mailer", "Other", TextOp::Is)) }),
            rule(Condition::Bulk),
        ];
        assert_eq!(rule_header_names(&rules), vec!["x-mailer".to_string(), "x-spam".to_string()]);
        let bad = Condition::HeaderExists { name: "X Spam:".into() };
        assert!(bad.header_names().is_empty());
        assert_eq!(bad.past_limits(), Some("a header name it looks at isn't one"));
        let many: Vec<String> = (0..KEPT_HEADER_NAMES + 5).map(|i| format!("X-{i}")).chain(["bad name".into(), "X-1".into()]).collect();
        let kept = kept_header_names(&many);
        assert_eq!(kept.len(), KEPT_HEADER_NAMES);
        assert!(kept.iter().all(|n| header_name_ok(n) && *n == n.to_ascii_lowercase()));
    }

    /// A header test matches the values kept, any case, each time the message has it; one it
    /// doesn't have, or wasn't kept, doesn't match; exists is whether there's any.
    #[test]
    fn header_tests_match_what_was_kept() {
        let m = Summary {
            headers: vec![("x-mailer".into(), "Acme Mailer 4.2".into()), ("x-tag".into(), "one".into()), ("x-tag".into(), "two".into())],
            headers_read: "x-mailer x-tag x-other x-spam".into(),
            ..Default::default()
        };
        assert!(header("X-Mailer", "acme", TextOp::Contains).matches(&m));
        assert!(header("X-MAILER", "acme mailer 4.2", TextOp::Is).matches(&m));
        assert!(!header("X-Mailer", "acme", TextOp::Is).matches(&m));
        assert!(header("X-Tag", "two", TextOp::Is).matches(&m), "each time it's there");
        assert!(!header("X-Other", "acme", TextOp::Contains).matches(&m));
        assert!(!header("X-Mailer", " ", TextOp::Contains).matches(&m), "nothing to look for");
        assert!(Condition::HeaderExists { name: "x-tag".into() }.matches(&m));
        assert!(!Condition::HeaderExists { name: "X-Spam".into() }.matches(&m));
        assert!(!Condition::HeaderExists { name: "X Tag".into() }.matches(&m), "not a name: never matches");
        assert_eq!(header("X-Mailer", "", TextOp::Contains).refused(), Some("a text it looks for is empty"));
    }

    /// A header not read for a message (its entry listed before a rule named it, or without
    /// headers) is neither there nor missing: a test on it, or its opposite, never matches, and
    /// all and any of it decide only when the rest does. One read and missing is missing.
    #[test]
    fn a_header_not_read_matches_neither_way() {
        let not = |c: Condition| Condition::Not { of: Box::new(c) };
        let suppress = || Condition::HeaderExists { name: "X-Auto-Response-Suppress".into() };
        let unread = Summary { subject: "Hi".into(), ..Default::default() };
        assert!(!suppress().matches(&unread));
        assert!(!not(suppress()).matches(&unread), "not known missing");
        assert!(!not(header("X-Mailer", "acme", TextOp::Contains)).matches(&unread));
        let subject = || Condition::Subject { value: "hi".into(), op: TextOp::Is };
        assert!(Condition::Any { of: vec![not(suppress()), subject()] }.matches(&unread), "any: the rest decides");
        assert!(!Condition::all(vec![not(suppress()), subject()]).matches(&unread), "all: it decides");
        assert!(!Condition::all(vec![suppress(), subject()]).matches(&unread));
        assert!(not(Condition::all(vec![suppress(), not(subject())])).matches(&unread), "false whatever it is");
        let read = Summary { headers_read: "x-auto-response-suppress x-mailer".into(), ..unread.clone() };
        assert!(not(suppress()).matches(&read), "read, and missing");
        assert!(not(header("X-Mailer", "acme", TextOp::Contains)).matches(&read));
        let has = Summary { headers: vec![("x-mailer".into(), "Acme".into())], ..unread };
        assert!(header("X-Mailer", "acme", TextOp::Contains).matches(&has), "a value kept is there, read or not");
        assert!(!not(header("X-Mailer", "acme", TextOp::Contains)).matches(&has));
    }

    /// A value is kept on one line, without control characters, and capped.
    #[test]
    fn values_are_kept_short_and_on_one_line() {
        assert_eq!(kept_header_value("  Acme\r\n\tMailer\u{0}  4.2 "), "Acme Mailer 4.2");
        assert_eq!(kept_header_value(&"é".repeat(KEPT_HEADER_CHARS * 2)).chars().count(), KEPT_HEADER_CHARS);
    }
}
