//! The spam check: the mail in the chosen folders looked through newest first, a few messages
//! to a question; what the model takes for spam kept for the person with its reason, nothing
//! moved until they choose; mail from people they know passed over without asking; its place
//! kept across a restart; paused at a model's limits, saying why.

use super::*;
use mailcraft_model::{EmailAddress, MessageKey, Summary};

/// A message from `from` about `subject` in the sample Inbox, read, as uid `uid`.
fn filed(s: &mut Session, uid: u32, from: (&str, &str), subject: &str) -> MessageKey {
    filed_as(s, uid, from, subject, false)
}

/// [`filed`], replied to when `answered`.
fn filed_as(s: &mut Session, uid: u32, from: (&str, &str), subject: &str, answered: bool) -> MessageKey {
    let store = s.store.clone().unwrap();
    let mut m = Summary::clone(&store.load_folder("sample", "INBOX").unwrap().messages[0]);
    m.key.uid = uid;
    m.subject = subject.to_string();
    m.from = EmailAddress::new(from.0, from.1);
    m.message_id = format!("<spam-{uid}@x.example>");
    (m.flags.seen, m.flags.answered, m.flags.flagged, m.bulk, m.date) = (true, answered, false, false, NOW - i64::from(uid));
    m.flags.keywords.clear();
    file_in(s, m, None)
}

const PRIZE: (&str, &str) = ("Prize Desk", "winner@prizes.example");
const BANK: (&str, &str) = ("Your Bank", "security@bank-verify.example");

/// The questions asked: each one's id, and the subjects of its messages, by their number.
fn questions(s: &mut Session) -> Vec<(u64, Vec<String>)> {
    asked(s)
        .into_iter()
        .map(|(id, _, _, chat)| {
            let text = &chat.turns[0].text;
            let subjects =
                text.split("\n\n---\n\n").map(|m| m.lines().find_map(|l| l.strip_prefix("Subject: ")).unwrap_or_default().to_string()).collect();
            (id, subjects)
        })
        .collect()
}

/// Question `id` answered: spam where its subject says "prize" or "verify".
fn answer(s: &mut Session, id: u64, subjects: &[String]) {
    let verdicts: Vec<Value> = subjects
        .iter()
        .enumerate()
        .map(|(n, sub)| {
            let spam = sub.to_lowercase().contains("prize") || sub.to_lowercase().contains("verify");
            json!({"n": n + 1, "spam": spam, "reason": if spam { "a prize or a login nobody asked for" } else { "ordinary mail" }})
        })
        .collect();
    let a = AiAnswer { text: json!({"verdicts": verdicts}).to_string(), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(a), error: None } });
}

/// Every question answered as [`answer`] does, until none is asked: the subjects asked about.
fn answer_all(s: &mut Session) -> Vec<String> {
    let mut all = Vec::new();
    for _ in 0..100 {
        let q = questions(s);
        if q.is_empty() {
            break;
        }
        for (id, subjects) in q {
            answer(s, id, &subjects);
            all.extend(subjects);
        }
    }
    all
}

fn ready(name: &str) -> Session {
    let mut s = sample_session(name);
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut s, "Local");
    s.take_jobs();
    s
}

fn inbox_has(s: &mut Session, key: &MessageKey) -> bool {
    s.shared_of(key).is_some()
}

