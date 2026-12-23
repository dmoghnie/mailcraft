//! What sets an open loop moving, as the session sees it happen: a reply in its conversation
//! (found as follow-ups find theirs, `Watched::reply`), someone else writing there, the person's
//! own message in it, its wake time coming (a chaser waits for working hours, a day after the
//! loop last wrote), and what became of its held message (sent, refused, still waiting). After a
//! restart, a held message no longer in the Outbox is looked for in Sent, and a wake MailCraft
//! closed on is tried again.
//!
//! Mail can be forged: a reply only moves the loop's state, and wakes the agent only when it's
//! from someone the loop waits on; anyone else writing asks the person.

use std::collections::HashSet;

use mailcraft_model::thread::norm_id;
use mailcraft_model::{FolderRole, MessageKey, SharedSummary, Summary};

use super::waking::unsettled;
use super::{
    EventKind, LoopEvent, LoopItem, LoopSend, LoopState, RcptState, SentBy, Step, THREAD_IDS_MOST, Trigger, WORK_LOOKED_AHEAD, WakeCause, WakeWhy,
    address, addresses, chaser_at, message_id, next,
};
use crate::session::Watched;
use crate::{CmdError, Session};

/// How much earlier than a loop was made mail may say it came and still count for it (the
/// server's clock and this computer's differ).
pub(super) const LEEWAY: i64 = 600;
/// How long past its time a held message may be missing from the Outbox, with no word of it,
/// before the loop asks the person whether it went.
const UNKNOWN_AFTER: i64 = 3_600;
/// What a loop's history says of a message the person sent in its conversation themselves.
pub(super) const SENT_BY_PERSON: &str = "sent by the person";
/// What the person is told of such a message.
pub(super) const UNKNOWN: &str = "not known whether its message went: look in Sent";
/// What, in a loop's timeline, asked the agent to work on it: a reply, its wake time, the
/// person reopening or resuming it, or declining what it would send.
const WAKE_ASKED: [EventKind; 5] = [EventKind::Reply, EventKind::Woke, EventKind::Reopened, EventKind::Resumed, EventKind::Declined];

/// Whether `a` and `b` are one Message-ID, brackets or not.
pub(super) fn same_id(a: &str, b: &str) -> bool {
    let a = norm_id(a);
    !a.is_empty() && a == norm_id(b)
}

/// Whether Message-ID `id` is in a conversation `item` follows, or one of its own sends.
pub(super) fn names(item: &LoopItem, id: &str) -> bool {
    item.threads.iter().any(|t| same_id(&t.root_id, id) || t.ids.iter().any(|i| same_id(i, id)))
        || item.sends.iter().any(|s| same_id(&s.message_id, id))
}

/// Who `item` waits on: the people on the other side, those approved, those it sent to.
fn waits_on(item: &LoopItem) -> HashSet<String> {
    let approved = item.approval.iter().flat_map(|a| a.recipients.iter());
    let sent = item.sends.iter().flat_map(|s| s.recipients.iter().map(|r| &r.addr));
    item.people.iter().chain(approved).chain(sent).cloned().collect()
}

/// `id` added to `item`'s own conversation (its first), the newest [`THREAD_IDS_MOST`] kept.
fn add_to_thread(item: &mut LoopItem, id: &str) {
    let Some(id) = message_id(id) else { return };
    if let Some(t) = item.threads.first_mut() {
        if !t.ids.contains(&id) {
            t.ids.push(id);
        }
        let over = t.ids.len().saturating_sub(THREAD_IDS_MOST);
        t.ids.drain(..over);
    }
}

/// The Message-IDs `m` names: its `In-Reply-To` and `References`.
fn named_by(m: &Summary) -> impl Iterator<Item = &str> {
    std::iter::once(m.in_reply_to.as_str()).chain(m.references.iter().map(String::as_str)).map(str::trim).filter(|id| !id.is_empty())
}

/// The open loops of `account`, as they are now.
fn open_of(s: &mut Session, account: &str) -> Vec<LoopItem> {
    s.loop_items().iter().filter(|l| l.account == account && !l.state.closed()).cloned().collect()
}

