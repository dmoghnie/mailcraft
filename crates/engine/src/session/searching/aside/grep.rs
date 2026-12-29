//! The assistant's grep: a regular expression looked for, as grep looks, in each message's
//! subject, sender and recipients, text and files' names, the newest first, giving the lines that
//! match. The text is what the index keeps (what search reads), else the source downloaded, read
//! as the index reads it; a message with neither is looked for in its summary alone, and counted.
//! One grep reads at most a budget of text, and gives at most so many messages: where it stopped
//! is said, for the next to go on from.

use regex::Regex;

use super::*;

/// The most lines given for a message, and the longest, in characters.
const LINES_MOST: usize = 5;
const LINE_CHARS: usize = 240;
/// How much of a long line is shown before its match, in characters.
const BEFORE_CHARS: usize = 60;

/// A message with lines that match.
#[derive(Debug)]
pub(crate) struct GrepHit {
    pub(crate) m: SharedSummary,
    /// Its first [`LINES_MOST`] lines that match, each cut to [`LINE_CHARS`] around its match.
    pub(crate) lines: Vec<String>,
    /// How many of its lines match in all.
    pub(crate) matched: usize,
}

/// What a grep found.
#[derive(Debug, Default)]
pub(crate) struct Grepped {
    /// The messages with a line that matches, the newest first.
    pub(crate) found: Vec<GrepHit>,
    /// The messages the query keeps, and how many of them, the newest, were looked through.
    pub(crate) total: usize,
    pub(crate) looked: usize,
    /// The oldest looked through: the next grep goes on from before it.
    pub(crate) last: Option<SharedSummary>,
    /// Of those looked through, how many had only their summary to look in (not downloaded or
    /// indexed yet).
    pub(crate) summaries_only: usize,
}

impl Session {
    /// Look for `re` in the messages of `folders` that `q` finds (as typed in the search box; all
    /// of them when it's empty), the newest first past the newest `skip` (a grep going on from
    /// where one before stopped: `looked` counts those looked through after them), until `most`
    /// have a line that matches or `budget` bytes of text are read. Nothing the window shows
    /// changes.
    pub(crate) fn grep_aside(&mut self, re: &Regex, q: &str, folders: &[(String, String)], skip: usize, most: usize, budget: usize) -> Grepped {
        let query = self.query_of(q);
        let kept = self.search_aside_of(&query, folders, usize::MAX);
        let mut accounts: Vec<&str> = folders.iter().map(|(a, _)| a.as_str()).collect();
        accounts.dedup();
        for a in accounts {
            self.index_as_written(a);
        }
        let mut out = Grepped { total: kept.found.len(), ..Grepped::default() };
        let mut read = 0usize;
        for m in kept.found.into_iter().skip(skip) {
            if out.found.len() >= most || read >= budget {
                break;
            }
            out.looked += 1;
            let mut hit = GrepHit { m: m.clone(), lines: Vec::new(), matched: 0 };
            hit.add(re, &head_lines(&m));
            match self.grep_text(&m) {
                Some((text, names, bytes)) => {
                    read = read.saturating_add(bytes);
                    hit.add(re, &text);
                    let files: Vec<String> = names.iter().map(|n| format!("File: {n}")).collect();
                    hit.add(re, &files.join("\n"));
                }
                None => {
                    out.summaries_only += 1;
                    hit.add(re, &m.preview);
                }
            }
            if hit.matched > 0 {
                out.found.push(hit);
            }
            out.last = Some(m);
        }
        out
    }

    /// `m`'s text and files' names, and how many bytes were read for them: as the index keeps
    /// them, else read from its source as the index reads it (the whole source counted); `None`
    /// when it has neither.
    fn grep_text(&mut self, m: &Summary) -> Option<(String, Vec<String>, usize)> {
        if let Some(store) = self.store.clone() {
            // Twice at most: a page the index's writer has replaced since is asked of the index
            // as it's written now (fork issue 238), and only one that still can't be read is said.
            for again in [false, true] {
                let Some(reader) = self.search_state.readers.get_mut(&m.key.account).and_then(|s| s.reader.as_mut()) else { break };
                let Some(doc) = reader.doc(&m.key) else { break };
                match reader.text(&store, doc) {
                    Ok(Some(blob)) => {
                        let bytes = blob.text.len();
                        return Some((blob.text, blob.names, bytes));
                    }
                    Ok(None) => break,
                    Err(e) if again => {
                        log::warn!("{}: a message's text couldn't be read to grep it: {e}", m.key.account);
                        break;
                    }
                    Err(_) => {
                        self.index_moved_on(&m.key.account);
                        self.index_as_written(&m.key.account);
                    }
                }
            }
        }
        let raw = self.body_raw(&m.key)?;
        let doc = mailcraft_mime::index_doc_with_files(&raw);
        Some((doc.text, doc.names, raw.len()))
    }
}

impl GrepHit {
    /// Each line of `text` that `re` matches: counted, and kept while there's room. Each byte
    /// is looked at for a line's ends once at most, however many matches a long line has.
    fn add(&mut self, re: &Regex, text: &str) {
        // Where the last line that matched ends: matches before it are on it.
        let mut last: Option<usize> = None;
        for found in re.find_iter(text) {
            if last.is_some_and(|end| found.start() <= end) {
                continue;
            }
            let from = last.map_or(0, |end| end + 1);
            let start = text.get(from..found.start()).and_then(|t| t.rfind('\n')).map_or(from, |i| from + i + 1);
            let end = text.get(found.end()..).and_then(|t| t.find('\n')).map_or(text.len(), |i| found.end() + i);
            last = Some(end);
            self.matched += 1;
            if self.lines.len() < LINES_MOST {
                let line = text.get(start..end).unwrap_or_default();
                self.lines.push(around(line, found.start().saturating_sub(start)));
            }
        }
    }
}

/// `m`'s subject, sender and recipients, a line each, as grep looks in them.
fn head_lines(m: &Summary) -> String {
    let list = |l: &[mailcraft_model::EmailAddress]| l.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
    let mut head = format!("Subject: {}\nFrom: {}", m.subject, m.from);
    if !m.to.is_empty() {
        head.push_str(&format!("\nTo: {}", list(&m.to)));
    }
    if !m.cc.is_empty() {
        head.push_str(&format!("\nCc: {}", list(&m.cc)));
    }
    head
}

/// `line`, its spaces made one, cut to [`LINE_CHARS`] characters around where its match starts
/// (`at`, a byte of it), `…` where it's cut.
fn around(line: &str, at: usize) -> String {
    let squeeze = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let raw_before = line.get(..at).unwrap_or_default();
    let (before, after) = (squeeze(raw_before), squeeze(line.get(at..).unwrap_or(line)));
    let gap = if !before.is_empty() && raw_before.ends_with(char::is_whitespace) { " " } else { "" };
    let cut = before.chars().count().saturating_sub(BEFORE_CHARS);
    let before: String = before.chars().skip(cut).collect();
    let before = if cut > 0 { format!("…{before}") } else { before };
    let room = LINE_CHARS.saturating_sub(before.chars().count());
    let more = if after.chars().count() > room { "…" } else { "" };
    let after: String = after.chars().take(room).collect();
    format!("{before}{gap}{after}{more}")
}