#[test]
fn a_spam_check_asks_in_batches_and_keeps_what_looks_like_spam_for_the_person() {
    let mut s = ready("ai-spam-check");
    let prize = filed(&mut s, 900, PRIZE, "You won a prize: claim it today");
    let bank = filed(&mut s, 901, BANK, "Verify your account now");
    // A safe sender's, and one replied to: passed over without asking, whatever they say.
    s.run("junk.edit", &json!({"list": "safe", "entry": "friend@pals.example"})).unwrap();
    filed(&mut s, 902, ("A friend", "friend@pals.example"), "A prize for you, from me");
    filed_as(&mut s, 903, ("Someone", "someone@else.example"), "Verify the prize list", true);

    let v = s.run("ai.spamCheck", &json!({})).unwrap();
    assert_eq!(v["state"], "running", "{v}");
    let first = questions(&mut s);
    assert!(!first.is_empty() && first.len() <= 2, "two questions at a time at most: {}", first.len());
    assert!(first.iter().all(|(_, subjects)| subjects.len() <= 10), "ten messages a question at most");
    let mut asked: Vec<String> = Vec::new();
    for (id, subjects) in first {
        answer(&mut s, id, &subjects);
        asked.extend(subjects);
    }
    asked.extend(answer_all(&mut s));
    assert!(asked.iter().any(|a| a.contains("You won a prize")) && asked.iter().any(|a| a.contains("Verify your account")), "{asked:?}");
    assert!(!asked.iter().any(|a| a.contains("from me") || a.contains("prize list")), "known senders and replied mail aren't asked about: {asked:?}");

    let v = s.run("ai.spamCheckShow", &json!({})).unwrap();
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(v["checked"], v["messages"], "{v}");
    let found: Vec<&str> = v["found"].as_array().unwrap().iter().map(|f| f["id"].as_str().unwrap()).collect();
    assert_eq!(found.len(), 2, "{v}");
    assert!(found.contains(&prize.to_id().as_str()) && found.contains(&bank.to_id().as_str()));
    assert_eq!(v["found"][0]["reason"], "a prize or a login nobody asked for");
    assert!(inbox_has(&mut s, &prize) && inbox_has(&mut s, &bank), "nothing moved by itself");

    // The person moves one to Junk and says the other isn't spam.
    let moved = s.run("ai.spamFound", &json!({"ids": [prize.to_id()], "junk": true})).unwrap();
    assert_eq!(moved["moved"], 1, "{moved}");
    assert!(!inbox_has(&mut s, &prize), "moved");
    let junk = s.folder_state("sample", "Junk").messages.iter().any(|m| m.message_id == "<spam-900@x.example>");
    assert!(junk, "in Junk");
    assert_eq!(s.run("ai.spamFound", &json!({"junk": false})).unwrap()["notSpam"], 1);
    assert!(inbox_has(&mut s, &bank), "not spam: left where it is");
    assert_eq!(s.run("ai.spamCheckShow", &json!({})).unwrap()["found"], json!([]));

    // Begun again over the same mail, nothing is asked: it's all checked.
    s.run("ai.spamCheck", &json!({})).unwrap();
    assert!(questions(&mut s).is_empty());
    assert_eq!(s.run("ai.spamCheckShow", &json!({})).unwrap()["state"], "done");
}

#[test]
fn a_spam_check_keeps_its_place_across_a_restart_and_pauses_at_a_models_limit() {
    let mut s = ready("ai-spam-check-restart");
    let id = s.prefs.ai.profiles[0].id.clone();
    let limited = json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2", "daily": 1000});
    s.run("ai.saveProfile", &limited).unwrap();
    // More than two questions' worth from strangers, newer than the prize.
    for n in 0..25 {
        filed(&mut s, 900 + n, ("Shop", "offers@shop.example"), &format!("Offer {n}"));
    }
    filed(&mut s, 990, PRIZE, "You won a prize: claim it today");
    s.run("ai.spamCheck", &json!({})).unwrap();
    let q = questions(&mut s);
    assert_eq!(q.len(), 2, "two at a time");
    let (first, subjects) = q.first().cloned().unwrap();
    let verdicts: Vec<Value> = (1..=subjects.len()).map(|n| json!({"n": n, "spam": false, "reason": "fine"})).collect();
    let a = AiAnswer { text: json!({"verdicts": verdicts}).to_string(), input_tokens: Some(5_000), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id: first, answer: Some(a), error: None } });
    let v = s.run("ai.spamCheckShow", &json!({})).unwrap();
    assert_eq!(v["state"], "paused", "{v}");
    assert!(v["why"].as_str().unwrap().contains("budget for today"), "{v}");
    let checked = v["checked"].as_u64().unwrap();
    assert!(checked >= subjects.len() as u64, "{v}");

    // Kept across a restart; the next day it goes on from where it was, asking only the rest.
    s.take_jobs();
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(s.clock.now + 86_400, 0));
    // The window keeps the settings, and gives them to the session it opens.
    again.prefs = s.prefs.clone();
    let v = again.run("ai.spamCheckShow", &json!({})).unwrap();
    assert_eq!((v["state"].as_str(), v["checked"].as_u64()), (Some("paused"), Some(checked)), "{v}");
    again.run("ai.spamCheckPause", &json!({"pause": false})).unwrap();
    let rest = answer_all(&mut again);
    assert!(!rest.iter().any(|r| subjects.contains(r)), "those checked aren't asked about again");
    let v = again.run("ai.spamCheckShow", &json!({})).unwrap();
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(v["found"].as_array().map(Vec::len), Some(1), "{v}");
}

