//! The assistant's search with its plain words ranked (`session/searching/aside/ranked.rs`): a
//! message needn't have every word; a word in the subject counts more than in the text, a rare
//! word more than a common one, and more of a word more than less; the rest of the query filters;
//! a query with no plain words lists the newest first.

use std::collections::{HashMap, HashSet};

use mailcraft_model::MessageKey;

use super::*;

/// Words that pad each text to about the same length, so its length weighs about the same.
const FILLER: &str = "one two three four five six seven eight nine ten";

/// A message filed in the sample's Inbox and indexed later: `subject`, received at `date`, its
/// text `text` and the filler.
fn filed(s: &mut Session, subject: &str, date: i64, text: &str) -> MessageKey {
    let a = sample::SAMPLE_ACCOUNT;
    let key = next_key(s, a, "INBOX");
    let body = format!("From: a@x.example\r\nSubject: {subject}\r\n\r\n{text} {FILLER}\r\n");
    let size = u32::try_from(body.len()).unwrap();
    let m = mailcraft_model::Summary {
        key: key.clone(),
        subject: subject.into(),
        date,
        message_id: format!("<{}@x.example>", key.uid),
        size,
        ..Default::default()
    };
    file_in(s, m, Some(body.as_bytes()))
}

/// The sample with a few messages of two made-up words, `zorblat` (in four) and `quindle` (in
/// six), indexed: each one's key, by name.
fn ranked_mail(name: &str) -> (Session, HashMap<&'static str, MessageKey>) {
    let mut s = sample_session(name);
    let mut keys = HashMap::new();
    // Received oldest to newest in the order of the best to the least: the newest first would
    // be the opposite.
    for (n, (name, subject, text)) in [
        ("both in subject", "Zorblat quindle", "See you."),
        ("both in text", "Hello", "zorblat and quindle"),
        ("rare thrice", "Yo", "zorblat zorblat zorblat"),
        ("rare once", "Tally one", "zorblat"),
        ("common once", "Tally two", "quindle"),
        ("common a", "Hey", "quindle"),
        ("common b", "Hey", "quindle"),
        ("common c", "Hey", "quindle"),
        ("neither", "Lunch", "Soup today"),
    ]
    .into_iter()
    .enumerate()
    {
        keys.insert(name, filed(&mut s, subject, 1_000 + n as i64, text));
    }
    let a = sample::SAMPLE_ACCOUNT;
    let generation = index_now(&s, a);
    indexed(&mut s, a, generation);
    (s, keys)
}

fn keys_of(f: &crate::session::FoundAside) -> Vec<MessageKey> {
    f.found.iter().map(|m| m.key.clone()).collect()
}

#[test]
fn plain_words_are_ranked_and_each_message_needs_only_some() {
    let (mut s, k) = ranked_mail("ranked-words");
    let folders = s.scope_folders(SearchScope::All);
    let found = s.rank_aside("zorblat quindle", &folders, 50);
    assert!(found.ranked);
    assert_eq!(found.total, 8, "every message with either word, and not the one with neither");
    let order = keys_of(&found);
    assert_eq!(
        order[..4],
        [k["both in subject"].clone(), k["both in text"].clone(), k["rare thrice"].clone(), k["rare once"].clone()],
        "the subject over the text, both words over one, more of a word over less, the rare word over the common"
    );
    let rest: HashSet<MessageKey> = order[4..].iter().cloned().collect();
    let common: HashSet<MessageKey> = ["common once", "common a", "common b", "common c"].iter().map(|n| k[n].clone()).collect();
    assert_eq!(rest, common);
    assert!(!order.contains(&k["neither"]));
    let two = s.rank_aside("zorblat quindle", &folders, 2);
    assert_eq!((keys_of(&two), two.total), (order[..2].to_vec(), 8), "at most as many as asked for, the best");
}

#[test]
fn the_rest_of_the_query_filters_and_without_plain_words_the_newest_come_first() {
    let (mut s, k) = ranked_mail("ranked-filter");
    let folders = s.scope_folders(SearchScope::All);
    // Of the two the filter keeps, the one with the rare word first, though it's older: what's
    // rare is counted over all the mail, not only what the filter keeps.
    let found = s.rank_aside("subject:tally zorblat quindle", &folders, 50);
    assert_eq!(keys_of(&found), [k["rare once"].clone(), k["common once"].clone()]);
    let quoted = s.rank_aside("\"zorblat and quindle\" zorblat", &folders, 50);
    assert_eq!(keys_of(&quoted), [k["both in text"].clone()], "a quoted phrase filters");
    let negated = s.rank_aside("zorblat -quindle", &folders, 50);
    assert_eq!(keys_of(&negated), [k["rare thrice"].clone(), k["rare once"].clone()], "a word left out filters");
    let listed = s.rank_aside("subject:tally", &folders, 50);
    assert!(!listed.ranked);
    assert_eq!(keys_of(&listed), [k["common once"].clone(), k["rare once"].clone()], "the newest first");
}

/// Questions put in other words than their message's, as a model asks them: ranked, each finds
/// its message among the best three; searched for every word, as the search box searches, fewer
/// find it at all.
#[test]
fn questions_in_other_words_find_their_message_among_the_best_three() {
    let mut s = sample_session("ranked-questions");
    let a = sample::SAMPLE_ACCOUNT;
    let generation = index_now(&s, a);
    indexed(&mut s, a, generation);
    let folders = s.scope_folders(SearchScope::All);
    let questions = [
        ("render farm offline weekend", "Render farm maintenance this weekend"),
        ("when is the render farm down", "Render farm maintenance this weekend"),
        ("poster proof approval", "Your proof for the festival poster is ready"),
        ("how many poster copies did we order", "Festival poster order"),
        ("rain ambience in the mix", "Sound mix, version 3"),
        ("fox turnaround drawings", "Character turnarounds"),
        ("festival deadline", "Kick-off notes"),
        ("screening room booking", "Re: Storyboard review on Thursday"),
        ("submit artworks to the winter show", "Open call: winter group show"),
        ("colour key for the animatic", "Storyboard review on Thursday"),
    ];
    let mut worded = 0;
    for (q, subject) in questions {
        let best: Vec<String> = s.rank_aside(q, &folders, 3).found.iter().map(|m| m.subject.clone()).collect();
        assert!(best.iter().any(|b| b == subject), "{q}: {best:?}");
        s.run("search.run", &json!({"query": q, "scope": "all"})).unwrap();
        worded += usize::from(s.list.iter().any(|m| m.subject == subject));
    }
    // 5 of the 10 when this was written.
    assert!(worded < questions.len(), "every word asked for finds fewer: {worded}");
}
