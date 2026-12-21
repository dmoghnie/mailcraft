//! The session: how the message list is arranged, and the rows it shows.

use mailcraft_model::organize::Category;
use mailcraft_model::organize::keywords::{is_system_keyword, readable};

use super::nav::NO_ROW;
use super::*;
use crate::TodoGroup;

/// What the message list is sorted and grouped by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Arrange {
    /// Newest first, under Today, Yesterday… (conversations, when on, apply here).
    #[default]
    Date,
    /// By sender, A to Z.
    From,
    /// By the first recipient, A to Z.
    To,
    /// By the categories each message carries, A to Z, those with none last (issue #456).
    Categories,
    /// By subject (without Re:, Fwd:…), A to Z.
    Subject,
    /// Largest first, under size ranges.
    Size,
    /// Flagged first.
    Flag,
    /// With attachments first.
    Attachments,
    /// Newest first by when it was sent (its Date line, whatever folder it's in), under Today,
    /// Yesterday… (gap 32).
    Sent,
    /// A flagged message's follow-up, the soonest due first, under Overdue, Today, Tomorrow…;
    /// mail with no day last.
    DueDate,
    /// By the mailbox (the account) it's in, A to Z: in a list of several, as All Inboxes or a
    /// search over every account.
    Mailbox,
}

impl Arrange {
    pub const ALL: [Arrange; 11] = [
        Arrange::Date,
        Arrange::From,
        Arrange::To,
        Arrange::Categories,
        Arrange::Subject,
        Arrange::Size,
        Arrange::Flag,
        Arrange::Attachments,
        Arrange::Sent,
        Arrange::DueDate,
        Arrange::Mailbox,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Arrange::Date => "date",
            Arrange::From => "from",
            Arrange::To => "to",
            Arrange::Categories => "categories",
            Arrange::Subject => "subject",
            Arrange::Size => "size",
            Arrange::Flag => "flag",
            Arrange::Attachments => "attachments",
            Arrange::Sent => "sent",
            Arrange::DueDate => "dueDate",
            Arrange::Mailbox => "mailbox",
        }
    }

    pub fn from_code(s: &str) -> Option<Arrange> {
        Arrange::ALL.into_iter().find(|a| a.code() == s)
    }

    /// The name shown in the View tab and above the list.
    pub fn label(self) -> &'static str {
        match self {
            Arrange::Date => "Date",
            Arrange::From => "From",
            Arrange::To => "To",
            Arrange::Categories => "Categories",
            Arrange::Subject => "Subject",
            Arrange::Size => "Size",
            Arrange::Flag => "Flag status",
            Arrange::Attachments => "Attachments",
            Arrange::Sent => "Sent",
            Arrange::DueDate => "Due date",
            Arrange::Mailbox => "Mailbox",
        }
    }

    /// Every arrangement's code, for a message saying what `view.arrange` takes.
    pub fn codes() -> String {
        Arrange::ALL.map(Arrange::code).join(", ")
    }
}

/// What a list is arranged by that a message's summary doesn't hold: the day its follow-up is
/// due, the name of the mailbox it's in, today and the first day of the week (the due days'
/// headings are from them), and the categories' names for their keywords. The session gives
/// them; a test, its own.
pub trait ListKeys {
    /// The local day a flagged message's follow-up is due, if one was given.
    fn due_day(&self, m: &Summary) -> Option<i64>;
    /// The mailbox account `account` is: its address.
    fn mailbox(&self, account: &str) -> String;
    /// Today's local day.
    fn today(&self) -> i64;
    /// The day weeks start on (`dates::week`'s numbering), for This week and Next week.
    fn first_day(&self) -> u32;
    /// The categories, which name their keywords (none: each keyword as it reads).
    fn categories(&self) -> &[Category] {
        &[]
    }
}

impl ListKeys for Session {
    fn due_day(&self, m: &Summary) -> Option<i64> {
        self.follow_up_due(m)
    }

    fn mailbox(&self, account: &str) -> String {
        self.account(account).map_or_else(|| account.to_string(), |a| a.mailbox_name().to_string())
    }

    fn today(&self) -> i64 {
        mailcraft_model::dates::today(&self.clock)
    }

    fn first_day(&self) -> u32 {
        self.clock.first_day
    }

    fn categories(&self) -> &[Category] {
        &self.prefs.categories
    }
}

/// When a message was sent: its Date line, else (none given) when it came.
fn sent_at(m: &Summary) -> i64 {
    if m.date > 0 { m.date } else { m.when() }
}

/// Who a message is shown under: a name, else the address, else nothing.
pub(super) fn person(a: Option<&mailcraft_model::EmailAddress>) -> String {
    a.map(|a| if a.name.trim().is_empty() { a.email.trim().to_string() } else { a.name.trim().to_string() }).unwrap_or_default()
}