#[test]
fn a_spam_check_takes_junk_answers_and_params_without_harm() {
    let mut s = ready("ai-spam-check-junk");
    for bad in [
        json!({"folders": [{"account": "sample", "folder": "Junk"}]}),
        json!({"folders": [{"account": "sample", "folder": "Sent"}]}),
        json!({"folders": [{"account": "sample", "folder": "Nowhere"}]}),
        json!({"folders": [{"account": "nobody", "folder": "INBOX"}]}),
        json!({"folders": "INBOX"}),
        json!({"since": "last spring"}),
    ] {
        assert!(matches!(s.run("ai.spamCheck", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    assert!(matches!(s.run("ai.spamCheckPause", &json!({})), Err(CmdError::Disabled(_))), "none going");
    assert!(matches!(s.run("ai.spamFound", &json!({"ids": ["x"]})), Err(CmdError::Params(_))), "junk is needed");

    // Since a day: only mail from then.
    let v = s.run("ai.spamCheck", &json!({"folders": [{"account": "sample", "folder": "INBOX"}], "since": "2099-01-01"})).unwrap();
    assert_eq!((v["state"].as_str(), v["messages"].as_u64()), (Some("done"), Some(0)), "{v}");

    // An answer that can't be read: its messages asked about again, once; then taken as checked.
    s.run("ai.spamCheck", &json!({})).unwrap();
    for _ in 0..2 {
        for (id, _) in questions(&mut s) {
            let a = AiAnswer { text: "I can't tell.".into(), ..AiAnswer::default() };
            s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(a), error: None } });
        }
    }
    let rest = answer_all(&mut s);
    assert!(rest.is_empty(), "{rest:?}");
    let v = s.run("ai.spamCheckShow", &json!({})).unwrap();
    assert_eq!((v["state"].as_str(), v["found"].as_array().map(Vec::len)), (Some("done"), Some(0)), "{v}");

    // A question that failed pauses it, saying why; going on asks those messages again.
    s.run("ai.spamCheck", &json!({"again": true})).unwrap();
    let (id, subjects) = questions(&mut s).into_iter().next().unwrap();
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: None, error: Some("the server went away".into()) } });
    let v = s.run("ai.spamCheckShow", &json!({})).unwrap();
    assert_eq!((v["state"].as_str(), v["why"].as_str()), (Some("paused"), Some("the server went away")), "{v}");
    s.run("ai.spamCheckPause", &json!({})).unwrap();
    let asked = answer_all(&mut s);
    assert!(subjects.iter().all(|sub| asked.contains(sub)), "asked again");
}

/// The folders a check may look through: each allowed account's Inbox first, then its other
/// folders, never Junk, Trash, Sent or Drafts; none of an account whose mail may not go to the
/// decision model.
#[test]
fn the_folders_a_spam_check_may_look_through_are_listed_inbox_first() {
    let mut s = ready("ai-spam-check-folders");
    let folders = s.spam_check_folders();
    assert_eq!(folders.first().map(|(f, r)| (f.folder.as_str(), *r)), Some(("INBOX", mailcraft_model::FolderRole::Inbox)), "{folders:?}");
    let roles: Vec<_> = folders.iter().map(|(_, r)| *r).collect();
    for never in [
        mailcraft_model::FolderRole::Junk,
        mailcraft_model::FolderRole::Trash,
        mailcraft_model::FolderRole::Sent,
        mailcraft_model::FolderRole::Drafts,
    ] {
        assert!(!roles.contains(&never), "{never:?}: {folders:?}");
    }
    assert!(folders.len() > 1, "other folders too: {folders:?}");
    s.run("ai.allow", &json!({"account": "sample", "reach": "off"})).unwrap();
    assert!(s.spam_check_folders().is_empty(), "its mail may not go to the model");
}

/// A message about `subject` filed in `folder` as uid `uid`, from a stranger, dated `age`
/// seconds before now, with no preview: what search by meaning reads of it is its subject.
fn stranger_in(s: &mut Session, folder: &str, uid: u32, subject: &str, age: i64) {
    let store = s.store.clone().unwrap();
    let mut m = Summary::clone(&store.load_folder("sample", "INBOX").unwrap().messages[0]);
    (m.key.folder, m.key.uid, m.subject, m.preview) = (folder.into(), uid, subject.into(), String::new());
    m.from = EmailAddress::new("Stranger", format!("person{uid}@else.example"));
    m.message_id = format!("<likeness-{uid}@x.example>");
    (m.flags.seen, m.flags.answered, m.flags.flagged, m.bulk, m.date) = (true, false, false, false, NOW - age);
    file_in(s, m, None);
}

