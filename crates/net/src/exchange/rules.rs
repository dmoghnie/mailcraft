//! What an Exchange mailbox's rules say, however they're sent (EWS's `UpdateInboxRules`,
//! Graph's `messageRules`; gap 26): their conditions and exceptions as tests of a message's
//! fields, as MailCraft's own rules say them, and what a rule changed here does, as the
//! server's predicates and actions. Each transport reads and writes its own form; what they
//! share (which tests a rule can have, how they combine) is here.

use mailcraft_model::FolderRole;
use mailcraft_model::organize::{ADDRESS_MAX, Condition, FORWARD_MAX, Importance, Rule, RuleAction, ServerExtras, TextOp};

use crate::{NetError, Result};

pub mod graph;

/// The most texts one of a rule's predicates is read with: one holding more is kept as it is.
pub(crate) const TEXTS_MAX: usize = 200;
/// The longest text of a predicate read: one holding a longer one is kept as it is.
pub(crate) const TEXT_MAX: usize = 1000;

/// What a server rule can't do, said so.
pub(crate) fn cant(what: &str) -> NetError {
    NetError::No(format!("a rule on the server can't {what}"))
}

/// Why a rule isn't saved when a change to it would change what MailCraft doesn't show of it.
pub(crate) const KEPT_IN_THE_WAY: &str =
    "this rule has a part of that kind that MailCraft doesn't show: it can't be changed here without changing that part, so change it in Outlook";

/// What a text test looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    /// Any recipient.
    To,
    From,
    Subject,
    /// The message's text (MailCraft's [`Condition::Preview`]: the server looks at all of it).
    Body,
}

impl Field {
    fn test(self, value: String) -> Condition {
        let op = TextOp::Contains;
        match self {
            Field::To => Condition::To { value, op },
            Field::From => Condition::From { value, op },
            Field::Subject => Condition::Subject { value, op },
            Field::Body => Condition::Preview { value, op },
        }
    }
}

/// One of a rule's predicates as MailCraft reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pred {
    /// Any of these texts in the field.
    Texts(Field, Vec<String>),
    Attachments,
    Importance(Importance),
    /// At least `min` and at most `max` kilobytes.
    Size {
        min: Option<u32>,
        max: Option<u32>,
    },
}

/// What a predicate looks at: a rule has each once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    Text(Field),
    Attachments,
    Importance,
    Size,
}

impl Pred {
    pub(crate) fn slot(&self) -> Slot {
        match self {
            Pred::Texts(f, _) => Slot::Text(*f),
            Pred::Attachments => Slot::Attachments,
            Pred::Importance(_) => Slot::Importance,
            Pred::Size { .. } => Slot::Size,
        }
    }

    /// Its tests, as MailCraft's conditions.
    fn tests(&self) -> Vec<Condition> {
        match self {
            Pred::Texts(f, texts) => texts.iter().map(|t| f.test(t.clone())).collect(),
            Pred::Attachments => vec![Condition::HasAttachment],
            Pred::Importance(value) => vec![Condition::Importance { value: *value }],
            Pred::Size { min, max } => min.map(|kb| Condition::Larger { kb }).into_iter().chain(max.map(|kb| Condition::Smaller { kb })).collect(),
        }
    }

    /// Whether it can be an exception as MailCraft says them (any of them excepts a message):
    /// not a size between two, which is both at once.
    pub(crate) fn exceptable(&self) -> bool {
        !matches!(self, Pred::Size { min: Some(_), max: Some(_) })
    }
}

/// A predicate's texts, as the server gave them: each trimmed, none empty, none too long, not
/// too many. `None` when it's to be kept as it is.
pub(crate) fn texts_read(texts: Vec<String>) -> Option<Vec<String>> {
    let texts: Vec<String> = texts.into_iter().map(|t| t.trim().to_string()).collect();
    let fine = !texts.is_empty() && texts.len() <= TEXTS_MAX && texts.iter().all(|t| !t.is_empty() && t.chars().count() <= TEXT_MAX);
    fine.then_some(texts)
}

/// A rule's predicates as MailCraft's conditions: all of them to match, each any of its texts;
/// a rule whose one predicate holds several texts is any of them (as issue #214 read rules made
/// in Outlook from several people).
pub(crate) fn filter_of(preds: &[Pred]) -> Condition {
    let items: Vec<Condition> = preds
        .iter()
        .flat_map(|p| {
            let tests = p.tests();
            match p {
                Pred::Texts(..) if tests.len() > 1 => vec![Condition::Any { of: tests }],
                _ => tests,
            }
        })
        .collect();
    match items.as_slice() {
        [Condition::Any { of }] => Condition::Any { of: of.clone() },
        _ => Condition::all(items),
    }
}