/// The heading pinned mail is under, above the rest of the list (translated where it's drawn).
pub const PINNED_HEADING: &str = "Pinned";

/// The fixed headings an arranged list shows (for translations): those of a list by the due
/// date are the task list's ([`TodoGroup`]).
pub const ARRANGE_HEADINGS: [&str; 22] = [
    "Under 10 KB",
    "10 to 25 KB",
    "25 to 100 KB",
    "100 to 500 KB",
    "500 KB to 1 MB",
    "1 to 5 MB",
    "Over 5 MB",
    "Flagged",
    "Completed",
    "Not flagged",
    "With attachments",
    "Without attachments",
    "(no subject)",
    "(nobody)",
    "Overdue",
    "Today",
    "Tomorrow",
    "This week",
    "Next week",
    "Later",
    "No date",
    "No category",
];

/// What a message is shown under, arranged by categories: the names of the categories it
/// carries (those in the list by their names, another keyword as it reads), A to Z, together;
/// empty for none. As [`Session::categories_of`] finds them.
pub(super) fn category_group(m: &Summary, categories: &[Category]) -> String {
    let mut names: Vec<String> = m
        .flags
        .keywords
        .iter()
        .filter_map(|k| match categories.iter().find(|c| c.keyword.eq_ignore_ascii_case(k)) {
            Some(c) => Some(c.name.clone()),
            None => (!is_system_keyword(k)).then(|| readable(k)),
        })
        .collect();
    names.sort_by_cached_key(|n| n.to_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names.join(", ")
}

/// Where a list arranged by the flag puts a message: flagged first, then those marked complete.
fn flag_rank(m: &Summary) -> u8 {
    if m.flags.flagged { 2 } else { u8::from(m.flags.follow_up_complete()) }
}

/// The size range a message is shown under.
pub(super) fn size_group(size: u32) -> &'static str {
    match size {
        0..10_240 => "Under 10 KB",
        10_240..25_600 => "10 to 25 KB",
        25_600..102_400 => "25 to 100 KB",
        102_400..512_000 => "100 to 500 KB",
        512_000..1_048_576 => "500 KB to 1 MB",
        1_048_576..5_242_880 => "1 to 5 MB",
        _ => "Over 5 MB",
    }
}

/// Newest first, then the key's: the order among messages equal by what a list is arranged by.
fn newest(a: &Summary, b: &Summary) -> std::cmp::Ordering {
    b.when().cmp(&a.when()).then_with(|| b.key.cmp(&a.key))
}

/// Sort a list as `arrange` says (each one's natural order; `reverse` the other way), newest
/// first among equals. (The list's own summaries are shared; a list of plain ones sorts alike.)
pub fn arrange_list<S: std::borrow::Borrow<Summary>>(list: &mut [S], arrange: Arrange, reverse: bool, keys: &impl ListKeys) {
    // By a name or a day: each one's worked out once (a name lower-cased was in every
    // comparison, twice), over the list already newest first, which the sort keeps among equals.
    match arrange {
        Arrange::From => return by_key(list, reverse, |m| person(Some(&m.from)).to_lowercase()),
        Arrange::To => return by_key(list, reverse, |m| person(m.to.first()).to_lowercase()),
        Arrange::Subject => return by_key(list, reverse, |m| m.base_subject().to_lowercase()),
        Arrange::Mailbox => return by_key(list, reverse, |m| keys.mailbox(&m.key.account).to_lowercase()),
        // By categories: those with none after the rest.
        Arrange::Categories => {
            return by_key(list, reverse, |m| {
                let g = category_group(m, keys.categories()).to_lowercase();
                (g.is_empty(), g)
            });
        }
        // The soonest first, those with no day after them.
        Arrange::DueDate => {
            return by_key(list, reverse, |m| {
                let due = keys.due_day(m);
                (due.is_none(), due.unwrap_or_default())
            });
        }
        Arrange::Date | Arrange::Size | Arrange::Flag | Arrange::Attachments | Arrange::Sent => {}
    }
    list.sort_by(|a, b| {
        let (x, y): (&Summary, &Summary) = (a.borrow(), b.borrow());
        let primary = match arrange {
            Arrange::Size => y.size.cmp(&x.size),
            Arrange::Flag => flag_rank(y).cmp(&flag_rank(x)),
            Arrange::Attachments => y.has_attachments.cmp(&x.has_attachments),
            Arrange::Sent => sent_at(y).cmp(&sent_at(x)),
            Arrange::Date | Arrange::From | Arrange::To | Arrange::Categories | Arrange::Subject | Arrange::DueDate | Arrange::Mailbox => {
                y.when().cmp(&x.when())
            }
        };
        let primary = if reverse { primary.reverse() } else { primary };
        primary.then_with(|| newest(x, y))
    });
}

