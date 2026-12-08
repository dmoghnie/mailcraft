//! What the Agents view asks the agents' store (the desktop app's; there's none in the browser
//! or on the phones): its sessions, and of the one picked its recent activity, channels, the
//! tasks it holds and its storage use. Asked through the same local requests as File › Info's
//! session pages, after File › Info's own, one at a time; ending a session goes the way File ›
//! Info's End session goes (issue 137), the list read again after it. The list is every session
//! still at work, read page by page (`DirectoryView::Agents`), and the newest that ended. A
//! session's tasks are those it holds (`DirectoryView::Held`, one read), and its channels every
//! page of them (`DirectoryView::Channels`): nothing it shows is a first page alone.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use crate::app::agent_directory::storage::{StorageReply, StorageRequest, StorageWork};
use crate::app::agent_directory::{DirectoryRequest, DirectoryRow, DirectoryView};

/// The most of a session's recent activity shown.
const ACTIVITY_SHOWN: usize = 5;
/// The most pages of sessions at work read for one list, or of a session's channels: what a
/// store that never ends its sessions can make the window hold.
const PAGES_MOST: usize = 100;

/// What a request to the store is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// A page of the list: the first (none), or the sessions at work numbered under this.
    Sessions(Option<i64>),
    Activity(i64),
    /// A page of a session's channels: the first (none), or those numbered under this.
    Channels(i64, Option<i64>),
    Tasks(i64),
}

impl Want {
    /// The page of the store's directory it reads.
    fn view(self) -> DirectoryView {
        match self {
            Want::Sessions(_) => DirectoryView::Agents,
            Want::Activity(id) => DirectoryView::Events(id),
            Want::Channels(id, _) => DirectoryView::Channels(id),
            Want::Tasks(id) => DirectoryView::Held(id),
        }
    }
}

/// Something read from the store, as it comes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Part<T> {
    #[default]
    Loading,
    Ready(T),
    /// The store didn't answer, or said no.
    Failed,
}

/// A session of the agents' store, as its list gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StoreSession {
    pub id: i64,
    /// The name its agent gave itself (`script`: a kept script's).
    pub agent: String,
    /// What its run is called (a kept script's: the script's name).
    pub run: String,
    /// Its last activity (Unix seconds).
    pub at: i64,
    pub ended: Option<i64>,
}

/// What's known of the session picked, beyond its row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Detail {
    pub session: i64,
    /// Its newest events: what each was, and when.
    pub activity: Part<Vec<(String, i64)>>,
    /// The channels it's in, by name.
    pub channels: Part<Vec<String>>,
    /// The tasks it has claimed and not finished, by title.
    pub tasks: Part<Vec<String>>,
    /// Its run's scratch data: bytes used, and the most it may use.
    pub storage: Part<(i64, i64)>,
}

type Rows = Receiver<Result<Vec<DirectoryRow>, String>>;
/// A request on its way: what it's for, the session it ends, and where its answer comes.
type Waiting = (Want, Option<i64>, Rows);
type Usage = Receiver<Result<Option<StorageReply>, String>>;

/// The view's requests to the store, and what came of them.
#[derive(Default)]
pub(crate) struct Store {
    pub sessions: Part<Vec<StoreSession>>,
    /// The list's pages read so far, while there are more to read; and the next page's cursor.
    gathering: Vec<StoreSession>,
    next_page: Option<i64>,
    pages: usize,
    pub detail: Option<Detail>,
    /// The picked session's channels read so far, while there are more pages; the next page's
    /// cursor; and the pages read.
    channels_gathering: Vec<String>,
    channels_next: Option<i64>,
    channel_pages: usize,
    /// The session the person ends, sent with the next read of the list.
    end: Option<i64>,
    /// The session the store didn't end when the person asked: said under its actions until the
    /// list shows it ended, or they ask again.
    pub end_failed: Option<i64>,
    queue: VecDeque<Want>,
    waiting: Vec<Waiting>,
    /// The session whose storage use is to be asked, and the answer on its way.
    usage: Option<i64>,
    usage_waiting: Option<(i64, Usage)>,
    /// The last request taken was this view's: one the store can't take yet comes back here.
    taken: Option<Want>,
    usage_taken: Option<i64>,
}

impl Store {
    /// Read the list again (unless it's being read), and the session picked.
    pub(crate) fn refresh(&mut self) {
        if !self.reading() {
            self.ask(Want::Sessions(None));
        }
        if let Some(id) = self.detail.as_ref().map(|d| d.session) {
            self.ask_detail(id);
        }
    }

    /// Whether the list is being read (a page asked, or its answer on its way).
    pub(crate) fn reading(&self) -> bool {
        let list = |w: &Want| matches!(w, Want::Sessions(_));
        self.queue.iter().any(list) || self.waiting.iter().any(|(w, _, _)| list(w))
    }

