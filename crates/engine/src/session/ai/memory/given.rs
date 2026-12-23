//! Which facts a chat's model was given for an answer (fork issue 190): the pinned ones its
//! instructions held (`summary.rs`), those kept of the people its turn was about (`people.rs`)
//! and those it recalled as it worked (`tools.rs`). Read from what the chat itself holds (the
//! turn's text and the recalls' results, each fact's id among them), so it's the same after
//! MailCraft is closed; the summary's are those last told its model. Kept with the answer as it
//! ends (`ChatTurn::memory`): the window shows them beside its sources,
//! as given, which isn't to say the answer rests on them. A chat the person left memory out of
//! is given none.

use std::collections::HashSet;

use mailcraft_model::AiRole;

use super::book::is_fact_id;
use super::people::PEOPLE_HEAD;
use super::tools::RECALL;
use crate::Session;
use crate::session::ai::assistant::Chat;

/// The most facts kept as given for one answer.
pub const GIVEN_MOST: usize = 60;

/// The facts `text` names by id, each once, in the order named.
fn ids_in(text: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for word in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        if is_fact_id(word) && !ids.iter().any(|id| id == word) {
            ids.push(word.to_string());
        }
    }
    ids
}

impl Chat {
    /// Whether its model is told nothing of memory in its instructions: the person left memory
    /// out of it, or it's a loop's run that arriving mail woke (which may send in its
    /// conversation unasked only if it read nothing beyond it: owner decision 5).
    pub(in crate::session::ai) fn memory_untold(&self) -> bool {
        self.memory_out || (self.loop_id.is_some() && self.started_by_mail)
    }

    /// The facts its reply was given as it went, by id: those kept of the people the person's
    /// turn was about, and those its recalls gave back. The reply from what the person last
    /// said.
    fn memory_given_in_reply(&self) -> Vec<String> {
        let said = self.turns.iter().rposition(|t| t.turn.role == AiRole::User && t.turn.results.is_empty()).unwrap_or(0);
        let reply = self.turns.get(said..).unwrap_or_default();
        let mut texts: Vec<&str> = Vec::new();
        // What follows the head is memory's; the mail pointed at, before it, isn't looked through.
        if let Some((_, people)) = reply.first().and_then(|t| t.context_text.rsplit_once(PEOPLE_HEAD)) {
            texts.push(people);
        }
        let recalls: HashSet<&str> = reply.iter().flat_map(|t| &t.turn.calls).filter(|c| c.name == RECALL).map(|c| c.id.as_str()).collect();
        for result in reply.iter().flat_map(|t| &t.turn.results).filter(|r| !r.error && recalls.contains(r.id.as_str())) {
            texts.push(&result.content);
        }
        let mut ids: Vec<String> = Vec::new();
        for id in texts.into_iter().flat_map(ids_in) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    }
}

impl Session {
    /// The facts `chat`'s model was given for the reply it's in, by id: its instructions'
    /// first, then its turn's and its recalls', each once, those still kept, at most
    /// [`GIVEN_MOST`]. None while memory is off, locked or unread, or left out of the chat.
    pub(in crate::session::ai) fn memory_given(&self, chat: &Chat) -> Vec<String> {
        let memory = &self.ai.memory;
        if self.prefs.ai.memory_off || chat.memory_out || !memory.readable() {
            return Vec::new();
        }
        let mut ids = if chat.memory_untold() { Vec::new() } else { self.memory_told_ids(&chat.id) };
        for id in chat.memory_given_in_reply() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        // Only what the book holds: a fact's own text may name something that looks like an id.
        let book = memory.book();
        ids.retain(|id| book.facts.contains_key(id));
        ids.truncate(GIVEN_MOST);
        ids
    }

    /// What the facts [`Session::memory_given`] names say, in that order: where a value the
    /// model proposes may have come from (`assistant/exchange/why.rs`).
    pub(in crate::session::ai) fn memory_given_texts(&self, chat: &Chat) -> Vec<String> {
        let book = self.ai.memory.book();
        self.memory_given(chat).iter().filter_map(|id| book.facts.get(id)).map(|f| f.text.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::ids_in;

    #[test]
    fn the_facts_a_text_names_are_found_by_their_ids_each_once() {
        let text = "- k0000000001 (person, about ada@studio.example): Ada signs\n{\"id\":\"k0000000002\"} and k0000000001 again";
        assert_eq!(ids_in(text), ["k0000000001", "k0000000002"]);
        // A message's name, a shorter number and a longer one aren't facts.
        assert!(ids_in("m0000000001 k123 k00000000012 K0000000001").is_empty());
    }
}
