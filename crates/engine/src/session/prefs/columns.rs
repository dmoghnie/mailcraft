//! The single-line message list's columns (issue #345): which are shown, how wide each was
//! dragged and the order they were moved into (#358), kept from one start to the next as Outlook
//! keeps them. Some of Outlook's are there only once they're chosen (gap 32): who it went to,
//! when it was sent, a follow-up's due date and the mailbox it's in. The two-line list chooses
//! its own, of those its lines can show (gap 32).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::Arrange;

/// A column of the single-line list, as Outlook's compact list has them. They stand in the order
/// of [`ListColumn::ALL`] until they're moved ([`ListColumns::ordered`]); those not
/// [`shown at first`](ListColumn::at_first) are there once they're chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListColumn {
    /// A checkbox, ticked while the message is selected, ticking it in or out of the selection
    /// (issue #358, as new Outlook's list has them); its header's selects every message, or none.
    /// The one column not shown at first ([`ListColumns::checkboxes`]).
    Select,
    /// The importance the sender set: a ! for high, an arrow down for low.
    Importance,
    /// A clip where the message has attachments.
    Attachment,
    /// Who it's from (who it went to, in Sent, Drafts and the Outbox, unless [`ListColumn::To`]
    /// is shown beside it).
    From,
    /// Who it went to: its To line. Not shown at first.
    To,
    Subject,
    /// When it arrived (was sent, in Sent).
    Received,
    /// When it was sent: its Date line, whatever folder it's in. Not shown at first.
    Sent,
    Size,
    /// A dot of each category's colour.
    Categories,
    /// Flagged, or its follow-up done.
    Flag,
    /// The day a flagged message's follow-up is due, when one was given. Not shown at first.
    DueDate,
    /// The mailbox (the account) it's in. Not shown at first.
    Mailbox,
}

impl ListColumn {
    pub const ALL: [ListColumn; 13] = [
        ListColumn::Select,
        ListColumn::Importance,
        ListColumn::Attachment,
        ListColumn::From,
        ListColumn::To,
        ListColumn::Subject,
        ListColumn::Received,
        ListColumn::Sent,
        ListColumn::Size,
        ListColumn::Categories,
        ListColumn::Flag,
        ListColumn::DueDate,
        ListColumn::Mailbox,
    ];

    /// Shown until it's hidden; the others (the checkboxes, and those Outlook's list doesn't show
    /// at first) are hidden until they're chosen, so no one's list changes unasked.
    pub fn at_first(self) -> bool {
        !matches!(self, ListColumn::Select | ListColumn::To | ListColumn::Sent | ListColumn::DueDate | ListColumn::Mailbox)
    }

    /// Whether the two-line list can show it: the sender and the subject are its two lines,
    /// always there; it has no checkboxes, and no room for the recipients beside the sender.
    pub fn in_two_line(self) -> bool {
        !matches!(self, ListColumn::Select | ListColumn::From | ListColumn::Subject | ListColumn::To)
    }

    /// Shown in the two-line list until it's hidden: what that list showed before it had
    /// columns (the time, and the marks at the subject's end). The others are there once chosen.
    pub fn two_line_at_first(self) -> bool {
        matches!(self, ListColumn::Importance | ListColumn::Attachment | ListColumn::Received | ListColumn::Categories | ListColumn::Flag)
    }

    /// Every column's code, for a message saying what `view.listColumns` takes.
    pub fn codes() -> String {
        ListColumn::ALL.map(ListColumn::code).join(", ")
    }