    /// Whether the channels of `session` are being read (a page asked, or its answer on its way):
    /// a later page of a read let go since (picked again) doesn't count.
    fn reading_channels(&self, session: i64) -> bool {
        let of = |w: &Want| matches!(w, Want::Channels(id, before) if *id == session && (before.is_none() || *before == self.channels_next));
        self.queue.iter().any(of) || self.waiting.iter().any(|(w, _, _)| of(w))
    }

    /// Whether anything asked hasn't come yet.
    pub(crate) fn busy(&self) -> bool {
        !(self.queue.is_empty() && self.waiting.is_empty() && self.usage.is_none() && self.usage_waiting.is_none())
    }

    /// The session picked (none: no session of the store is), and what's known of it asked for.
    pub(crate) fn pick(&mut self, session: Option<i64>) {
        if self.detail.as_ref().map(|d| d.session) == session {
            return;
        }
        self.detail = session.map(|id| Detail { session: id, ..Detail::default() });
        self.channels_gathering.clear();
        self.channels_next = None;
        if let Some(id) = session {
            self.ask_detail(id);
        }
    }

    /// End `session`, the person's own action once they confirmed it (it can't be undone): sent
    /// first with the next read of the list, which then says it ended.
    pub(crate) fn end(&mut self, session: i64) {
        self.end = Some(session);
        self.end_failed = None;
        self.queue.retain(|w| !matches!(w, Want::Sessions(_)));
        self.next_page = None;
        self.queue.push_front(Want::Sessions(None));
        if self.detail.as_ref().is_some_and(|d| d.session == session) {
            self.ask_detail(session);
        }
    }

    fn ask(&mut self, want: Want) {
        if !self.queue.contains(&want) {
            self.queue.push_back(want);
        }
    }

    fn ask_detail(&mut self, id: i64) {
        self.ask(Want::Activity(id));
        // Its channels, unless a read of them is under way.
        if !self.reading_channels(id) {
            self.ask(Want::Channels(id, None));
        }
        self.ask(Want::Tasks(id));
        self.usage = Some(id);
    }

    /// The window's next request to the store's directory: File › Info's (`info`) when it has
    /// one, else this view's next.
    pub(crate) fn take(&mut self, info: Option<DirectoryRequest>) -> Option<DirectoryRequest> {
        self.taken = None;
        if info.is_some() {
            return info;
        }
        let want = self.queue.pop_front()?;
        let (reply, rx) = channel();
        let before = match want {
            Want::Sessions(before) | Want::Channels(_, before) => before,
            Want::Activity(_) | Want::Tasks(_) => None,
        };
        let end = if want == Want::Sessions(None) { self.end.take() } else { None };
        self.waiting.push((want, end, rx));
        self.taken = Some(want);
        Some(DirectoryRequest { view: want.view(), search: String::new(), before, task: None, session: None, end, reply })
    }

    /// A request the store couldn't take yet: this view's asked again at a later frame (none
    /// given back); File › Info's given back.
    pub(crate) fn later(&mut self, req: DirectoryRequest) -> Option<DirectoryRequest> {
        let Some(want) = self.taken.take() else { return Some(req) };
        // Its answer would come on the receiver kept last, which is let go.
        self.waiting.pop();
        self.end = self.end.or(req.end);
        self.queue.retain(|w| *w != want);
        self.queue.push_front(want);
        None
    }

    /// The window's next request about the store's storage, once File › Info has none.
    pub(crate) fn take_storage(&mut self) -> Option<StorageRequest> {
        self.usage_taken = None;
        let id = self.usage.take()?;
        let (reply, rx) = channel();
        self.usage_waiting = Some((id, rx));
        self.usage_taken = Some(id);
        Some(StorageRequest { work: StorageWork::Usage(id), reply })
    }

    /// The window's last request about storage was File › Info's.
    pub(crate) fn storage_not_taken(&mut self) {
        self.usage_taken = None;
    }

    /// A storage request the store couldn't take yet: this view's asked again at a later frame.
    pub(crate) fn storage_later(&mut self, req: StorageRequest) -> Option<StorageRequest> {
        let Some(id) = self.usage_taken.take() else { return Some(req) };
        self.usage_waiting = None;
        self.usage = self.usage.or(Some(id));
        None
    }