/// Whether message `id` names a message of the conversation `item`'s approval covers.
fn in_approved(item: &LoopItem, id: &str) -> bool {
    item.approval.as_ref().is_some_and(|a| a.thread_ids.iter().any(|t| same_id(t, id)))
}

impl Session {
    /// `trigger` happened to loop `id`: kept, and the agent woken for `cause` (pointed at
    /// `messages`, their keys' ids) when the state machine says.
    pub(crate) fn loop_trigger(&mut self, id: &str, trigger: Trigger, cause: WakeCause, messages: Vec<String>) -> Result<Step, CmdError> {
        self.loop_trigger_then(id, trigger, cause, messages, |_| {})
    }

    /// [`Session::loop_trigger`], `then` changing the loop after it further, kept as one change.
    /// Replies that came while its message was held, taken now ([`LoopItem::replies_waiting`]):
    /// the agent is woken for them, as a reply's wake, pointed at them.
    pub(crate) fn loop_trigger_then(
        &mut self,
        id: &str,
        trigger: Trigger,
        cause: WakeCause,
        messages: Vec<String>,
        then: impl FnOnce(&mut LoopItem),
    ) -> Result<Step, CmdError> {
        let waiting = self.loop_item(id)?.replies_waiting;
        let step = self.loop_step_then(id, trigger, then)?;
        if step.wake_agent {
            if !waiting.is_empty() && step.item.replies_waiting.is_empty() {
                let keys = waiting.into_iter().filter(|k| MessageKey::from_id(k).is_some()).collect();
                self.loop_wake_ask(id, WakeCause::Reply, keys);
            } else {
                self.loop_wake_ask(id, cause, messages);
            }
        }
        Ok(step)
    }

    /// `trigger` happened to `item` as changed here (a send's recipients, an id added): kept at
    /// once, the entries it added to the timeline about `message` where they name none; the
    /// agent woken for `cause` when the state machine says.
    pub(super) fn loop_apply(&mut self, item: LoopItem, trigger: Trigger, cause: WakeCause, message: Option<&str>) -> Result<Step, CmdError> {
        let last = item.timeline.last().cloned();
        let mut step = next(&item, trigger, self.clock.now).map_err(|e| CmdError::Disabled(e.to_string()))?;
        if let Some(message) = message.and_then(message_id) {
            let from = last.and_then(|l| step.item.timeline.iter().rposition(|e| *e == l)).map_or(0, |at| at.saturating_add(1));
            for e in step.item.timeline.iter_mut().skip(from).filter(|e| e.message.is_none()) {
                e.message = Some(message.clone());
            }
        }
        self.loop_put(step.item.clone())?;
        if step.wake_agent {
            self.loop_wake_ask(&step.item.id, cause, Vec::new());
        }
        Ok(step)
    }

    /// A folder of `account` changed: in its Sent folder, the person's own messages in a loop's
    /// conversation, and the copies of held messages that went; in a folder mail is read in,
    /// replies, someone else writing, and delivery and read reports.
    pub(crate) fn loops_folder_changed(&mut self, account: &str, folder: &str) {
        if self.loops_locked() || !self.loop_items().iter().any(|l| l.account == account && !l.state.closed()) {
            return;
        }
        // The account's own folders: not a colleague's mailbox opened in it.
        match self.folder(account, folder).filter(|f| f.mailbox.is_none()).map(|f| f.role) {
            Some(FolderRole::Sent) => self.loops_sent_folder(account, folder),
            Some(FolderRole::Drafts | FolderRole::Trash | FolderRole::Junk) | None => {}
            Some(_) => {
                self.loops_replies(account, folder);
                self.loops_reports_arrived(account, folder);
            }
        }
    }

    /// What's looked for in mail of `loops`.
    fn loops_watched(&self, loops: &[LoopItem]) -> Watched {
        let mut ids = HashSet::new();
        for l in loops {
            let thread = l.threads.iter().flat_map(|t| std::iter::once(&t.root_id).chain(&t.ids));
            for id in thread.chain(l.sends.iter().map(|s| &s.message_id)).filter(|id| !id.is_empty()) {
                // As kept, and with brackets and without: a summary may say either.
                let bare = norm_id(id);
                ids.insert(id.trim().to_string());
                ids.insert(format!("<{bare}>"));
                ids.insert(bare);
            }
        }
        Watched {
            ids,
            subjects: loops.iter().flat_map(|l| l.threads.iter().map(|t| t.subject_key.clone())).filter(|k| !k.is_empty()).collect(),
            sent_to: loops.iter().flat_map(waits_on).collect(),
            mine: self.my_addresses().into_iter().map(|a| a.to_ascii_lowercase()).collect(),
        }
    }