    /// As `view.listColumns` takes it.
    pub fn code(self) -> &'static str {
        match self {
            ListColumn::Select => "select",
            ListColumn::Importance => "importance",
            ListColumn::Attachment => "attachment",
            ListColumn::From => "from",
            ListColumn::To => "to",
            ListColumn::Subject => "subject",
            ListColumn::Received => "received",
            ListColumn::Sent => "sent",
            ListColumn::Size => "size",
            ListColumn::Categories => "categories",
            ListColumn::Flag => "flag",
            ListColumn::DueDate => "dueDate",
            ListColumn::Mailbox => "mailbox",
        }
    }

    pub fn from_code(code: &str) -> Option<ListColumn> {
        ListColumn::ALL.into_iter().find(|c| c.code() == code)
    }

    /// Its name, over it and in the menu that chooses the columns.
    pub fn label(self) -> &'static str {
        match self {
            ListColumn::Select => "Checkboxes",
            ListColumn::Importance => "Importance",
            ListColumn::Attachment => "Attachments",
            ListColumn::From => "From",
            ListColumn::To => "To",
            ListColumn::Subject => "Subject",
            ListColumn::Received => "Received",
            ListColumn::Sent => "Sent",
            ListColumn::Size => "Size",
            ListColumn::Categories => "Categories",
            ListColumn::Flag => "Flag status",
            ListColumn::DueDate => "Due date",
            ListColumn::Mailbox => "Mailbox",
        }
    }

    /// What a click on its name arranges the list by (the list's own arrangements, View ›
    /// Arrange by); none for those the list isn't arranged by.
    pub fn arrange(self) -> Option<Arrange> {
        match self {
            ListColumn::Select | ListColumn::Importance => None,
            ListColumn::Categories => Some(Arrange::Categories),
            ListColumn::Sent => Some(Arrange::Sent),
            ListColumn::DueDate => Some(Arrange::DueDate),
            ListColumn::Mailbox => Some(Arrange::Mailbox),
            ListColumn::Attachment => Some(Arrange::Attachments),
            ListColumn::From => Some(Arrange::From),
            ListColumn::To => Some(Arrange::To),
            ListColumn::Subject => Some(Arrange::Subject),
            ListColumn::Received => Some(Arrange::Date),
            ListColumn::Size => Some(Arrange::Size),
            ListColumn::Flag => Some(Arrange::Flag),
        }
    }
}

/// The widths a column may be kept at, in points: a hand-edited or damaged file's are brought
/// into it (a width of a million points pushed every other column out of the window).
pub const COLUMN_WIDTH: std::ops::RangeInclusive<u16> = 16..=1200;

/// The single-line list's columns as chosen: those hidden (each shown at first), those added
/// (each not shown at first), the widths those dragged were left at (the others have their own),
/// and the order they were moved into (none: [`ListColumn::ALL`]'s).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListColumns {
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden: BTreeSet<ListColumn>,
    /// Those not [`shown at first`](ListColumn::at_first) that were chosen (but the checkboxes,
    /// which came first and are kept as [`ListColumns::checkboxes`]).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub added: BTreeSet<ListColumn>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub widths: BTreeMap<ListColumn, u16>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<ListColumn>,
    /// The checkboxes' column shown ([`ListColumn::Select`]): the others are shown until hidden,
    /// it until it's chosen, so no one's list changes unasked.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub checkboxes: bool,
    /// The two-line list's own (gap 32): those it shows at first that were hidden there, and
    /// those it doesn't that were chosen ([`ListColumn::two_line_at_first`]).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub two_line_hidden: BTreeSet<ListColumn>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub two_line_added: BTreeSet<ListColumn>,
}

impl ListColumns {
    pub fn shown(&self, c: ListColumn) -> bool {
        match c {
            ListColumn::Select => self.checkboxes,
            c if !c.at_first() => self.added.contains(&c),
            c => !self.hidden.contains(&c),
        }
    }

    /// Column `c` shown or not.
    pub fn show(&mut self, c: ListColumn, shown: bool) {
        match c {
            ListColumn::Select => self.checkboxes = shown,
            c if !c.at_first() && shown => {
                self.added.insert(c);
            }
            c if !c.at_first() => {
                self.added.remove(&c);
            }
            c if shown => {
                self.hidden.remove(&c);
            }
            c => {
                self.hidden.insert(c);
            }
        }
    }

    /// Whether the two-line list shows column `c`: never one its lines can't.
    pub fn two_line_shown(&self, c: ListColumn) -> bool {
        match c {
            c if !c.in_two_line() => false,
            c if c.two_line_at_first() => !self.two_line_hidden.contains(&c),
            c => self.two_line_added.contains(&c),
        }
    }

    /// Column `c` shown in the two-line list or not; false (nothing changed) for one its lines
    /// can't show.
    pub fn show_two_line(&mut self, c: ListColumn, shown: bool) -> bool {
        if !c.in_two_line() {
            return false;
        }
        let (set, add) = if c.two_line_at_first() { (&mut self.two_line_hidden, !shown) } else { (&mut self.two_line_added, shown) };
        if add {
            set.insert(c);
        } else {
            set.remove(&c);
        }
        true
    }