    /// What the store answered since the last frame, put where it's shown.
    pub(crate) fn poll(&mut self) {
        let mut came = Vec::new();
        self.waiting.retain(|(want, end, rx)| match rx.try_recv() {
            Err(TryRecvError::Empty) => true,
            Ok(rows) => {
                came.push((*want, *end, rows.ok()));
                false
            }
            Err(TryRecvError::Disconnected) => {
                came.push((*want, *end, None));
                false
            }
        });
        for (want, end, rows) in came {
            match want {
                Want::Sessions(before) => self.page_came(before, end, rows),
                Want::Channels(id, before) => self.channels_came(id, before, rows),
                Want::Activity(_) | Want::Tasks(_) => self.came(want, rows),
            }
        }
        if let Some((id, rx)) = &self.usage_waiting {
            let id = *id;
            let usage = match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(Ok(Some(u))) => Part::Ready((u.run, u.run_limit)),
                _ => Part::Failed,
            };
            self.usage_waiting = None;
            if let Some(d) = self.detail.as_mut().filter(|d| d.session == id) {
                d.storage = usage;
            }
        }
    }

    /// A page of the list the store gave (none: it didn't answer), the one under `before` (none:
    /// the first, read after ending `end` if it was). Another page follows while this one held a
    /// session at work; the list shown changes once the last has come.
    fn page_came(&mut self, before: Option<i64>, end: Option<i64>, rows: Option<Vec<DirectoryRow>>) {
        // A later page of a read begun again since is let go.
        if before.is_some() && before != self.next_page {
            return;
        }
        let Some(rows) = rows else {
            self.next_page = None;
            self.gathering.clear();
            if end.is_some() {
                // The store said no to the end, or to the list after it: the list shown stays,
                // the person is told, and it's read again without the end.
                self.end_failed = end;
                self.ask(Want::Sessions(None));
            } else {
                self.sessions = Part::Failed;
            }
            return;
        };
        let page: Vec<StoreSession> = rows.into_iter().filter_map(session_of).collect();
        let oldest_at_work = page.iter().filter(|x| x.ended.is_none()).map(|x| x.id).min();
        if before.is_none() {
            self.gathering.clear();
            self.pages = 0;
        }
        self.gathering.extend(page);
        self.pages = self.pages.saturating_add(1);
        if let Some(id) = oldest_at_work.filter(|_| self.pages < PAGES_MOST) {
            self.next_page = Some(id);
            self.ask(Want::Sessions(Some(id)));
            return;
        }
        self.next_page = None;
        let list = std::mem::take(&mut self.gathering);
        if self.end_failed.is_some_and(|id| list.iter().any(|x| x.id == id && x.ended.is_some())) {
            self.end_failed = None;
        }
        self.sessions = Part::Ready(list);
    }

    /// The rows the store gave for `want`, a session's detail (none: it didn't answer).
    fn came(&mut self, want: Want, rows: Option<Vec<DirectoryRow>>) {
        let Some(d) = self.detail.as_mut() else { return };
        let Some(rows) = rows else {
            match want {
                Want::Activity(id) if id == d.session => d.activity = Part::Failed,
                Want::Tasks(id) if id == d.session => d.tasks = Part::Failed,
                _ => {}
            }
            return;
        };
        match want {
            Want::Activity(id) if id == d.session => {
                let events = rows.into_iter().filter_map(|r| match r {
                    DirectoryRow::Event { title, at, .. } => Some((title, at)),
                    _ => None,
                });
                d.activity = Part::Ready(events.take(ACTIVITY_SHOWN).collect());
            }
            Want::Tasks(id) if id == d.session => {
                let held = rows.into_iter().filter_map(|r| match r {
                    DirectoryRow::Task { title, .. } => Some(title),
                    _ => None,
                });
                d.tasks = Part::Ready(held.collect());
            }
            _ => {}
        }
    }

    /// A page of `session`'s channels the store gave (none: it didn't answer), the one under
    /// `before` (none: the first). The next is asked while a page holds any; the channels shown
    /// change once the last has come.
    fn channels_came(&mut self, session: i64, before: Option<i64>, rows: Option<Vec<DirectoryRow>>) {
        if self.detail.as_ref().is_none_or(|d| d.session != session) {
            return;
        }
        // A later page of a read begun again since is let go.
        if before.is_some() && before != self.channels_next {
            return;
        }
        let Some(rows) = rows else {
            self.channels_next = None;
            self.channels_gathering.clear();
            if let Some(d) = self.detail.as_mut() {
                d.channels = Part::Failed;
            }
            return;
        };
        let page: Vec<(i64, String)> = rows
            .into_iter()
            .filter_map(|r| match r {
                DirectoryRow::Conversation { id, channel: Some(name), .. } => Some((id, name)),
                _ => None,
            })
            .collect();
        if before.is_none() {
            self.channels_gathering.clear();
            self.channel_pages = 0;
        }
        let oldest = page.iter().map(|(id, _)| *id).min();
        self.channels_gathering.extend(page.into_iter().map(|(_, name)| name));
        self.channel_pages = self.channel_pages.saturating_add(1);
        if let Some(id) = oldest.filter(|_| self.channel_pages < PAGES_MOST) {
            self.channels_next = Some(id);
            self.ask(Want::Channels(session, Some(id)));
            return;
        }
        self.channels_next = None;
        let channels = std::mem::take(&mut self.channels_gathering);
        if let Some(d) = self.detail.as_mut() {
            d.channels = Part::Ready(channels);
        }
    }
}

/// A session of the list, from its row.
fn session_of(row: DirectoryRow) -> Option<StoreSession> {
    match row {
        DirectoryRow::Run { id, title, agent, at, ended, .. } => Some(StoreSession { id, agent, run: title, at, ended }),
        _ => None,
    }
}
