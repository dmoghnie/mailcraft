//! Search for AI agents (issue #255, their `search_mail`): the query as the search box reads it, over
//! the folders' lists and the text of the messages downloaded, apart from the search box's own
//! search: the window's list, selection, reading pane and search stay as they are. What a
//! message's summary settles is settled from it; what needs its words is read from its text, the
//! newest first, as many as [`TEXTS_READ`].
//!
//! With MailCraft closed (a session opened for one agent's call), its words are looked up in each
//! account's search index instead, which the window keeps up to its mail
//! ([`Session::agent_search_indexed`]): every message is searched, not only the newest thousand's
//! text. Only what the index can't settle is read from its text, as above: the messages it
//! doesn't have yet (it's out of date), every message of an account that has none to read, a
//! phrase its places can't tell and a text it cut short.

use std::cmp::Reverse;

use mailcraft_model::search::{Doc, DocText, IndexDoc, SummaryText, TextField, TextSource, Tri, WholeText};
use mailcraft_model::summary::SharedSummary;

use super::matching::{Index, Verdict, classify};
use super::run::query_terms;
use super::*;

/// The most messages whose text one search reads: in the open window, it reads them on the
/// window's own thread.
pub(crate) const TEXTS_READ: usize = 1_000;

/// What a search for agents found.
pub(crate) struct AgentFound {
    /// The newest first.
    pub hits: Vec<SharedSummary>,
    /// Messages whose text settled it (and those it would have, past [`TEXTS_READ`]).
    pub texts_read: usize,
    pub texts_left: usize,
}

/// What the accounts' search indexes were to a search for agents with MailCraft closed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct IndexUse {
    /// Accounts with no index to read: none made yet, one that couldn't be read, or one whose
    /// words took too long to look up. Their messages' text was read instead.
    pub without: Vec<String>,
    /// Messages of the other accounts that their index doesn't have yet: it's out of date.
    pub not_indexed: usize,
}

impl IndexUse {
    /// What the agent is told when the indexes didn't answer for every message: `None` when
    /// they did.
    pub(crate) fn note(&self) -> Option<String> {
        let mut said = Vec::new();
        if !self.without.is_empty() {
            said.push(format!(
                "No search index could be read for {}: MailCraft makes one while it's open. Their messages were searched by their text instead, the newest {TEXTS_READ} at most.",
                self.without.join(", ")
            ));
        }
        if self.not_indexed > 0 {
            said.push(format!(
                "The search index is out of date: {} message(s) it doesn't have yet were searched by their text instead, the newest {TEXTS_READ} at most.",
                self.not_indexed
            ));
        }
        (!said.is_empty()).then(|| said.join(" "))
    }
}

impl Session {
    /// What of `msgs` `query` matches, as the search box reads it (all of them when it's empty):
    /// what a message's summary doesn't settle is read from its text, when that's downloaded.
    pub(crate) fn arrived_matching(&mut self, query: &str, msgs: &[Summary]) -> Vec<Summary> {
        if query.trim().is_empty() {
            return msgs.to_vec();
        }
        let q = self.query_of(query);
        let mut matched = Vec::new();
        for m in msgs {
            let st = SummaryText::for_query(m, &q);
            let yes = match q.eval(&Doc { summary: m, summary_text: &st, awaiting: false, files: None, text: &matching::Unindexed }) {
                Tri::Yes => true,
                Tri::No => false,
                Tri::Unknown => self
                    .body_raw(&m.key)
                    .and_then(|raw| mailcraft_mime::parse(&raw))
                    .is_some_and(|p| q.matches(&Doc { summary: m, summary_text: &st, awaiting: false, files: None, text: &WholeText::new(&p.text) })),
            };
            if yes {
                matched.push(m.clone());
            }
        }
        matched
    }

    /// Search `folders` (account, path) for `query`, as the search box does.
    pub(crate) fn agent_search_in(&mut self, query: &str, folders: &[(String, String)]) -> AgentFound {
        let q = self.query_of(query);
        let mut hits: Vec<SharedSummary> = Vec::new();
        let mut unsure: Vec<SharedSummary> = Vec::new();
        for (a, f) in folders {
            for m in self.folder_state(a, f).messages.iter().filter(|m| !m.flags.deleted) {
                let st = SummaryText::for_query(m, &q);
                match q.eval(&Doc { summary: m, summary_text: &st, awaiting: false, files: None, text: &matching::Unindexed }) {
                    Tri::Yes => hits.push(m.clone()),
                    Tri::Unknown => unsure.push(m.clone()),
                    Tri::No => {}
                }
            }
        }
        self.agent_texts(&q, unsure, hits, None)
    }