    /// The replies in `account`'s `folder` to its open loops, oldest first, each told the loop
    /// it's in once: from one the loop waits on, a reply; from anyone else, someone else wrote.
    fn loops_replies(&mut self, account: &str, folder: &str) {
        let open = open_of(self, account);
        let watched = self.loops_watched(&open);
        let oldest = open.iter().map(|l| l.created).min().unwrap_or(0).saturating_sub(LEEWAY);
        let mut found: Vec<(MessageKey, String, i64, Vec<String>, Option<(String, String)>, String)> = self
            .folder_state(account, folder)
            .messages
            .iter()
            .filter(|m| !m.flags.deleted && m.when() >= oldest)
            .filter_map(|m| watched.reply(m).map(|r| (m.key.clone(), r, m.from.email.trim().to_ascii_lowercase())))
            .filter_map(|(key, r, from)| message_id(&r.id).map(|id| (key, id, r.when, r.names, r.subject_from, from)))
            .collect();
        found.sort_by_key(|f| f.2);
        for (key, id, when, named, subject_from, from) in found {
            for l in open.iter().map(|l| l.id.clone()) {
                let Ok(item) = self.loop_item(&l) else { continue };
                let by_name = named.iter().any(|n| names(&item, n));
                let by_subject = subject_from
                    .as_ref()
                    .is_some_and(|(subject, f)| item.threads.iter().any(|t| t.subject_key == *subject) && waits_on(&item).contains(f));
                if item.state.closed() || when < item.created.saturating_sub(LEEWAY) || !(by_name || by_subject) || names(&item, &id) {
                    continue;
                }
                let approved = named.iter().any(|n| in_approved(&item, n));
                if let Err(e) = self.loop_reply(item, &key, &id, &from, approved) {
                    log::warn!("an open loop couldn't take a reply: {e}");
                }
            }
        }
    }

    /// Message `id` (`key`) from `from` in `item`'s conversation; `approved`, it answers a
    /// message of the conversation the person approved.
    fn loop_reply(&mut self, mut item: LoopItem, key: &MessageKey, id: &str, from: &str, approved: bool) -> Result<(), CmdError> {
        let waited_on = waits_on(&item).contains(from);
        add_to_thread(&mut item, id);
        // An approved recipient's answer in the approved conversation is in it: the agent may
        // answer it, and read it, within the approval (owner decisions 1 and 5).
        if let Some(a) = item.approval.as_mut().filter(|a| approved && a.recipients.contains(from))
            && let Some(id) = message_id(id)
        {
            a.thread_ids.insert(id);
            *a = std::mem::take(a).sound();
        }
        if waited_on {
            let now = self.clock.now;
            for r in item.sends.iter_mut().flat_map(|s| s.recipients.iter_mut()).filter(|r| r.addr == from) {
                r.replied_at.get_or_insert(now);
            }
        }
        let trigger = if waited_on {
            Trigger::Reply { message: id.to_string(), key: Some(key.to_id()) }
        } else {
            Trigger::Stranger { message: id.to_string() }
        };
        let loop_id = item.id.clone();
        let step = self.loop_apply(item, trigger, WakeCause::Reply, None)?;
        // Its message held: one the agent wrote under the approval, without this reply, is taken
        // back, and the agent works on the reply instead. One the person approved goes as they
        // approved it (as does one on its way already), and the reply is worked on once it has.
        if waited_on && matches!(step.item.state, LoopState::Sending { .. }) {
            self.loop_withdraw(&loop_id);
            return Ok(());
        }
        // Woken, it's pointed at the reply (its wake asked for already takes it). Drafting or
        // replied, the agent's work on the loop isn't settled, and nothing else would work on
        // this reply: woken for it too. A wake waiting its turn takes it along; one running was
        // told the loop as it stood before the reply came (and may end waiting), so another
        // follows it.
        if step.wake_agent || (waited_on && unsettled(&step.item)) {
            self.loop_wake_ask(&loop_id, WakeCause::Reply, vec![key.to_id()]);
        }
        // Someone else wrote: the loop waits for the person, and the agent isn't woken for it (an
        // injection guard), nor by a wake asked for before that hasn't begun.
        if !waited_on && matches!(step.item.state, LoopState::Escalated { .. }) {
            self.loops.wakes.waiting.retain(|w| w.loop_id != loop_id);
        }
        Ok(())
    }