/// A rule's exceptions as MailCraft says them: tests, any of which excepts a message.
pub(crate) fn except_of(preds: &[Pred]) -> Vec<Condition> {
    preds.iter().flat_map(Pred::tests).collect()
}

/// A field's text test: its field and text, for one comparing by what it contains.
fn text_test(c: &Condition) -> Result<Option<(Field, &str)>> {
    let (field, value, op) = match c {
        Condition::To { value, op } => (Field::To, value, op),
        Condition::From { value, op } => (Field::From, value, op),
        Condition::Subject { value, op } => (Field::Subject, value, op),
        Condition::Preview { value, op } => (Field::Body, value, op),
        _ => return Ok(None),
    };
    if *op != TextOp::Contains {
        return Err(cant("tell whether a text is, starts with or ends with a word"));
    }
    let value = value.trim();
    if value.is_empty() || value.chars().count() > TEXT_MAX {
        return Err(NetError::No("a condition's text is empty or too long".into()));
    }
    Ok(Some((field, value)))
}

/// One test as a predicate; what a server rule can't look at is refused.
fn single(c: &Condition) -> Result<Pred> {
    if let Some((field, text)) = text_test(c)? {
        return Ok(Pred::Texts(field, vec![text.to_string()]));
    }
    Ok(match c {
        Condition::HasAttachment => Pred::Attachments,
        Condition::Importance { value } => Pred::Importance(*value),
        Condition::Larger { kb } => Pred::Size { min: Some(*kb), max: None },
        Condition::Smaller { kb } => Pred::Size { min: None, max: Some(*kb) },
        Condition::AnyText { .. } => return Err(cant("look at the sender, recipients and subject together")),
        Condition::Bulk => return Err(cant("tell list mail")),
        Condition::ListId { .. } => return Err(cant("tell a mailing list by its List-Id")),
        Condition::Feed { .. } => return Err(cant("tell a news feed's items")),
        Condition::Header { .. } | Condition::HeaderExists { .. } => return Err(cant("look at one header by its name")),
        Condition::Asks { .. } => return Err(cant("ask MailCraft's AI about a message")),
        Condition::Not { .. } => return Err(cant("match mail that isn't as a condition says")),
        Condition::Every => return Err(cant("run on every message")),
        _ => return Err(cant("nest conditions")),
    })
}

/// Any of `of` as one predicate: texts of one field (or one test alone).
fn any_texts(of: &[Condition]) -> Result<Pred> {
    if let [one] = of {
        return single(one);
    }
    let mut field = None;
    let mut texts = Vec::new();
    for c in of {
        let Some((f, text)) = text_test(c)? else { return Err(cant("match any one of conditions of different kinds")) };
        if *field.get_or_insert(f) != f {
            return Err(cant("match any one of conditions of different kinds"));
        }
        texts.push(text.to_string());
    }
    let field = field.ok_or_else(|| cant("run without a condition"))?;
    Ok(Pred::Texts(field, texts))
}

/// `p` among `preds`, each of a slot once (a size at least and one at most are one).
fn add(preds: &mut Vec<Pred>, p: Pred) -> Result<()> {
    if let Pred::Size { min, max } = &p
        && let Some(Pred::Size { min: m, max: x }) = preds.iter_mut().find(|q| q.slot() == Slot::Size)
    {
        if (min.is_some() && m.is_some()) || (max.is_some() && x.is_some()) {
            return Err(cant("have two conditions of one kind"));
        }
        *m = m.or(*min);
        *x = x.or(*max);
        return Ok(());
    }
    if preds.iter().any(|q| q.slot() == p.slot()) {
        return Err(cant("have two conditions of one kind"));
    }
    preds.push(p);
    Ok(())
}

/// MailCraft's conditions as a rule's predicates: all of tests (each a test, or any of one
/// field's texts), any of one field's texts, or one test. What a rule on the server can't say
/// is refused.
pub(crate) fn preds_of_filter(filter: &Condition) -> Result<Vec<Pred>> {
    let items: Vec<&Condition> = match filter {
        Condition::Any { of } => return Ok(vec![any_texts(of)?]),
        Condition::All { of } => of.iter().collect(),
        test => vec![test],
    };
    let mut preds = Vec::new();
    for c in items {
        let p = match c {
            Condition::Any { of } => any_texts(of)?,
            Condition::All { .. } => return Err(cant("nest conditions")),
            test => single(test)?,
        };
        add(&mut preds, p)?;
    }
    Ok(preds)
}