    /// Search `folders` (account, path) for `query` with MailCraft closed: each account's search
    /// index settles the words of every message it has, and only what it can't settle is read
    /// from its text ([`TEXTS_READ`] at most). What the indexes were to it is said too.
    pub(crate) fn agent_search_indexed(&mut self, query: &str, folders: &[(String, String)]) -> (AgentFound, IndexUse) {
        let q = self.query_of(query);
        let (words, phrases) = query_terms(&q);
        let needs_text = q.needs_text();
        let awaiting = q.clauses.iter().any(|c| asks_awaiting(&c.term)).then(|| self.awaiting_replies());
        let mut accounts: Vec<String> = Vec::new();
        for (a, _) in folders {
            if !accounts.contains(a) {
                accounts.push(a.clone());
            }
        }
        let mut used = IndexUse::default();
        let mut hits: Vec<SharedSummary> = Vec::new();
        let mut unsure: Vec<SharedSummary> = Vec::new();
        for account in &accounts {
            let terms = self.looked_up_aside(account, &words, &phrases);
            if needs_text && terms.is_none() {
                used.without.push(account.clone());
            }
            for (_, folder) in folders.iter().filter(|(a, _)| a == account) {
                let messages = self.folder_state(account, folder).messages.clone();
                let reader = self.search_state.readers.get(account).and_then(|s| s.reader.as_ref());
                let index = reader.map(|r| Index::of(r, terms.as_ref(), folder));
                for m in messages.iter().filter(|m| !m.flags.deleted) {
                    let st = SummaryText::for_query(m, &q);
                    let waits = awaiting.as_ref().is_some_and(|w| w.contains(&m.key));
                    match classify(&q, m, &st, waits, index, None) {
                        Verdict::Yes => hits.push(m.clone()),
                        Verdict::No => {}
                        Verdict::Missing => {
                            if terms.is_some() {
                                used.not_indexed = used.not_indexed.saturating_add(1);
                            }
                            unsure.push(m.clone());
                        }
                        Verdict::Verify(_) | Verdict::CutShort => unsure.push(m.clone()),
                    }
                }
            }
        }
        (self.agent_texts(&q, unsure, hits, awaiting.as_ref()), used)
    }

    /// `hits`, with those of `unsure` whose text, read, holds what `q` asks: the newest
    /// [`TEXTS_READ`] of them, those not downloaded skipped. `awaiting`: the mail waiting for a
    /// reply, when `q` asks for it.
    fn agent_texts(
        &mut self,
        q: &Query,
        mut unsure: Vec<SharedSummary>,
        mut hits: Vec<SharedSummary>,
        awaiting: Option<&HashSet<MessageKey>>,
    ) -> AgentFound {
        unsure.sort_by_key(|m| Reverse(m.date));
        let texts_left = unsure.len().saturating_sub(TEXTS_READ);
        let mut texts_read = 0;
        for m in unsure.into_iter().take(TEXTS_READ) {
            let Some(raw) = self.body_raw(&m.key) else { continue };
            let (names, texts) = read_of(&raw);
            let texts = Texts { names: names.read(), texts: texts.iter().map(IndexDoc::read).collect() };
            texts_read += 1;
            let st = SummaryText::for_query(&m, q);
            let waits = awaiting.is_some_and(|w| w.contains(&m.key));
            if q.matches(&Doc { summary: &m, summary_text: &st, awaiting: waits, files: None, text: &texts }) {
                hits.push(m);
            }
        }
        hits.sort_by_key(|m| Reverse(m.date));
        AgentFound { hits, texts_read, texts_left }
    }
}

/// A message read for agents' search, as the search box's index has it: its files' names (some
/// unread only when there are too many) and its text, with its own text whole beside that when
/// the index left something out.
fn read_of(raw: &[u8]) -> (IndexDoc, Vec<IndexDoc>) {
    let mut index = mailcraft_mime::index_doc(raw);
    let names = IndexDoc { names: std::mem::take(&mut index.names), truncated: index.parts_cut, ..Default::default() };
    let whole = index.truncated.then(|| mailcraft_mime::parse(raw)).flatten().map(|p| IndexDoc {
        text: p.text,
        // What was left out may be of a message attached to it, which isn't read further: a word
        // not found is then not known to be missing. One in a digest may not say it's a message.
        truncated: p.attachments.iter().any(|a| a.mime.starts_with("message/") || a.mime == "application/octet-stream"),
        ..Default::default()
    });
    (names, std::iter::once(index).chain(whole).collect())
}

/// What [`read_of`] gave. Each text is looked in on its own, so a phrase doesn't run from one
/// into the other: found in any, else what the last one says.
struct Texts<'a> {
    names: DocText<'a>,
    texts: Vec<DocText<'a>>,
}

impl Texts<'_> {
    fn look(&self, field: TextField, ask: impl Fn(&DocText<'_>) -> Tri) -> Tri {
        if field == TextField::Names {
            return ask(&self.names);
        }
        let mut said = Tri::Unknown;
        for text in &self.texts {
            said = ask(text);
            if said == Tri::Yes {
                break;
            }
        }
        said
    }
}

impl TextSource for Texts<'_> {
    fn word(&self, field: TextField, prefix: &str) -> Tri {
        self.look(field, |t| t.word(field, prefix))
    }

    fn phrase(&self, field: TextField, phrase: &[String], raw: &str) -> Tri {
        self.look(field, |t| t.phrase(field, phrase, raw))
    }
}
