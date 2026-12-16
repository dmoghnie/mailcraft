//! Gap 32 (#345): the list arranged by when a message was sent, by its follow-up's due date and
//! by the mailbox it's in, through `view.arrange` as the other arrangements are: each one's
//! order stable, equals newest first, reversed by `view.reverseSort`, under its own headings.

use mailcraft_model::{Flags, Folder};

use super::*;

const DAY: i64 = 86_400;

/// A message of `uid` in account `a`'s Inbox that came at `received` and was sent at `sent`.
fn came(uid: u32, sent: i64, received: i64) -> Summary {
    let mut m = message(uid);
    (m.date, m.received) = (sent, received);
    m
}

/// A session over account `a`'s Inbox holding `messages`, shown.
fn inbox_of(messages: Vec<Summary>) -> Session {
    let mut s = Session::open(Some(mailcraft_store::Store::memory()), mailcraft_model::dates::Clock::new(NOW, 0));
    let st = mailcraft_store::FolderState { validity: 1, messages: messages.into_iter().map(Into::into).collect(), ..Default::default() };
    s.cache.insert(("a".into(), "INBOX".into()), st);
    s.open_view(View::Folder { account: "a".into(), folder: "INBOX".into() });
    s
}

fn uids(s: &Session) -> Vec<u32> {
    s.list.iter().map(|m| m.key.uid).collect()
}

/// The headings the list shows, in order.
fn headings(s: &Session) -> Vec<String> {
    s.rows()
        .iter()
        .filter_map(|r| match r {
            Row::Header(h) => Some((*h).to_string()),
            Row::Group(g) => Some(g.clone()),
            _ => None,
        })
        .collect()
}

/// By when it was sent, not when it came: newest sent first, under that day's heading; two sent
/// at once stay in the order they came, newest first; reversed, the oldest sent first.
#[test]
fn arranged_by_when_it_was_sent() {
    let mut s = inbox_of(vec![
        // Came last, sent long ago (held up somewhere).
        came(1, NOW - 9 * DAY, NOW - 60),
        came(2, NOW - 3_600, NOW - 3_000),
        // These two sent at the same moment; 4 came later.
        came(3, NOW - 2 * DAY, NOW - 2 * DAY + 100),
        came(4, NOW - 2 * DAY, NOW - 2 * DAY + 500),
        // No Date line: when it came.
        came(5, 0, NOW - DAY),
    ]);
    assert_eq!(uids(&s), [1, 2, 5, 4, 3], "by when it came, at first");
    let r = s.run("view.arrange", &json!({"by": "sent"})).unwrap();
    assert_eq!(r, json!({"by": "sent", "reverse": false}));
    assert_eq!(uids(&s), [2, 5, 4, 3, 1]);
    let day = |t: i64| mailcraft_model::dates::DateGroup::of(t, &s.clock).label().to_string();
    let want: Vec<String> = [day(NOW - 3_600), day(NOW - DAY), day(NOW - 2 * DAY), day(NOW - 9 * DAY)].into_iter().fold(Vec::new(), |mut v, h| {
        if v.last() != Some(&h) {
            v.push(h);
        }
        v
    });
    assert_eq!(headings(&s), want, "under the day each was sent");
    s.run("view.reverseSort", &json!({})).unwrap();
    assert_eq!(uids(&s), [1, 4, 3, 5, 2], "the oldest sent first; equals still newest first");
}

/// By the follow-up's due day: the soonest first (one overdue before today's), mail with no day
/// last, newest first among those due the same day and those with none; under Overdue, Today,
/// Tomorrow… A day given then is taken in at once, where MailCraft keeps it (an account's
/// that's no Exchange), and so is one taken back by Undo.
#[test]
fn arranged_by_due_date() {
    let flagged = |uid: u32| {
        let mut m = came(uid, NOW - i64::from(uid) * 600, NOW - i64::from(uid) * 600);
        m.flags = Flags { flagged: true, ..Default::default() };
        m
    };
    let mut s = inbox_of(vec![flagged(1), flagged(2), flagged(3), flagged(4), came(5, NOW - 3_000, NOW - 3_000), came(6, NOW - 4_000, NOW - 4_000)]);
    let today = mailcraft_model::dates::today(&s.clock);
    let due = |s: &mut Session, uid: u32, day: i64| {
        let id = s.list.iter().find(|m| m.key.uid == uid).unwrap().follow_up_id();
        s.prefs.follow_up.insert(id, day);
    };
    due(&mut s, 1, today + 1);
    due(&mut s, 2, today - 2);
    due(&mut s, 3, today + 1);
    s.run("view.arrange", &json!({"by": "dueDate"})).unwrap();
    // 1 and 3 due the same day: 1 is newer. 4 is flagged with no day; 5 and 6 aren't flagged.
    assert_eq!(uids(&s), [2, 1, 3, 4, 5, 6]);
    assert_eq!(headings(&s), ["Overdue", "Tomorrow", "No date"]);
    s.run("view.reverseSort", &json!({})).unwrap();
    assert_eq!(uids(&s), [4, 5, 6, 1, 3, 2], "no day first, then the latest due; equals newest first");
    s.run("view.reverseSort", &json!({})).unwrap();

    // Given today, from the Home tab: taken into the list as it stands.
    s.run("list.select", &json!({"key": key(4).to_id()})).unwrap();
    s.run("mail.flag", &json!({"due": "today"})).unwrap();
    assert_eq!(uids(&s), [2, 4, 1, 3, 5, 6]);
    assert_eq!(headings(&s), ["Overdue", "Today", "Tomorrow", "No date"]);
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(uids(&s), [2, 1, 3, 4, 5, 6], "Undo takes the day back, and its place");
    // Unflagged: no day, among those with none as the newest of them.
    s.run("list.select", &json!({"key": key(2).to_id()})).unwrap();
    s.run("mail.flag", &json!({"on": false})).unwrap();
    assert_eq!(uids(&s), [1, 3, 2, 4, 5, 6]);
}