/// The vectors asked for: each question's id and texts. Nothing is asked of the decision model
/// meanwhile: the check waits.
fn embeds(s: &mut Session) -> Vec<(u64, Vec<String>)> {
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::Ask { .. } })), "{jobs:?}");
    jobs.into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Embed { id, texts, .. } } => Some((id, texts)),
            _ => None,
        })
        .collect()
}

/// With search by meaning on, the messages likest what's already in Junk are asked about first:
/// how many vectors the account has asked first (nothing said since MailCraft started), then
/// Junk's newest embedded as a message is (with the words the model reads before one), then the
/// check's folders searched for the likest, the check waiting for each; a model that can't make
/// them leaves the check newest first.
#[test]
fn a_spam_check_asks_first_about_the_mail_likest_the_junk() {
    use super::super::meaning::{embed_the_sample, embedding, found_for, nearest_asked, vector_of};
    let mut s = ready("ai-spam-check-likeness");
    for n in 0..12 {
        stranger_in(&mut s, "INBOX", 700 + n, &format!("Meeting notes for week {n}"), i64::from(n));
    }
    for n in 0..3 {
        stranger_in(&mut s, "INBOX", 800 + n, "Claim your lottery winnings now", 100 + i64::from(n));
    }
    for n in 0..2 {
        stranger_in(&mut s, "Junk", 900 + n, "Lottery winnings waiting to claim", -i64::from(n));
    }
    embedding(&mut s, "nomic-embed-text");
    embed_the_sample(&mut s, "nomic-embed-text");
    s.take_jobs();
    s.run("ai.spamCheck", &json!({})).unwrap();
    let count = nearest_asked(&mut s);
    assert_eq!(count.len(), 1, "{count:?}");
    assert_eq!((count[0].most, count[0].vector.len()), (0, 0), "how many vectors, alone");
    assert!(embeds(&mut s).is_empty(), "no Junk sent before it's known there are vectors");
    let done = found_for(&s, &count[0]);
    s.apply(Event::Ai { done });
    let asked = embeds(&mut s);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let (id, texts) = &asked[0];
    assert!(texts.iter().all(|t| t.starts_with("search_document: Subject: ")), "{texts:?}");
    assert!(texts.iter().filter(|t| t.contains("Lottery winnings waiting to claim")).count() == 2, "{texts:?}");
    // The model's vectors are by what each is about: its subject.
    let subject = |t: &String| t.lines().find_map(|l| l.split("Subject: ").nth(1)).unwrap_or_default().to_string();
    let vectors = texts.iter().map(|t| vector_of(&subject(t))).collect();
    s.apply(Event::Ai { done: AiDone::Embedded { id: *id, vectors, error: None } });
    let near = nearest_asked(&mut s);
    assert_eq!(near.len(), 1, "{near:?}");
    assert_eq!(near[0].most, 500);
    let among = near[0].accounts[0].among.as_ref().map(Vec::len);
    assert!(among.is_some_and(|n| n > 0), "the check's folders' messages alone: {among:?}");
    assert!(questions(&mut s).is_empty(), "the check waits for them");
    let done = found_for(&s, &near[0]);
    s.apply(Event::Ai { done });
    let first = &questions(&mut s)[0].1;
    assert_eq!(first[..3], ["Claim your lottery winnings now"; 3], "likest the Junk first, though older: {first:?}");
    assert_eq!(first[3], "Meeting notes for week 0", "then the newest: {first:?}");
    let recorded = s.ai.log.iter().any(|(_, l)| l.purpose == "spam check: likeness to Junk" && l.outcome == "answered" && l.sent > 0);
    assert!(recorded, "in the record of what went where");

    // Begun again, and the vectors can't be made: newest first, and the check goes on.
    s.run("ai.spamCheckStop", &json!({})).unwrap();
    s.take_jobs();
    s.run("ai.spamCheck", &json!({"again": true})).unwrap();
    assert!(nearest_asked(&mut s).is_empty(), "how many is known now");
    let (id, _) = embeds(&mut s).remove(0);
    s.apply(Event::Ai { done: AiDone::Embedded { id, vectors: Vec::new(), error: Some("no such model".into()) } });
    let first = &questions(&mut s)[0].1;
    assert_eq!(first[0], "Meeting notes for week 0", "{first:?}");
    assert_eq!(s.run("ai.spamCheckShow", &json!({})).unwrap()["state"], "running");
}