    /// Loop `id`'s held message taken back for a reply that came, when it's the agent's own
    /// (sent under the approval, unasked) and still waits in the Outbox: what it used of the
    /// approval and the limits given back, and the agent woken for the reply.
    fn loop_withdraw(&mut self, id: &str) {
        let Ok(item) = self.loop_item(id) else { return };
        let Some(send) = item.sends.last().filter(|x| x.by == SentBy::Agent && x.counted).cloned() else { return };
        let Some(outbox) = send.outbox else { return };
        if !self.loop_holds_one(&item) {
            return;
        }
        if let Err(e) = self.unsend_tracked(&item.account, outbox) {
            log::debug!("an open loop's held message couldn't be taken back for a reply: {e}");
            return;
        }
        let result = self.loop_trigger_then(id, Trigger::Withdrawn, WakeCause::Reply, Vec::new(), |l| super::approving::forget_send(l, &send));
        if let Err(e) = result {
            log::warn!("an open loop couldn't take that its message was taken back: {e}");
        }
    }

    /// `account`'s Sent `folder` changed: the copy of a loop's held message there says it went;
    /// the person's own message in a loop's conversation is recorded as theirs (it uses up none
    /// of what the agent was approved to send).
    fn loops_sent_folder(&mut self, account: &str, folder: &str) {
        let open = open_of(self, account);
        let oldest = open.iter().map(|l| l.created).min().unwrap_or(0).saturating_sub(LEEWAY);
        let mut copies: Vec<SharedSummary> =
            self.folder_state(account, folder).messages.iter().filter(|m| !m.flags.deleted && m.when() >= oldest).cloned().collect();
        copies.sort_by_key(|m| m.when());
        for m in copies {
            let Some(id) = message_id(&m.message_id) else { continue };
            for l in open.iter().map(|l| l.id.clone()) {
                let Ok(item) = self.loop_item(&l) else { continue };
                let result = if matches!(item.state, LoopState::Sending { .. })
                    && item.sends.last().is_some_and(|s| s.by == SentBy::Agent && same_id(&s.message_id, &id))
                {
                    self.loop_trigger(&l, Trigger::Sent, WakeCause::Reply, Vec::new()).map(drop)
                } else if !item.state.closed()
                    && !names(&item, &id)
                    && m.when() >= item.created.saturating_sub(LEEWAY)
                    && named_by(&m).any(|n| names(&item, n))
                {
                    self.loop_person_sent(item, &m, &id)
                } else {
                    Ok(())
                };
                if let Err(e) = result {
                    log::warn!("an open loop couldn't take what's in Sent: {e}");
                }
            }
        }
    }

    /// The person's own message `m` (Message-ID `id`) in `item`'s conversation, recorded.
    fn loop_person_sent(&mut self, mut item: LoopItem, m: &Summary, id: &str) -> Result<(), CmdError> {
        let to = m.to.iter().chain(&m.cc).map(|a| a.email.as_str());
        let recipients = addresses(to, super::PEOPLE_MOST).into_iter().map(|addr| RcptState { addr, ..RcptState::default() }).collect();
        let at = if m.date > 0 { m.date } else { m.when() };
        item.sends.push(LoopSend { message_id: id.to_string(), at, by: SentBy::Person, recipients, ..LoopSend::default() });
        let over = item.sends.len().saturating_sub(super::SENDS_MOST);
        item.sends.drain(..over);
        add_to_thread(&mut item, id);
        item.noted(LoopEvent { at: self.clock.now, kind: EventKind::Sent, text: SENT_BY_PERSON.into(), message: Some(id.to_string()), chat: None });
        item.updated = self.clock.now;
        self.loop_put(item)
    }