/// By due date, This week and Next week start on the first day of the week chosen, as To Do's
/// do: a day that's next week from Monday is this week from Sunday, or the other way round.
#[test]
fn due_date_headings_follow_the_first_day_of_the_week() {
    use mailcraft_model::dates::week::{MONDAY, SUNDAY};
    let mut m = came(1, NOW - 600, NOW - 600);
    m.flags = Flags { flagged: true, ..Default::default() };
    let mut s = inbox_of(vec![m]);
    let today = mailcraft_model::dates::today(&s.clock);
    let label = |day: i64, first: u32| crate::TodoGroup::of(Some(day), today, first).label();
    let day = (today + 2..today + 14).find(|d| label(*d, MONDAY) != label(*d, SUNDAY)).unwrap();
    let id = s.list[0].follow_up_id();
    s.prefs.follow_up.insert(id, day);
    s.run("calendar.firstDay", &json!({"day": MONDAY})).unwrap();
    s.run("view.arrange", &json!({"by": "dueDate"})).unwrap();
    assert_eq!(headings(&s), [label(day, MONDAY)]);
    s.run("calendar.firstDay", &json!({"day": SUNDAY})).unwrap();
    s.run("view.arrange", &json!({"by": "date"})).unwrap();
    s.run("view.arrange", &json!({"by": "dueDate"})).unwrap();
    assert_eq!(headings(&s), [label(day, SUNDAY)]);
}

/// By the mailbox it's in, in All Inboxes: each account's mail together under its address,
/// A to Z whatever its case, newest first within it; reversed, Z to A, still newest first.
#[test]
fn arranged_by_mailbox() {
    let mut s = sample_session("arranged-mailbox");
    let other = s.run("account.add", &json!({"email": "Bea@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let inbox = Folder {
        account: other.clone(),
        path: "INBOX".into(),
        delimiter: Some('/'),
        role: FolderRole::Inbox,
        selectable: true,
        ..Default::default()
    };
    s.apply(Event::Folders { account: other.clone(), folders: vec![inbox] });
    let key = |uid| MessageKey { account: other.clone(), folder: "INBOX".into(), validity: 9, uid };
    let mut theirs = Vec::new();
    for (uid, ago) in [(1, 5 * DAY), (2, 60), (3, 3 * DAY)] {
        theirs.push(Summary { key: key(uid), subject: format!("Bea {uid}"), date: NOW - ago, received: NOW - ago, ..Default::default() }.into());
    }
    let st = mailcraft_store::FolderState { validity: 9, uid_next: 4, messages: theirs, ..Default::default() };
    s.store.clone().unwrap().save_folder(&other, "INBOX", &st).unwrap();
    s.apply(Event::FolderChanged { account: other.clone(), folder: "INBOX".into() });
    s.run("folder.unified", &json!({})).unwrap();
    s.take_jobs();
    let names: Vec<String> = ["sample", other.as_str()].iter().map(|a| s.account(a).unwrap().mailbox_name().to_string()).collect();
    let mut by_name = names.clone();
    by_name.sort_by_key(|n| n.to_lowercase());

    s.run("view.arrange", &json!({"by": "mailbox"})).unwrap();
    let mailbox_of = |s: &Session| -> Vec<String> { s.list.iter().map(|m| s.account(&m.key.account).unwrap().mailbox_name().to_string()).collect() };
    let order = |s: &Session| {
        let mut seen: Vec<String> = Vec::new();
        for n in mailbox_of(s) {
            if seen.last() != Some(&n) {
                seen.push(n);
            }
        }
        seen
    };
    assert_eq!(order(&s), by_name, "each mailbox's mail together, A to Z");
    assert_eq!(headings(&s), by_name, "under its address");
    let newest_within =
        |s: &Session| s.list.windows(2).filter(|w| w[0].key.account == w[1].key.account).all(|w| (w[0].when(), &w[0].key) > (w[1].when(), &w[1].key));
    assert!(newest_within(&s));
    let bea: Vec<u32> = s.list.iter().filter(|m| m.key.account == other).map(|m| m.key.uid).collect();
    assert_eq!(bea, [2, 3, 1]);
    s.run("view.reverseSort", &json!({})).unwrap();
    let mut back = by_name.clone();
    back.reverse();
    assert_eq!(order(&s), back);
    assert!(newest_within(&s), "still newest first within each");
}

/// Each new arrangement is named by its code, and the columns of the single-line list sort by
/// them; one the list hasn't is refused, every one named.
#[test]
fn the_new_arrangements_are_named_and_sorted_by_their_columns() {
    use crate::ListColumn;
    for (code, a) in [("sent", Arrange::Sent), ("dueDate", Arrange::DueDate), ("mailbox", Arrange::Mailbox)] {
        assert_eq!(Arrange::from_code(code), Some(a));
    }
    assert_eq!(ListColumn::Sent.arrange(), Some(Arrange::Sent));
    assert_eq!(ListColumn::DueDate.arrange(), Some(Arrange::DueDate));
    assert_eq!(ListColumn::Mailbox.arrange(), Some(Arrange::Mailbox));
    let mut s = Session::blank();
    let refused = s.run("view.arrange", &json!({"by": "cc"})).unwrap_err().to_string();
    assert!(Arrange::ALL.iter().all(|a| refused.contains(a.code())), "{refused}");
}