/// `list` newest first, then by `key` (each message's worked out once), the smallest first
/// (`reverse`: the largest); the sort is stable, so equals stay newest first.
fn by_key<S: std::borrow::Borrow<Summary>, K: Ord>(list: &mut [S], reverse: bool, key: impl Fn(&Summary) -> K) {
    list.sort_by(|a, b| newest(a.borrow(), b.borrow()));
    if reverse {
        list.sort_by_cached_key(|m| std::cmp::Reverse(key(m.borrow())));
    } else {
        list.sort_by_cached_key(|m| key(m.borrow()));
    }
}

/// A line in the message list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// A date heading (`Today`, `Last week`…), or another heading of a fixed text.
    Header(&'static str),
    /// A heading that's a name (a sender, a recipient, a subject), shown as it is.
    Group(String),
    /// A message (index into [`Session::list`]); with conversations on, the newest message of a
    /// conversation and how many messages (and unread ones) it holds.
    Message { index: usize, count: usize, unread: usize },
    /// Under a heading folded away (issue #189): how many messages it hides, and how many of
    /// them are unread. It takes no room; the heading above it says so.
    Folded { count: usize, unread: usize },
}

/// The heading a message goes under as the list is arranged: `date_heading` gives a day's, for
/// `date` (when it came, or its conversation's newest) or when it was sent.
pub(super) fn heading_of(
    arrange: Arrange,
    m: Option<&Summary>,
    keys: &impl ListKeys,
    date: i64,
    date_heading: impl FnOnce(i64) -> &'static str,
) -> Row {
    let heading = match arrange {
        Arrange::Date => Row::Header(date_heading(date)),
        Arrange::Sent => Row::Header(date_heading(m.map_or(date, sent_at))),
        Arrange::DueDate => Row::Header(TodoGroup::of(m.and_then(|m| keys.due_day(m)), keys.today(), keys.first_day()).label()),
        Arrange::Mailbox => Row::Group(m.map(|m| keys.mailbox(&m.key.account)).unwrap_or_default()),
        Arrange::From => Row::Group(m.map(|m| person(Some(&m.from))).unwrap_or_default()),
        Arrange::To => Row::Group(m.map(|m| person(m.to.first())).unwrap_or_default()),
        Arrange::Categories => Row::Group(m.map(|m| category_group(m, keys.categories())).unwrap_or_default()),
        Arrange::Subject => Row::Group(m.map(|m| m.base_subject()).unwrap_or_default()),
        Arrange::Size => Row::Header(size_group(m.map_or(0, |m| m.size))),
        Arrange::Flag => Row::Header(match m.map(flag_rank) {
            Some(2) => "Flagged",
            Some(1) => "Completed",
            _ => "Not flagged",
        }),
        Arrange::Attachments => Row::Header(if m.is_some_and(|m| m.has_attachments) { "With attachments" } else { "Without attachments" }),
    };
    match heading {
        Row::Group(g) if g.trim().is_empty() => Row::Header(match arrange {
            Arrange::Subject => "(no subject)",
            Arrange::Categories => "No category",
            _ => "(nobody)",
        }),
        h => h,
    }
}

/// What a message row stands for: one message of the list, or a conversation (an index into
/// [`Session::threads`]).
enum Stands {
    One(usize),
    Thread(usize),
}

impl Session {
    /// The days follow-ups are due changed where MailCraft keeps them (not a change to a
    /// message): a list arranged by them is arranged again as it stands.
    pub(crate) fn due_days_changed(&mut self) {
        if self.prefs.arrange != Arrange::DueDate {
            return;
        }
        if self.view == View::Outbox || !self.nav_fresh() {
            self.refresh_list();
            return;
        }
        let mut list = std::mem::take(&mut self.list);
        arrange_list(&mut list, Arrange::DueDate, self.prefs.reverse_sort, self);
        self.take_list(list);
        self.revision = self.revision.wrapping_add(1);
    }