    /// Loop `account`'s open loop whose held message is the one `compose` made (its Outbox
    /// item's id): its id.
    fn loop_holding(&mut self, account: &str, compose: u64) -> Option<String> {
        if compose == 0 {
            return None;
        }
        self.loop_items()
            .iter()
            .find(|l| {
                l.account == account
                    && matches!(l.state, LoopState::Sending { .. })
                    && l.sends.last().is_some_and(|s| s.by == SentBy::Agent && s.compose_id == compose)
            })
            .map(|l| l.id.clone())
    }

    /// Message `id` of `account`'s went ([`mailcraft_model::Event::Sent`]): a loop holding it
    /// has sent it.
    pub(crate) fn loops_sent(&mut self, account: &str, id: u64) {
        if let Some(l) = self.loop_holding(account, id)
            && let Err(e) = self.loop_trigger(&l, Trigger::Sent, WakeCause::Reply, Vec::new())
        {
            log::warn!("an open loop couldn't take that its message went: {e}");
        }
    }

    /// Message `id` of `account`'s was refused for good ([`mailcraft_model::Event::SendFailed`]):
    /// a loop holding it asks the person.
    pub(crate) fn loops_send_failed(&mut self, account: &str, id: u64, error: &str) {
        if let Some(l) = self.loop_holding(account, id)
            && let Err(e) = self.loop_trigger(&l, Trigger::SendFailed { why: error.to_string() }, WakeCause::Reply, Vec::new())
        {
            log::warn!("an open loop couldn't take that its message was refused: {e}");
        }
    }

    /// Message `id` of `account`'s couldn't go yet ([`mailcraft_model::Event::Queued`]): a loop
    /// holding it notes why, once for each reason.
    pub(crate) fn loops_queued(&mut self, account: &str, id: u64, error: &str) {
        let Some(l) = self.loop_holding(account, id) else { return };
        let Ok(mut item) = self.loop_item(&l) else { return };
        let text = super::cut(&format!("not sent yet: {error}"), super::EVENT_TEXT_MOST);
        if item.timeline.last().is_some_and(|e| e.kind == EventKind::Queued && e.text == text) {
            return;
        }
        item.noted(LoopEvent { at: self.clock.now, kind: EventKind::Queued, text, ..LoopEvent::default() });
        item.updated = self.clock.now;
        if let Err(e) = self.loop_put(item) {
            log::warn!("an open loop couldn't note its message is waiting: {e}");
        }
    }

    /// What waits for its time ([`Session::tick`]): wake times come (a chaser put off to the
    /// working hours, a day after the loop last wrote), held messages no word came of, wakes
    /// MailCraft closed on, and the agent's wakes begun and ended. Cheap when none is due.
    pub(crate) fn loops_due(&mut self) {
        if self.loops_locked() {
            return;
        }
        self.loops_restarted();
        let now = self.clock.now;
        let due: Vec<LoopItem> = self
            .loop_items()
            .iter()
            .filter(|l| !l.state.closed() && !l.paused && l.wake.is_some_and(|w| w.at <= now))
            .filter(|l| {
                l.state.waits_for_reply() || matches!(l.state, LoopState::Escalated { .. }) && (1..super::FAILED_WAKES_MOST).contains(&l.failed_wakes)
            })
            .cloned()
            .collect();
        for item in due {
            if let Err(e) = self.loop_wake_due(item) {
                log::warn!("an open loop's wake time couldn't be taken: {e}");
            }
        }
        self.loops_held_unknown();
        self.loop_wakes_run();
    }

    /// `item`'s wake time came: a chaser put off till it may go, else woken.
    fn loop_wake_due(&mut self, mut item: LoopItem) -> Result<(), CmdError> {
        let Some(wake) = item.wake else { return Ok(()) };
        let now = self.clock.now;
        if item.agent_works() && item.state.waits_for_reply() && wake.why != WakeWhy::Retry {
            let last = item.sends.iter().map(|s| s.at).max();
            let periods = self.work_periods();
            let clock = self.clock;
            let spans = mailcraft_model::pim::work_hours::work_spans(&periods, now, now.saturating_add(WORK_LOOKED_AHEAD), |t| clock.offset_at(t));
            let at = chaser_at(wake.at, last, &spans);
            if at > now {
                item.wake = Some(super::Wake { at, ..wake });
                return self.loop_put(item);
            }
        }
        let cause = match wake.why {
            WakeWhy::Date => WakeCause::Date,
            WakeWhy::NoReplyBy => WakeCause::NoReplyBy,
            WakeWhy::Retry => WakeCause::Retry { by_mail: wake.by_mail },
        };
        self.loop_trigger(&item.id, Trigger::WakeDue, cause, Vec::new()).map(drop)
    }

