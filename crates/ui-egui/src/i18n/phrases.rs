//! What the engine says in its own words ([`Phrase`]: a card's line, what a tool did), in the
//! window's language: its template translated by its English, each phrase in it too, a folder's
//! or category's name as the window names it, a number or a date as the language writes it, and
//! data (a subject, an address) as it is. A template no catalog has shows in English.

use mailcraft_engine::model::phrase::{PHRASE_DEPTH_MOST, Part, Phrase};

/// `p` in the window's language.
pub fn phrase(p: &Phrase) -> String {
    at(p, 0)
}

/// What a line says: its phrase in the window's language, else (a line kept before lines were
/// phrases, or the model's own words) its English as it is.
pub fn line(phrase: Option<&Phrase>, english: &str) -> String {
    phrase.filter(|p| !p.is_empty()).map_or_else(|| english.to_string(), self::phrase)
}

fn at(p: &Phrase, depth: usize) -> String {
    if depth > PHRASE_DEPTH_MOST {
        return String::new();
    }
    let values: Vec<(&str, String)> = p.args.iter().map(|(name, part)| (name.as_str(), shown(part, depth))).collect();
    let args: Vec<(&str, &str)> = values.iter().map(|(n, v)| (*n, v.as_str())).collect();
    if !Phrase::is_worded(&p.template) {
        return super::fmt(&p.template, &args);
    }
    let template = if p.context.is_empty() { super::t(&p.template) } else { super::tc(&p.context, &p.template) };
    super::fmt(template, &args)
}

fn shown(part: &Part, depth: usize) -> String {
    match part {
        Part::Text(s) => s.clone(),
        Part::Number(n) => super::number(*n),
        Part::Folder(name) => super::tc("folder", name).to_string(),
        Part::Category(name) => super::category(name).to_string(),
        Part::Date(s) => super::date(s),
        Part::Reason(s) => crate::panes::loops::reason(s),
        // The ribbon's labels are its catalogs' own.
        Part::Command(label) => super::t(label).to_string(),
        Part::Phrase(p) => at(p, depth.saturating_add(1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, set_current};
    use mailcraft_engine::model::phrase;

    #[test]
    fn a_line_is_said_in_the_windows_language_its_data_kept() {
        let which = phrase!("“{subject}”", subject = "Rechnung 4471");
        let p = phrase!("Move {which} to {place}", which = which, place = Part::Folder("Archive".into()));
        set_current(Lang::from_code("de").unwrap_or(Lang::EN));
        let shown = phrase(&p);
        set_current(Lang::EN);
        assert_eq!(shown, "„Rechnung 4471“ nach Archiv verschieben");
        assert_eq!(phrase(&p), p.text());
        // One kept before lines were phrases says its English.
        assert_eq!(line(None, "Move 2 messages to Archive"), "Move 2 messages to Archive");
    }
}