    /// Every column, in the order they stand: as moved, and any the order doesn't name (one a
    /// later version added) after them, in their own order; the checkboxes, which came after
    /// columns could be moved, first, as they stand at first.
    pub fn ordered(&self) -> Vec<ListColumn> {
        let mut out = self.order.clone();
        out.extend(ListColumn::ALL.into_iter().filter(|c| !self.order.contains(c)));
        if !self.order.contains(&ListColumn::Select) {
            out.retain(|c| *c != ListColumn::Select);
            out.insert(0, ListColumn::Select);
        }
        out
    }

    /// `first`, in that order, then the others as they stand: the order that puts them there.
    pub fn reorder(&mut self, first: &[ListColumn]) {
        let mut order: Vec<ListColumn> = Vec::with_capacity(ListColumn::ALL.len());
        for c in first.iter().copied().chain(self.ordered()) {
            if !order.contains(&c) {
                order.push(c);
            }
        }
        self.order = order;
    }

    /// As kept: the sender and the subject never both hidden (a row would say nothing of the
    /// message; the subject comes back), widths within [`COLUMN_WIDTH`], each column once in the
    /// order, and no order kept that's [`ListColumn::ALL`]'s own.
    pub fn tidy(mut self) -> ListColumns {
        if self.hidden.contains(&ListColumn::From) && self.hidden.contains(&ListColumn::Subject) {
            self.hidden.remove(&ListColumn::Subject);
        }
        // Those shown at first are hidden, the others added; the checkboxes by `checkboxes` alone.
        self.hidden.retain(|c| c.at_first());
        self.added.retain(|c| !c.at_first() && *c != ListColumn::Select);
        self.two_line_hidden.retain(|c| c.in_two_line() && c.two_line_at_first());
        self.two_line_added.retain(|c| c.in_two_line() && !c.two_line_at_first());
        for w in self.widths.values_mut() {
            *w = (*w).clamp(*COLUMN_WIDTH.start(), *COLUMN_WIDTH.end());
        }
        let mut order: Vec<ListColumn> = Vec::with_capacity(self.order.len());
        for c in self.order.drain(..) {
            if !order.contains(&c) {
                order.push(c);
            }
        }
        self.order = order;
        if self.ordered() == ListColumn::ALL {
            self.order.clear();
        }
        self
    }

    /// A width as given (points), within [`COLUMN_WIDTH`]; `None` for what isn't a width.
    pub fn width_of(v: &serde_json::Value) -> Option<u16> {
        let w = v.as_f64().filter(|w| w.is_finite())?;
        let (least, most) = (f64::from(*COLUMN_WIDTH.start()), f64::from(*COLUMN_WIDTH.end()));
        // In range first, so the cast can't wrap.
        Some(w.round().clamp(least, most) as u16)
    }
}

/// Read leniently, as a hand-edited file may have them: a column this version doesn't know is
/// left out (one from a later version), a width that isn't a number too, the rest tidied.
impl<'de> Deserialize<'de> for ListColumns {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(default, rename_all = "camelCase")]
        struct Raw {
            hidden: Vec<serde_json::Value>,
            added: Vec<serde_json::Value>,
            widths: BTreeMap<String, serde_json::Value>,
            order: Vec<serde_json::Value>,
            checkboxes: serde_json::Value,
            two_line_hidden: Vec<serde_json::Value>,
            two_line_added: Vec<serde_json::Value>,
        }
        let raw = Raw::deserialize(d)?;
        let column = |v: &str| ListColumn::from_code(v);
        let hidden = raw.hidden.iter().filter_map(|v| v.as_str().and_then(column)).collect();
        let added = raw.added.iter().filter_map(|v| v.as_str().and_then(column)).collect();
        let widths = raw.widths.iter().filter_map(|(k, v)| Some((column(k)?, ListColumns::width_of(v)?))).collect();
        let order = raw.order.iter().filter_map(|v| v.as_str().and_then(column)).collect();
        let checkboxes = raw.checkboxes.as_bool().unwrap_or(false);
        let two_line_hidden = raw.two_line_hidden.iter().filter_map(|v| v.as_str().and_then(column)).collect();
        let two_line_added = raw.two_line_added.iter().filter_map(|v| v.as_str().and_then(column)).collect();
        Ok(ListColumns { hidden, added, widths, order, checkboxes, two_line_hidden, two_line_added }.tidy())
    }
}