    /// Loops holding a message an hour past its time that the Outbox no longer has, and no word
    /// came of (MailCraft closed as it went, or it was deleted there): its copy in Sent says it
    /// went; else the person is asked.
    fn loops_held_unknown(&mut self) {
        let now = self.clock.now;
        let held: Vec<(String, String, u64, String)> = self
            .loop_items()
            .iter()
            .filter_map(|l| match l.state {
                LoopState::Sending { until, .. } if now >= until.saturating_add(UNKNOWN_AFTER) => {
                    l.sends.last().map(|s| (l.id.clone(), l.account.clone(), s.compose_id, s.message_id.clone()))
                }
                _ => None,
            })
            .collect();
        for (l, account, compose, id) in held {
            if self.outbox.iter().any(|(a, i)| *a == account && i.id == compose) {
                continue;
            }
            let trigger = if self.loop_copy_in_sent(&account, &id) { Trigger::Sent } else { Trigger::Escalate { why: UNKNOWN.into() } };
            if let Err(e) = self.loop_trigger(&l, trigger, WakeCause::Reply, Vec::new()) {
                log::warn!("an open loop's held message couldn't be settled: {e}");
            }
        }
    }

    /// Whether `account`'s Sent folders hold the message with Message-ID `id`.
    pub(super) fn loop_copy_in_sent(&mut self, account: &str, id: &str) -> bool {
        let sent: Vec<String> = self
            .account(account)
            .map(|a| a.folders.iter().filter(|f| f.selectable && f.mailbox.is_none() && f.role == FolderRole::Sent).map(|f| f.path.clone()).collect())
            .unwrap_or_default();
        sent.iter().any(|f| self.folder_state(account, f).messages.iter().any(|m| !m.flags.deleted && same_id(&m.message_id, id)))
    }

    /// Once a run: loops the agent was to work on when MailCraft closed (drafting, or replied
    /// to) are woken again: their last wake was cut short mid-answer, or one was asked for since
    /// it began and never began (wakes wait their turn in memory, and a reply's would be lost).
    fn loops_restarted(&mut self) {
        if self.loops.restarted {
            return;
        }
        self.loops.restarted = true;
        // One this run asked a wake for already (mail come before the first tick) has it.
        let wakes = &self.loops.wakes;
        let open: Vec<LoopItem> = self.loops.items.iter().filter(|l| unsettled(l) && !wakes.busy(&l.id)).cloned().collect();
        for item in open {
            let last = item.chats.last();
            let cut = last.is_some_and(|c| self.assistant_cut_short(c));
            let begun = last.and_then(|c| self.assistant_begun_at(c));
            let since = |e: &&LoopEvent| WAKE_ASKED.contains(&e.kind) && begun.is_none_or(|b| e.at > b);
            let never_begun: Vec<&LoopEvent> = item.timeline.iter().filter(since).collect();
            if !cut && never_begun.is_empty() {
                continue;
            }
            // By mail when what it's to work on is a reply's, or the run cut short was mail's.
            let by_mail = item.state == LoopState::Replied
                || never_begun.iter().any(|e| e.kind == EventKind::Reply)
                || (cut && last.is_some_and(|c| self.assistant_by_mail(c)));
            self.loop_wake_ask(&item.id, WakeCause::Restarted { by_mail }, Vec::new());
        }
    }
}

/// An address as a report names its recipient (`rfc822;dana@client.example`), as loops keep it.
pub(super) fn report_address(raw: &str) -> Option<String> {
    address(raw.split_once(';').map_or(raw, |(_, a)| a).trim().trim_start_matches('<').trim_end_matches('>'))
}
