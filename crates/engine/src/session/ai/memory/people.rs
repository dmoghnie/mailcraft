//! What memory keeps of the people a turn is about (design D, slice 8). When the person points
//! at messages, or an automation runs for one, the kept facts about their senders and those they
//! went to (facts about their addresses) go into that turn's text, those the chat's model may
//! read and no others. Each fact is given once a chat, and not at all when the chat's summary of
//! memory holds it. The turn's text is sent unchanged after, so the instructions stay the same
//! and a model's prompt cache keeps working. Facts still to review, and suggestions, are never
//! given. A run of an open loop that arriving mail woke is given none (owner decision 5): what's
//! remembered is beyond its conversation.

use super::book::{Book, Fact, Review, Scope};
use super::privacy::visible;
use super::summary::line;
use super::tools::FRAMING;
use crate::Session;
use crate::session::AiProfile;

/// The most people a turn's facts are looked up for: the senders first.
pub const PEOPLE_MOST: usize = 8;
/// The most facts given in a turn, and the most characters of them.
pub const PEOPLE_FACTS_MOST: usize = 16;
pub const PEOPLE_CHARS_MOST: usize = 2_000;
/// What begins the facts a turn is given of the people it's about: what follows it in the turn
/// is memory's, not the mail pointed at (`given.rs`).
pub(in crate::session::ai) const PEOPLE_HEAD: &str = "What MailCraft remembers of the people here.";

/// The kept facts of `book` about `people` (their addresses, lower case) that `may` lets the
/// model be given and that weren't `told` already: by person in the order given, pinned first,
/// then the latest changed, to [`PEOPLE_FACTS_MOST`] and [`PEOPLE_CHARS_MOST`].
pub fn people_facts<'a>(book: &'a Book, people: &[String], may: impl Fn(&Fact) -> bool, told: impl Fn(&Fact) -> bool) -> Vec<&'a Fact> {
    let people: Vec<&String> = people.iter().take(PEOPLE_MOST).collect();
    let rank = |f: &Fact| match &f.scope {
        Scope::Contact { address } => people.iter().position(|p| *p == address),
        _ => None,
    };
    let mut found: Vec<(usize, &Fact)> = book
        .facts
        .values()
        .filter(|f| f.review == Review::Kept)
        .filter_map(|f| rank(f).map(|r| (r, f)))
        .filter(|(_, f)| may(f) && !told(f))
        .collect();
    found.sort_by(|(r, a), (s, b)| r.cmp(s).then(b.pinned.cmp(&a.pinned)).then(b.updated.cmp(&a.updated)).then_with(|| a.id.cmp(&b.id)));
    let mut given = Vec::new();
    let mut size = 0usize;
    for (_, fact) in found.into_iter().take(PEOPLE_FACTS_MOST) {
        let n = line(fact).chars().count().saturating_add(1);
        if size.saturating_add(n) > PEOPLE_CHARS_MOST {
            break;
        }
        size = size.saturating_add(n);
        given.push(fact);
    }
    given
}

/// `facts`, as a turn gives them: framed as notes, never instructions, fenced as the summary's
/// are; empty when there are none.
pub fn people_said(facts: &[&Fact]) -> String {
    if facts.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = facts.iter().map(|f| line(f)).collect();
    format!("{PEOPLE_HEAD} {FRAMING}\n<memory>\n{}\n</memory>", lines.join("\n"))
}

impl Session {
    /// What memory says to `profile`, in chat `chat`, of `people` (lower-case addresses): the
    /// text for the turn, and the accounts its facts come from, which the chat holds once it's
    /// given. Nothing while memory is off, locked or unread, to an outside agent, or for what
    /// the chat's summary holds or `told` says it was given before.
    pub(in crate::session::ai) fn memory_people(
        &mut self,
        chat: &str,
        profile: &AiProfile,
        people: &[String],
        told: impl Fn(&str) -> bool,
    ) -> (String, Vec<String>) {
        if people.is_empty() || self.prefs.ai.memory_off || profile.agent {
            return (String::new(), Vec::new());
        }
        self.memory_load();
        if !self.ai.memory.readable() {
            return (String::new(), Vec::new());
        }
        let summary = self.memory_said(chat, profile);
        let prefs = &self.prefs.ai;
        let facts = people_facts(self.ai.memory.book(), people, |f| visible(f, profile, prefs), |f| summary.contains(&f.id) || told(&f.id));
        let mut sources: Vec<String> = Vec::new();
        for source in facts.iter().flat_map(|f| &f.sources) {
            if !sources.contains(source) {
                sources.push(source.clone());
            }
        }
        (people_said(&facts), sources)
    }
}