    /// The list as rows with date headings (and conversations, when on); where each message row
    /// is among them; and each message's row, by its place in the list (its place among the
    /// message rows, [`NO_ROW`] for none).
    pub(crate) fn build_rows(&self) -> (Vec<Row>, Vec<u32>, Vec<u32>) {
        let mut out = Vec::with_capacity(self.list.len() + 8);
        let mut out_of = Vec::with_capacity(self.list.len());
        let mut last: Option<Row> = None;
        let arrange = self.prefs.arrange;
        // The date heading of the last day asked: the list's messages come a day after another
        // (working each one's out was most of laying out tens of thousands).
        let today = self.clock.local_day(self.clock.now);
        let first_day = self.first_day();
        let mut by_day: Option<(i64, &'static str)> = None;
        let mut date_heading = |date: i64| {
            let day = self.clock.local_day(date);
            match by_day {
                Some((d, label)) if d == day => label,
                _ => {
                    let label = DateGroup::of_day(day, today, first_day).label();
                    by_day = Some((day, label));
                    label
                }
            }
        };
        // The headings folded away here (issue #189): their messages are counted, not shown.
        let folds = self.folds_here();
        let is_folded = |h: &Row| folds.as_ref().is_some_and(|f| self.heading_key(h).is_some_and(|k| f.folded(&k)));
        let mut folded_at: Option<usize> = None;
        // A message's row under its heading; false when its heading is folded away.
        let mut push = |out: &mut Vec<Row>, index: usize, count: usize, unread: usize, date: i64| {
            let heading = heading_of(arrange, self.list.get(index).map(|m| &**m), self, date, &mut date_heading);
            if last.as_ref() != Some(&heading) {
                folded_at = is_folded(&heading).then_some(out.len() + 1);
                out.push(heading.clone());
                if folded_at.is_some() {
                    out.push(Row::Folded { count: 0, unread: 0 });
                }
                last = Some(heading);
            }
            if let Some(Row::Folded { count: c, unread: u }) = folded_at.and_then(|at| out.get_mut(at)) {
                *c = c.saturating_add(count);
                *u = u.saturating_add(unread);
                return false;
            }
            out.push(Row::Message { index, count, unread });
            true
        };
        // Pinned mail first, under its own heading (searches keep plain date order).
        let pins = self.search.is_none();
        let pinned = |i: usize| pins && self.list.get(i).is_some_and(|m| m.flags.pinned());
        let (mut pinned_rows, mut pinned_of) = (Vec::new(), Vec::new());
        if self.stacked() && !self.threads.is_empty() {
            for (ti, t) in self.threads.iter().enumerate() {
                let Some(&newest) = t.messages.iter().max_by_key(|&&i| self.list.get(i).map_or(0, |m| m.when())) else { continue };
                let unread = t.messages.iter().filter(|&&i| self.list.get(i).is_some_and(|m| !m.flags.seen)).count();
                if t.messages.iter().any(|&i| pinned(i)) {
                    pinned_rows.push(Row::Message { index: newest, count: t.messages.len(), unread });
                    pinned_of.push(Stands::Thread(ti));
                } else if push(&mut out, newest, t.messages.len(), unread, t.latest) {
                    out_of.push(Stands::Thread(ti));
                }
            }
        } else {
            for (i, m) in self.list.iter().enumerate() {
                if pinned(i) {
                    pinned_rows.push(Row::Message { index: i, count: 1, unread: usize::from(!m.flags.seen) });
                    pinned_of.push(Stands::One(i));
                } else if push(&mut out, i, 1, usize::from(!m.flags.seen), m.when()) {
                    out_of.push(Stands::One(i));
                }
            }
        }
        let rows = if pinned_rows.is_empty() {
            out
        } else if is_folded(&Row::Header(PINNED_HEADING)) {
            // Pinned mail folded away too: its heading and how much it hides.
            let (count, unread) = pinned_rows.iter().fold((0usize, 0usize), |(c, u), r| match r {
                Row::Message { count, unread, .. } => (c.saturating_add(*count), u.saturating_add(*unread)),
                _ => (c, u),
            });
            let mut rows = vec![Row::Header(PINNED_HEADING), Row::Folded { count, unread }];
            rows.extend(out);
            rows
        } else {
            pinned_rows.insert(0, Row::Header(PINNED_HEADING));
            pinned_rows.extend(out);
            pinned_of.extend(out_of);
            out_of = pinned_of;
            pinned_rows
        };
        // The message rows are in the order `out_of` was pushed, pinned ones first.
        let msg_rows: Vec<u32> =
            rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Message { .. })).map(|(r, _)| u32::try_from(r).unwrap_or(NO_ROW)).collect();
        let mut of_list = vec![NO_ROW; self.list.len()];
        let mut put = |i: usize, p: u32| {
            if let Some(slot) = of_list.get_mut(i) {
                *slot = p;
            }
        };
        for (p, stands) in out_of.iter().enumerate() {
            // Past u32: no row, looked for instead.
            let Ok(p) = u32::try_from(p) else { break };
            match stands {
                Stands::One(i) => put(*i, p),
                Stands::Thread(t) => self.threads.get(*t).into_iter().flat_map(|t| &t.messages).for_each(|&i| put(i, p)),
            }
        }
        (rows, msg_rows, of_list)
    }
}