/// No Junk goes to the model while the account has no vectors, nor while how many it has isn't
/// known: none, or the network layer couldn't say, and the check goes newest first; a pass that
/// reports some, and Junk is embedded at once the next time.
#[test]
fn a_spam_check_sends_no_junk_while_there_are_no_vectors_or_none_known() {
    use super::super::meaning::{embedding, found_for, nearest_asked, passes, report, tick};
    let begun = |name: &str| {
        let mut s = ready(name);
        stranger_in(&mut s, "INBOX", 700, "Meeting notes", 1);
        stranger_in(&mut s, "Junk", 900, "Lottery winnings waiting to claim", 2);
        embedding(&mut s, "nomic-embed-text");
        s.take_jobs();
        s.run("ai.spamCheck", &json!({})).unwrap();
        let count = nearest_asked(&mut s);
        assert_eq!(count.len(), 1, "{count:?}");
        (s, count)
    };
    let neither = |s: &mut Session| {
        let jobs = s.take_jobs();
        assert!(!jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::Embed { .. } | AiWork::MeaningNearest { .. } })), "{jobs:?}");
        assert!(jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::Ask { .. } })), "newest first: {jobs:?}");
    };
    // None: newest first, and the next check asks nothing of it.
    let (mut s, count) = begun("ai-spam-check-no-vectors");
    let done = found_for(&s, &count[0]);
    assert!(matches!(&done, AiDone::MeaningNearest { counts, .. } if counts == &[("sample".to_string(), 0)]));
    s.apply(Event::Ai { done });
    neither(&mut s);
    s.run("ai.spamCheckStop", &json!({})).unwrap();
    s.run("ai.spamCheck", &json!({"again": true})).unwrap();
    neither(&mut s);
    // A pass says some are kept: Junk embedded at once the next time.
    s.run("ai.spamCheckStop", &json!({})).unwrap();
    tick(&mut s);
    let (id, ..) = passes(&mut s).remove(0);
    report(&mut s, id, 10, 3_000, false, None);
    s.run("ai.spamCheck", &json!({"again": true})).unwrap();
    assert!(nearest_asked(&mut s).is_empty());
    assert_eq!(embeds(&mut s).len(), 1);

    // The network layer couldn't say: newest first.
    let (mut s, count) = begun("ai-spam-check-vectors-unknown");
    let error = Some("the agents' store isn't running".to_string());
    s.apply(Event::Ai { done: AiDone::MeaningNearest { id: count[0].id, hits: Vec::new(), counts: Vec::new(), error } });
    neither(&mut s);
}

/// How many vectors the account has, come once the check was paused or stopped: no Junk goes
/// to the model, nor is anything searched; gone on with, its Junk is embedded then.
#[test]
fn a_spam_check_paused_or_stopped_sends_no_junk_when_the_count_comes() {
    use super::super::meaning::{embed_the_sample, embedding, found_for, nearest_asked};
    let begun = |name: &str| {
        let mut s = ready(name);
        stranger_in(&mut s, "INBOX", 700, "Meeting notes", 1);
        stranger_in(&mut s, "Junk", 900, "Lottery winnings waiting to claim", 2);
        embedding(&mut s, "nomic-embed-text");
        embed_the_sample(&mut s, "nomic-embed-text");
        s.take_jobs();
        s.run("ai.spamCheck", &json!({})).unwrap();
        let count = nearest_asked(&mut s);
        assert_eq!(count.len(), 1, "{count:?}");
        let done = found_for(&s, &count[0]);
        (s, done)
    };
    let nothing_sent = |s: &mut Session| {
        let jobs = s.take_jobs();
        assert!(
            !jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::Embed { .. } | AiWork::MeaningNearest { .. } | AiWork::Ask { .. } })),
            "{jobs:?}"
        );
        assert!(!s.ai.log.iter().any(|(_, l)| l.purpose == "spam check: likeness to Junk"), "nothing recorded as sent");
    };

    let (mut s, done) = begun("ai-spam-check-count-after-stop");
    s.run("ai.spamCheckStop", &json!({})).unwrap();
    s.apply(Event::Ai { done });
    nothing_sent(&mut s);

    let (mut s, done) = begun("ai-spam-check-count-after-pause");
    s.run("ai.spamCheckPause", &json!({"pause": true})).unwrap();
    s.apply(Event::Ai { done });
    nothing_sent(&mut s);
    s.run("ai.spamCheckPause", &json!({"pause": false})).unwrap();
    assert!(nearest_asked(&mut s).is_empty(), "how many is known now");
    assert_eq!(embeds(&mut s).len(), 1, "gone on with: its Junk embedded");
}

