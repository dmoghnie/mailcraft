//! Everything with one person: its search through the text of all their mail on this computer,
//! not only the newest messages read for files and links. The words are looked up in each
//! account's index as the mail search looks them up ([`Terms`], a few pages a unit); what the
//! index can't settle (a message not indexed yet, a phrase its words' places can't tell, a text
//! cut short) is read from the message's source, the newest first, at most [`SOURCES_MOST`] of
//! them. One unit at a time, so the window steps it between frames and never waits on it.

use super::super::look_up::Terms;
use super::super::matching::{Index, Recorder, Verdict, classify, from_source};
use super::super::run::query_terms;
use super::*;

/// The most messages' sources one search reads.
const SOURCES_MOST: usize = 200;
/// Messages weighed against the index in one unit.
const WEIGHED_A_UNIT: usize = 256;
/// The most units of looking words up in one account's index (a word takes a unit for every few
/// pages it's on); past them, that account's messages are read from their sources.
const LOOK_UP_UNITS: usize = 4096;
/// The most units [`Session::person_searched`] takes: more than a search of 5,000 messages needs.
const UNITS_MOST: usize = 50_000;

/// A search within everything with one person, through the text of all their mail here
/// ([`PersonActivity::text_search`]; stepped by [`Session::person_search_step`]).
#[derive(Debug)]
pub struct PersonSearch {
    /// The search as typed (trimmed).
    query: String,
    q: Query,
    /// The messages only their text settles, the newest first: their summary can't, and their
    /// text wasn't read with the files, or was cut short there.
    left: Vec<SharedSummary>,
    /// The accounts of those whose index is still to look the words up in.
    accounts: Vec<String>,
    /// The account being looked up in, its words, and the units it took.
    looking: Option<(String, Terms, usize)>,
    /// Each account's words, once looked up (none: no index, or it couldn't be read).
    terms: HashMap<String, Terms>,
    /// The next of `left` to weigh.
    next: usize,
    /// Those the index couldn't settle, to read from their sources, and the next one.
    maybe: Vec<SharedSummary>,
    read: usize,
    found: HashSet<MessageKey>,
    /// Messages that may match but couldn't be checked: not downloaded, or past [`SOURCES_MOST`].
    unchecked: usize,
    done: bool,
}

impl PersonSearch {
    /// The search it is.
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn done(&self) -> bool {
        self.done
    }

    /// Messages that may match but couldn't be checked: not downloaded, or past what one search
    /// reads.
    pub fn unchecked(&self) -> usize {
        self.unchecked
    }

    /// Whether its text was found to match.
    pub(super) fn found(&self, key: &MessageKey) -> bool {
        self.found.contains(key)
    }
}

impl PersonActivity {
    /// The search of `query` through the text of their mail the files weren't read from, and of
    /// those whose text read was cut short: `None` when it asks nothing of it (no words, or every
    /// message settled by its summary or the whole text read).
    pub fn text_search(&self, query: &str) -> Option<PersonSearch> {
        let query = query.trim();
        if query.is_empty() {
            return None;
        }
        let q = Query::parse(query);
        let mut left: Vec<SharedSummary> = self
            .threads
            .iter()
            .flat_map(|t| &t.messages)
            .filter(|m| !self.texts.contains_key(&m.key) || self.cut.contains(&m.key))
            .filter(|m| {
                let st = SummaryText::of(m);
                q.eval(&Doc { summary: m, summary_text: &st, awaiting: false, files: None, text: &matching::Unindexed }) == Tri::Unknown
            })
            .cloned()
            .collect();
        if left.is_empty() {
            return None;
        }
        left.sort_by_key(|m| std::cmp::Reverse(m.when()));
        let mut accounts: Vec<String> = left.iter().map(|m| m.key.account.clone()).collect();
        accounts.sort();
        accounts.dedup();
        Some(PersonSearch {
            query: query.to_string(),
            q,
            left,
            accounts,
            looking: None,
            terms: HashMap::new(),
            next: 0,
            maybe: Vec::new(),
            read: 0,
            found: HashSet::new(),
            unchecked: 0,
            done: false,
        })
    }
}

impl Session {
    /// One unit of `search`: a few pages of an account's index looked up, a slice of the
    /// messages weighed, or one message's source read. Whether it's done.
    pub fn person_search_step(&mut self, search: &mut PersonSearch) -> bool {
        if search.done {
            return true;
        }
        if search.looking.is_none()
            && let Some(account) = search.accounts.pop()
        {
            self.index_as_written(&account);
            if self.search_state.readers.get(&account).is_some_and(|s| s.reader.is_some()) {
                let (words, phrases) = query_terms(&search.q);
                search.looking = Some((account, Terms::new(words, phrases), 0));
            }
            return false;
        }
        if let Some((account, mut terms, units)) = search.looking.take() {
            // Not ready after its units, or its index couldn't be read: its messages' sources
            // settle them, as far as they're downloaded.
            if terms.ready() {
                search.terms.insert(account, terms);
            } else if units < LOOK_UP_UNITS && self.terms_step(&mut terms, &account) {
                search.looking = Some((account, terms, units + 1));
            }
            return false;
        }
        if search.next < search.left.len() {
            let end = search.next.saturating_add(WEIGHED_A_UNIT).min(search.left.len());
            for m in search.left.get(search.next..end).unwrap_or_default() {
                let st = SummaryText::of(m);
                let reader = self.search_state.readers.get(&m.key.account).and_then(|s| s.reader.as_ref());
                let terms = search.terms.get(&m.key.account);
                let index = reader.filter(|_| terms.is_some()).map(|r| Index::of(r, terms, &m.key.folder));
                match classify(&search.q, m, &st, false, index, None) {
                    Verdict::Yes => {
                        search.found.insert(m.key.clone());
                    }
                    Verdict::No => {}
                    Verdict::Verify(_) | Verdict::Missing | Verdict::CutShort => search.maybe.push(m.clone()),
                }
            }
            search.next = end;
            return false;
        }
        match search.maybe.get(search.read).cloned() {
            Some(m) if search.read < SOURCES_MOST => {
                search.read += 1;
                let Some(raw) = self.body_raw(&m.key) else {
                    search.unchecked += 1;
                    return false;
                };
                let st = SummaryText::of(&m);
                let answers = from_source(&raw, &Recorder::atoms(&search.q, &m, &st, false));
                match classify(&search.q, &m, &st, false, None, Some(&answers)) {
                    Verdict::Yes => {
                        search.found.insert(m.key.clone());
                    }
                    Verdict::No => {}
                    Verdict::Verify(_) | Verdict::Missing | Verdict::CutShort => search.unchecked += 1,
                }
                false
            }
            _ => {
                search.unchecked += search.maybe.len().saturating_sub(search.read);
                search.done = true;
                true
            }
        }
    }

    /// `a` narrowed by `query` at once, the text of all their mail here searched (the CLI, the
    /// command, agents): [`PersonActivity::refined`] with what [`PersonSearch`] finds.
    pub fn person_searched(&mut self, a: &PersonActivity, query: &str) -> PersonActivity {
        let Some(mut search) = a.text_search(query) else { return a.refined(query) };
        for _ in 0..UNITS_MOST {
            if self.person_search_step(&mut search) {
                break;
            }
        }
        a.refined_with(query, Some(&search))
    }
}