/// A rule's exceptions as predicates: a field's texts together (any of them excepts, as any
/// of the predicates does), the rest each once.
pub(crate) fn preds_of_except(except: &[Condition]) -> Result<Vec<Pred>> {
    let mut preds: Vec<Pred> = Vec::new();
    for c in except {
        let p = single(c)?;
        match (preds.iter_mut().find(|q| q.slot() == p.slot()), p) {
            (Some(Pred::Texts(_, had)), Pred::Texts(_, more)) => had.extend(more),
            (Some(had), p) if *had == p => {}
            (Some(Pred::Size { .. }), _) => return Err(cant("except mail by two sizes")),
            (Some(_), _) => return Err(cant("have two exceptions of one kind")),
            (None, p) => preds.push(p),
        }
    }
    Ok(preds)
}

/// Where a rule moves mail: a folder here by its path, or the folder with a role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Dest {
    Path(String),
    Role(FolderRole),
}

/// What a rule does, as a server's actions: each kind once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Acts {
    pub categories: Vec<String>,
    pub delete: bool,
    pub read: bool,
    pub move_to: Option<Dest>,
    pub stop: bool,
    pub forward: Vec<String>,
    pub attached: Vec<String>,
    pub redirect: Vec<String>,
}

impl Acts {
    /// Whether it does nothing but stop later rules.
    pub(crate) fn idle(&self) -> bool {
        Acts { stop: false, ..self.clone() } == Acts::default()
    }
}

/// A forward's addresses as typed: trimmed, none empty, none too long, not too many.
fn sends(list: &[String]) -> Result<Vec<String>> {
    let list: Vec<String> = list.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    if list.len() > FORWARD_MAX || list.iter().any(|a| a.chars().count() > ADDRESS_MAX) {
        return Err(NetError::No("a rule sends mail on to too many addresses, or too long a one".into()));
    }
    Ok(list)
}

/// MailCraft's rule, and where it sends mail on, as a server's actions. What a server rule
/// can't do (flagging, pinning, moving into another account) is refused: the editor doesn't
/// offer it for one.
pub(crate) fn acts_of(rule: &Rule, extras: &ServerExtras) -> Result<Acts> {
    let mut acts = Acts { stop: rule.stop, ..Default::default() };
    for a in &rule.actions {
        match a {
            RuleAction::Categorize(c) => {
                if !acts.categories.contains(c) {
                    acts.categories.push(c.clone());
                }
            }
            RuleAction::Delete => acts.delete = true,
            RuleAction::MarkRead => acts.read = true,
            RuleAction::MoveTo(path) => {
                if acts.move_to.replace(Dest::Path(path.clone())).is_some() {
                    return Err(cant("move mail to two folders"));
                }
            }
            RuleAction::MoveToRole(role) => {
                if acts.move_to.replace(Dest::Role(*role)).is_some() {
                    return Err(cant("move mail to two folders"));
                }
            }
            RuleAction::MoveToAccount { .. } => return Err(cant("move mail into another account")),
            RuleAction::CopyTo { .. } => return Err(cant("copy mail")),
            RuleAction::Flag => return Err(cant("flag mail")),
            RuleAction::Pin => return Err(cant("pin mail")),
        }
    }
    acts.forward = sends(&extras.forward_to)?;
    acts.attached = sends(&extras.forward_attached_to)?;
    acts.redirect = sends(&extras.redirect_to)?;
    Ok(acts)
}

/// Whether `t` is an address a new recipient of a rule can be.
pub(crate) fn is_address(t: &str) -> bool {
    let t = t.trim();
    t.split_once('@').is_some_and(|(user, domain)| !user.is_empty() && !domain.is_empty() && !domain.contains('@'))
        && !t.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | ',' | ';' | '"'))
}

/// One of a rule's people written back: one it named, as the server had it, or a new address.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Person<'a, T> {
    Kept(&'a T),
    New(String),
}