/// Messages in the large mailbox, and every how many one is planted spam.
const LARGE: u32 = 10_000;
const PLANTED_EVERY: u32 = 500;

/// A large mailbox, from strangers, with spam planted in it: all of it looked through, each
/// message asked about once, and every planted one found and nothing else of it.
#[test]
fn a_spam_check_goes_through_a_large_mailbox_and_finds_the_planted_spam() {
    let mut s = ready("ai-spam-check-large");
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder("sample", "INBOX").unwrap();
    let first = Summary::clone(&st.messages[0]);
    let top = st.messages.iter().map(|m| m.key.uid).max().unwrap_or(0);
    for n in 0..LARGE {
        let mut m = first.clone();
        m.key.uid = top + 1 + n;
        m.subject = if n % PLANTED_EVERY == 7 { format!("Claim the prize {n}") } else { format!("Order {n} has shipped") };
        m.from = EmailAddress::new("Shop", format!("shop{n}@else.example"));
        m.message_id = format!("<large-{n}@x.example>");
        (m.flags.seen, m.flags.answered, m.flags.flagged, m.bulk, m.date) = (true, false, false, false, NOW - 1 - i64::from(n));
        st.messages.push(m.into());
    }
    store.save_folder("sample", "INBOX", &st).unwrap();
    s.apply(Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    s.take_jobs();
    s.run("ai.spamCheck", &json!({})).unwrap();
    let mut asked = Vec::new();
    for _ in 0..LARGE {
        let q = questions(&mut s);
        if q.is_empty() {
            break;
        }
        for (id, subjects) in q {
            answer(&mut s, id, &subjects);
            asked.extend(subjects);
        }
    }
    let v = s.run("ai.spamCheckShow", &json!({})).unwrap();
    assert_eq!(v["state"], "done", "{}", v["why"]);
    let large: Vec<&String> = asked.iter().filter(|a| a.starts_with("Order ") || a.starts_with("Claim the prize ")).collect();
    let mut once = large.clone();
    once.sort();
    once.dedup();
    assert_eq!((large.len(), once.len()), (LARGE as usize, LARGE as usize), "each asked about once");
    let found = s.spam_check().found.iter().filter(|f| f.subject.starts_with("Claim the prize ")).count();
    assert_eq!(found, (LARGE / PLANTED_EVERY) as usize);
    assert!(!s.spam_check().found.iter().any(|f| f.subject.starts_with("Order ")), "nothing else of it");
}

/// A running check's progress is saved every half minute at most, not after every answer (what
/// it checked can number a hundred thousand); what it found, and a change of its state, at once.
#[test]
fn a_running_spam_checks_progress_is_saved_now_and_then_and_what_it_found_at_once() {
    let mut s = ready("ai-spam-check-saving");
    for n in 0..30 {
        filed(&mut s, 900 + n, ("Shop", "offers@shop.example"), &format!("Offer {n}"));
    }
    filed(&mut s, 990, PRIZE, "You won a prize: claim it today");
    s.run("ai.spamCheck", &json!({})).unwrap();
    let store = s.store.clone().unwrap();
    let kept = |store: &mailcraft_store::Store| store.load_doc::<Value>("ai-spam-check.json").unwrap();
    let mut first_two = questions(&mut s);
    let (id, subjects) = first_two.remove(0);
    assert!(!subjects.iter().any(|x| x.contains("prize")), "the newest first: {subjects:?}");
    let begun = kept(&store);
    answer(&mut s, id, &subjects);
    s.save_spam_check();
    assert_eq!(kept(&store), begun, "nothing found, still running: not saved yet");
    s.clock.now += 31;
    s.save_spam_check();
    let checked = s.run("ai.spamCheckShow", &json!({})).unwrap()["checked"].clone();
    assert_eq!(kept(&store)["checked"].as_array().map(Vec::len), checked.as_u64().map(|c| c as usize), "half a minute on: saved");
    for (id, subjects) in first_two {
        answer(&mut s, id, &subjects);
    }
    answer_all(&mut s);
    s.save_spam_check();
    let v = kept(&store);
    assert_eq!((v["state"].as_str(), v["found"].as_array().map(Vec::len)), (Some("done"), Some(1)), "done, and what it found: at once");
}
