//! The assistant's grep (`grep_messages`): a regular expression looked for in each message's
//! subject, people, text and files' names, the newest first, giving the lines that match; in the
//! text the index keeps, else the source downloaded, else the summary alone; narrowed by a query;
//! stopped at its limit, saying where to go on from; a pattern that can't be read, or that
//! matches nothing at all, refused.

use super::script::{results, scripts_on};
use super::*;

mod paging;

/// A message filed in the sample's Inbox: `subject`, received at `date`, its text `text`, and a
/// file named `file`; downloaded when `raw`.
fn filed(s: &mut Session, subject: &str, date: i64, text: &str, file: Option<&str>, raw: bool) -> MessageKey {
    let a = sample::SAMPLE_ACCOUNT;
    let key = next_key(s, a, "INBOX");
    let body = match file {
        Some(name) => format!(
            "From: a@x.example\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\n{text}\r\n--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\r\n%PDF\r\n--b--\r\n"
        ),
        None => format!("From: a@x.example\r\nSubject: {subject}\r\n\r\n{text}\r\n"),
    };
    let size = u32::try_from(body.len()).unwrap();
    let preview = text.chars().take(40).collect();
    let m = mailcraft_model::Summary {
        key: key.clone(),
        subject: subject.into(),
        date,
        preview,
        message_id: format!("<g{}@x.example>", key.uid),
        size,
        ..Default::default()
    };
    file_in(s, m, raw.then_some(body.as_bytes()))
}

/// The one result of a grep called with `input`, as the model is sent it.
fn grep(s: &mut Session, q: u64, input: Value) -> (u64, mailcraft_model::AiToolResult) {
    calls(s, q, "", &[("grep_messages", input)]);
    let (q, sent) = question(s);
    let r = sent.turns.last().unwrap().results[0].clone();
    (q, r)
}

#[test]
fn grep_gives_the_lines_that_match_in_every_part_of_a_message() {
    let mut s = ready("assistant-grep");
    let a = sample::SAMPLE_ACCOUNT;
    let indexed = filed(&mut s, "Your order", 2_000, "Thanks for your order.\nInvoice INV-2041 is attached.\nRegards", None, true);
    let generation = sample::big::index(s.store.as_ref().unwrap(), a).unwrap().generation;
    s.apply(Event::Indexed { account: a.into(), work: Default::default(), generation, failed: 0, finished: true });
    // Downloaded since the index was made: read from its source.
    let fresh = filed(&mut s, "Quote", 2_100, "Our quote, as asked:\nsee inv-2042 below", Some("INV-2043 scan.pdf"), true);
    // Not downloaded: only its summary.
    let only_summary = filed(&mut s, "INV-2044 reminder", 2_200, "A reminder", None, false);
    send(&mut s, None, "Which invoices came?");
    let (q, _) = question(&mut s);
    let (q, r) = grep(&mut s, q, json!({"pattern": r"INV-\d+"}));
    let lines: Vec<&str> = r.content.lines().collect();
    let at = |id: &MessageKey| lines.iter().position(|l| l.starts_with(&format!("[{}]", name_of(&id.to_id())))).unwrap();
    assert!(at(&only_summary) < at(&fresh) && at(&fresh) < at(&indexed), "the newest first: {}", r.content);
    for line in ["  > Subject: INV-2044 reminder", "  > see inv-2042 below", "  > File: INV-2043 scan.pdf", "  > Invoice INV-2041 is attached."] {
        assert!(lines.contains(&line), "not case-sensitive, each part a line: {line} in {}", r.content);
    }
    assert!(!r.content.contains("Thanks for your order"), "only the lines that match");
    assert!(r.content.contains("had only their summary to look in"), "{}", r.content);
    // Case-sensitive: the lower-case one isn't found.
    let (q, r) = grep(&mut s, q, json!({"pattern": r"INV-\d+", "case_sensitive": true, "query": "quote"}));
    assert!(r.content.contains("INV-2043 scan.pdf") && !r.content.contains("inv-2042"), "{}", r.content);
    assert!(!r.content.contains("INV-2041"), "only what the query finds: {}", r.content);
    // Refused: a pattern that can't be read, and one that matches an empty text.
    let (q, r) = grep(&mut s, q, json!({"pattern": "INV-(\\d+"}));
    assert!(r.error && r.content.contains("can't be read"), "{}", r.content);
    let (q, r) = grep(&mut s, q, json!({"pattern": "x*"}));
    assert!(r.error && r.content.contains("matches an empty text"), "{}", r.content);
    // A script has each message's lines.
    scripts_on(&mut s);
    let source = r#"grep_messages(#{pattern: "INV-\\d+", limit: 1}).messages.map(|m| m.lines)"#;
    calls(&mut s, q, "", &[("run_script", json!({"script": source}))]);
    let (_, sent) = question(&mut s);
    let r = &results(&sent)[0];
    assert!(r.content.contains("Subject: INV-2044 reminder"), "{}", r.content);
}