/// `texts` as the people of `was` (a rule's list of them, each said by [`said`]) when each still
/// is one: those it named in their places as they came, a new one by its address
/// ([`is_address`]). The first text that's neither, when one is.
pub(crate) fn people_kept<'a, T>(
    texts: &[String],
    was: &'a [T],
    said: impl Fn(&T) -> Option<String>,
) -> std::result::Result<Vec<Person<'a, T>>, String> {
    let mut old: Vec<Option<(&T, String)>> = was.iter().map(|a| said(a).map(|t| (a, t))).collect();
    let same = |slot: &Option<(&T, String)>, t: &str| slot.as_ref().is_some_and(|(_, s)| s == t.trim());
    // Each text by the person in its place first: two people can be said alike (one name).
    let mut kept: Vec<Option<&T>> =
        texts.iter().enumerate().map(|(i, t)| old.get_mut(i).filter(|s| same(s, t)).and_then(Option::take).map(|(a, _)| a)).collect();
    for (t, k) in texts.iter().zip(kept.iter_mut()).filter(|(_, k)| k.is_none()) {
        *k = old.iter_mut().find(|s| same(s, t)).and_then(Option::take).map(|(a, _)| a);
    }
    texts
        .iter()
        .zip(kept)
        .map(|(t, k)| match k {
            Some(a) => Ok(Person::Kept(a)),
            None if is_address(t) => Ok(Person::New(t.trim().to_string())),
            None => Err(t.trim().to_string()),
        })
        .collect()
}

/// Why a forward isn't saved: `bad`, which it names, isn't an address.
pub(crate) fn not_an_address(bad: &str) -> NetError {
    NetError::No(format!("“{bad}” isn't an address mail can be sent on to"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_and_exceptions_read_and_said_again() {
        let preds = vec![
            Pred::Texts(Field::From, vec!["ana".into(), "jun".into()]),
            Pred::Texts(Field::Body, vec!["invoice".into()]),
            Pred::Importance(Importance::High),
            Pred::Size { min: Some(10), max: Some(500) },
        ];
        let filter = filter_of(&preds);
        assert_eq!(preds_of_filter(&filter).unwrap(), preds, "{filter:?}");
        // One predicate of several texts: any of them, as rules made in Outlook were read.
        let one = vec![Pred::Texts(Field::To, vec!["a@x.example".into(), "b@x.example".into()])];
        assert!(matches!(filter_of(&one), Condition::Any { .. }));
        assert_eq!(preds_of_filter(&filter_of(&one)).unwrap(), one);
        let except = vec![Pred::Texts(Field::Subject, vec!["lunch".into(), "tea".into()]), Pred::Attachments, Pred::Size { min: Some(5), max: None }];
        assert_eq!(preds_of_except(&except_of(&except)).unwrap(), except);
        assert!(!Pred::Size { min: Some(1), max: Some(2) }.exceptable());
    }

    #[test]
    fn what_a_server_rule_cant_say_is_refused() {
        let refused = |f: Condition| preds_of_filter(&f).is_err();
        assert!(refused(Condition::all(vec![Condition::from("a"), Condition::from("b")])), "two of a kind, both to match");
        assert!(refused(Condition::Any { of: vec![Condition::from("a"), Condition::subject("b")] }));
        assert!(refused(Condition::all(vec![Condition::Not { of: Box::new(Condition::from("a")) }])));
        assert!(refused(Condition::all(vec![Condition::Bulk])));
        assert!(refused(Condition::all(vec![Condition::From { value: "a".into(), op: TextOp::Is }])));
        assert!(refused(Condition::all(vec![Condition::from("  ")])));
        assert!(preds_of_except(&[Condition::Larger { kb: 1 }, Condition::Smaller { kb: 9 }]).is_err(), "either size excepts: not one range");
        assert!(preds_of_except(&[Condition::Importance { value: Importance::High }, Condition::Importance { value: Importance::Low }]).is_err());
    }

    #[test]
    fn people_named_are_kept_and_new_ones_are_addresses() {
        let was = ["Ana Lopez".to_string(), "jun@x.example".to_string()];
        let said = |a: &String| Some(a.clone());
        let got = people_kept(&["jun@x.example".into(), "new@y.example".into(), "Ana Lopez".into()], &was, said).unwrap();
        assert_eq!(got, [Person::Kept(&was[1]), Person::New("new@y.example".to_string()), Person::Kept(&was[0])]);
        assert_eq!(people_kept(&["Bob".into()], &was, said), Err("Bob".to_string()), "a name not on the rule isn't an address");
        assert!(!is_address("a@b@c") && !is_address("a b@c") && !is_address("<a@b>") && is_address(" a@b.example "));
    }
}