#[test]
fn grep_stops_at_its_limit_and_says_where_to_go_on_from() {
    let mut s = ready("assistant-grep-limit");
    let day = 86_400;
    let noon = day / 2;
    filed(&mut s, "Old", 20_000 * day + noon, "code ZX-1", None, true);
    filed(&mut s, "Newer", 20_002 * day + noon, "code ZX-2", None, true);
    filed(&mut s, "Newest", 20_004 * day + noon, "code ZX-3", None, true);
    send(&mut s, None, "Codes?");
    let (q, _) = question(&mut s);
    let (q, r) = grep(&mut s, q, json!({"pattern": r"ZX-\d", "limit": 2}));
    assert!(r.content.contains("ZX-3") && r.content.contains("ZX-2") && !r.content.contains("ZX-1"), "{}", r.content);
    let next = mailcraft_model::dates::day_string(20_003);
    assert!(r.content.contains(&format!("before:{next}")), "where to go on from: {}", r.content);
    let (_, r) = grep(&mut s, q, json!({"pattern": r"ZX-\d", "query": format!("before:{next}")}));
    assert!(r.content.contains("ZX-1") && r.content.contains("ZX-2") && !r.content.contains("ZX-3"), "{}", r.content);
    // A grep that reads at most a byte of text looks through one message.
    let folders = s.scope_folders(SearchScope::All);
    let re = regex::Regex::new(r"ZX-\d").unwrap();
    let g = s.grep_aside(&re, "zx", &folders, 0, 50, 1);
    assert_eq!((g.looked, g.found.len(), g.total), (1, 1, 3));
    assert_eq!(g.found[0].lines, ["code ZX-3"]);
}

/// A long line is cut around its match; a message's lines past the first five are counted, not
/// given; `^` and `$` are a line's start and end.
#[test]
fn grep_cuts_long_lines_around_the_match_and_counts_the_lines_past_five() {
    let mut s = ready("assistant-grep-lines");
    let long = format!("{} needle {}", "hay ".repeat(500), "straw ".repeat(500));
    let lines: Vec<String> = (1..=8).map(|n| format!("needle {n}")).collect();
    filed(&mut s, "Long", 3_000, &format!("{long}\n{}", lines.join("\n")), None, true);
    send(&mut s, None, "Needles?");
    let (q, _) = question(&mut s);
    let (q, r) = grep(&mut s, q, json!({"pattern": "needle", "query": "subject:long"}));
    let given: Vec<&str> = r.content.lines().filter_map(|l| l.strip_prefix("  > ")).collect();
    assert_eq!(given.len(), 5, "{}", r.content);
    let cut = given[0];
    assert!(cut.starts_with('…') && cut.ends_with('…') && cut.contains("hay needle straw"), "{cut}");
    assert!(cut.chars().count() <= 242, "{} characters", cut.chars().count());
    assert_eq!(given[1..], ["needle 1", "needle 2", "needle 3", "needle 4"]);
    assert!(r.content.contains("(4 more lines match: read_message reads it whole)"), "{}", r.content);
    // ^ and $ are a line's start and end, as grep reads them: the long line isn't one of these.
    let (_, r) = grep(&mut s, q, json!({"pattern": r"^needle \d$", "query": "subject:long"}));
    let given: Vec<&str> = r.content.lines().filter_map(|l| l.strip_prefix("  > ")).collect();
    assert_eq!(given, ["needle 1", "needle 2", "needle 3", "needle 4", "needle 5"], "{}", r.content);
    assert!(r.content.contains("(3 more lines match"), "{}", r.content);
}

/// The same search twice in one reply isn't run again: the model is told which call ran it and
/// where what it found is, in the same answer or a later step. In other words, it runs; and
/// once the person has said something more, the same search runs again.
#[test]
fn the_same_search_twice_in_a_reply_is_not_run_again() {
    let mut s = ready("assistant-same-search");
    let again = |r: &mailcraft_model::AiToolResult| r.content.starts_with("not run again: call ");
    let c = send(&mut s, None, "What does Zoe want?");
    let (q, _) = question(&mut s);
    let find = ("find_messages", json!({"query": "from:zoe"}));
    calls(&mut s, q, "", &[find.clone(), find.clone()]);
    let (q, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(!again(&results[0]) && again(&results[1]), "{results:?}");

    calls(&mut s, q, "", &[find.clone(), ("find_messages", json!({"query": "from:zoe storyboard"}))]);
    let (q, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(again(&results[0]) && !again(&results[1]), "{results:?}");
    calls(&mut s, q, "Zoe wants the storyboard.", &[]);

    send(&mut s, Some(&c), "Look again");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[find]);
    let (_, asked) = question(&mut s);
    assert!(!again(&asked.turns.last().unwrap().results[0]), "a new reply searches afresh");
}

/// An index its writer has written since the assistant last read it is read again before it's
/// searched (fork issue 238). With no search in the window, nothing read it again: the reader
/// went on asking for the pages it had opened with, which the writer had replaced, so every
/// message on one was read from its source, with a warning each. One let go because it couldn't
/// be read is opened afresh too, where it stayed unread.
#[test]
fn grep_reads_an_index_its_writer_has_written_since() {
    let mut s = ready("assistant-grep-rewritten");
    let a = sample::SAMPLE_ACCOUNT;
    let index = |s: &mut Session| {
        let generation = sample::big::index(s.store.as_ref().unwrap(), a).unwrap().generation;
        s.apply(Event::Indexed { account: a.into(), work: Default::default(), generation, failed: 0, finished: true });
        generation
    };
    let first = filed(&mut s, "Your order", 2_000, "Invoice INV-2041 is attached.", None, true);
    let opened_at = index(&mut s);
    send(&mut s, None, "Which invoices came?");
    let (q, _) = question(&mut s);
    let (q, r) = grep(&mut s, q, json!({"pattern": r"INV-\d+"}));
    assert!(r.content.contains(&name_of(&first.to_id())), "{}", r.content);
    assert_eq!(s.search_index_generation(a), Some(opened_at), "the grep opened the index");
    // Mail filed and indexed since: the writer has moved on, and no search in the window follows it.
    let second = filed(&mut s, "Quote", 2_100, "Our quote: see INV-2042 below", None, true);
    let written = index(&mut s);
    assert!(written > opened_at && s.search_index_generation(a) == Some(opened_at), "written since, not read yet");
    let (q, r) = grep(&mut s, q, json!({"pattern": r"INV-20\d+"}));
    assert!(r.content.contains(&name_of(&second.to_id())) && r.content.contains(&name_of(&first.to_id())), "{}", r.content);
    assert_eq!(s.search_index_generation(a), Some(written), "read again before it's searched");
    // Let go, as an index that couldn't be read is: the next search opens it afresh.
    s.let_search_index_go(a);
    s.clock.now += 60;
    let (_, r) = grep(&mut s, q, json!({"pattern": r"INV-204\d"}));
    assert!(r.content.contains(&name_of(&second.to_id())), "{}", r.content);
    assert_eq!(s.search_index_generation(a), Some(written), "opened afresh");
}
