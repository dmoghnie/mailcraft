//! The agent's messages in an open loop (owner decisions 1, 5 and 8). Each goes the way the
//! person's do, through the Outbox, never opened in the window: held there for the minutes AI
//! settings say (5 unless chosen, 1 to 60), so it can be cancelled before it goes; a chaser (a
//! second message with no reply since the last) waits on for the person's work hours. Each asks
//! the servers on its way for delivery reports (DSN); a read receipt (MDN) only where the person
//! asked for them in approving the conversation.
//!
//! The gate (`mailcraft_model::loops::gate`) decides whether it goes without asking: inside the
//! conversation's thread approval it does, and anything else (the first message, new recipients,
//! another conversation, past the count, a mail-woken run that read other mail) is proposed for
//! the person to approve. The outbound limits are counted from the loops' own send records,
//! which are kept, so they hold across restarts. A loop holds one message at a time: another
//! waits until it has gone or been cancelled.

use mailcraft_mime::ReplyMode;
use mailcraft_model::{DsnAsk, EmailAddress, FolderRole, MessageKey, SharedSummary, addr};

use super::{
    Asked, Context, EventKind, LOOP_BODY_MOST, LOOP_SUBJECT_MOST, Limits, LoopItem, LoopOutgoing, LoopSend, LoopState, Outgoing, PEOPLE_MOST,
    RcptState, Refused, Run, SentBy, ThreadRef, Trigger, Verdict, Why, addresses, gate, next, subject_key, used,
};
use crate::{CmdError, Compose, SendCheck, Session};
use mailcraft_model::loops::reasons::{CHECK_EXPOSED, CHECK_LOOKALIKE, CHECK_NO_ATTACHMENT, fill};

/// How far ahead a chaser looks for the next work hours: past a week's.
const WORK_AHEAD: i64 = 8 * 86_400;
/// The References a loop's message carries at most: the newest.
const REFERENCES_MOST: usize = 20;
/// The folders the message a loop's answers is looked for in, when the agent doesn't name it.
const LOOKED_IN: [FolderRole; 3] = [FolderRole::Inbox, FolderRole::Sent, FolderRole::Archive];

/// Who asks to send: the chat and tool call it's asked in (where it's proposed, if it's asked),
/// and what that run did ([`Session::loop_run_of`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asker {
    pub chat: String,
    pub call: String,
    pub run: Run,
}

/// What came of a message the agent asked to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoopSent {
    /// Held in the Outbox until `until`, when it goes unless it's cancelled.
    Held { message_id: String, until: i64 },
    /// Proposed for the person to approve, for this reason.
    Asked(Why),
}

/// A loop's message made ready to go: its compose (never opened), and what the gate weighs.
pub(crate) struct Prepared {
    pub(crate) compose: Compose,
    pub(crate) outgoing: Outgoing,
    /// What the checks before sending found, said.
    pub(crate) checks: Vec<String>,
    /// The Message-IDs of the conversation it goes in: what it answers, and its References.
    pub(crate) answers: Vec<String>,
    pub(crate) subject_key: String,
    /// Whom the conversation it answers gives it (in lower case): the sender it answers, or the
    /// recipients of its own message it follows up. None when it begins a conversation.
    pub(crate) inherited: Vec<String>,
}

/// When a loop's message asked for now would leave the Outbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Release {
    /// When it goes, unless it's cancelled first (Unix seconds).
    pub at: i64,
    /// The hold alone would have ended sooner: a chaser, it waits on for the person's work hours.
    pub work_hours: bool,
}

/// What a check before sending found, as the gate says it to the person and the agent.
fn check_said(c: &SendCheck) -> String {
    match c {
        SendCheck::Lookalike { address, like } => fill(CHECK_LOOKALIKE, &[("address", address), ("like", like)]),
        SendCheck::Exposed { count } => fill(CHECK_EXPOSED, &[("count", &count.to_string())]),
        SendCheck::NoAttachment { word } => fill(CHECK_NO_ATTACHMENT, &[("word", word)]),
    }
}

/// Addresses written for a field: each read, none refused.
fn field(list: &[String], name: &str) -> Result<Vec<EmailAddress>, CmdError> {
    if list.len() > PEOPLE_MOST {
        return Err(CmdError::Params(format!("`{name}`: at most {PEOPLE_MOST} addresses")));
    }
    let joined = list.iter().map(|a| a.trim()).filter(|a| !a.is_empty()).collect::<Vec<_>>().join(", ");
    addr::parse_list(&joined).map_err(|bad| CmdError::Params(format!("`{name}`: not an email address: {bad}")))
}

/// `subject` as an answer's: `Re: ` before it, unless it has one.
fn answer_subject(subject: &str) -> String {
    if subject.trim_start().to_ascii_lowercase().starts_with("re:") { subject.to_string() } else { format!("Re: {subject}") }
}

/// Whether the loop's next message is a chaser: it sent one before, and no reply came since.
pub(crate) fn chaser(item: &LoopItem) -> bool {
    let Some(last) = item.sends.iter().map(|s| s.at).max() else { return false };
    !item.timeline.iter().any(|e| e.kind == EventKind::Reply && e.at >= last)
}

/// The newest `most` of `ids`, each once, in order.
fn newest(ids: impl IntoIterator<Item = String>, most: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in ids.into_iter().map(|i| i.trim().to_string()).filter(|i| !i.is_empty()) {
        out.retain(|o| *o != id);
        out.push(id);
    }
    let over = out.len().saturating_sub(most);
    out.drain(..over);
    out
}

/// What a loop's message answers, and who and what it says by default.
struct Answering {
    in_reply_to: String,
    references: Vec<String>,
    subject: Option<String>,
    to: Vec<EmailAddress>,
    cc: Vec<EmailAddress>,
    source: Option<MessageKey>,
}

impl Session {
    /// The message `out` answers, as the agent named it or, unnamed, the newest of the loop's
    /// conversation found in its account's Inbox, Sent and Archive.
    fn loop_answered(&mut self, item: &LoopItem, out: &LoopOutgoing) -> Result<Option<SharedSummary>, CmdError> {
        if let Some(id) = &out.reply_to {
            let key = MessageKey::from_id(id).ok_or_else(|| CmdError::Params("`reply_to`: a message's id".into()))?;
            if key.account != item.account {
                return Err(CmdError::Params("`reply_to`: a message of the loop's own account".into()));
            }
            return self.shared_of(&key).map(Some).ok_or_else(|| CmdError::Params("`reply_to`: there's no such message (any more)".into()));
        }
        let ids: Vec<&str> = item
            .threads
            .iter()
            .flat_map(|t| std::iter::once(t.root_id.as_str()).chain(t.ids.iter().map(String::as_str)))
            .chain(item.sends.iter().map(|s| s.message_id.as_str()))
            .filter(|i| !i.is_empty())
            .collect();
        if ids.is_empty() {
            return Ok(None);
        }
        let Some(a) = self.account(&item.account) else { return Ok(None) };
        let folders: Vec<String> = LOOKED_IN.iter().filter_map(|r| a.folder(*r).map(|f| f.path.clone())).collect();
        let mut best: Option<SharedSummary> = None;
        for folder in folders {
            let found = self
                .folder_state(&item.account, &folder)
                .messages
                .iter()
                .filter(|m| ids.contains(&m.message_id.as_str()))
                .max_by_key(|m| m.date)
                .cloned();
            if let Some(m) = found.filter(|m| best.as_ref().is_none_or(|b| m.date > b.date)) {
                best = Some(m);
            }
        }
        Ok(best)
    }

    /// What `out` answers in `item`, and whom it goes to and what it's called unless it says.
    fn loop_answering(&mut self, item: &LoopItem, out: &LoopOutgoing) -> Result<Answering, CmdError> {
        if let Some(m) = self.loop_answered(item, out)? {
            let own = |s: &Self, a: &EmailAddress| s.is_own_address(&item.account, &a.email);
            // Its own message is followed up to whom it went; another's answered to its sender.
            let (to, cc) = if own(self, &m.from) {
                (m.to.iter().filter(|a| !own(self, a)).cloned().collect(), m.cc.iter().filter(|a| !own(self, a)).cloned().collect())
            } else {
                (vec![m.from.clone()], Vec::new())
            };
            let references = newest(m.references.iter().cloned().chain([m.message_id.clone()]), REFERENCES_MOST);
            return Ok(Answering {
                in_reply_to: m.message_id.clone(),
                references,
                subject: Some(answer_subject(&m.subject)),
                to,
                cc,
                source: Some(m.key.clone()),
            });
        }
        // The loop's own last message, not listed yet: followed up to whom it went.
        if let Some(last) = item.sends.last().filter(|s| !s.message_id.is_empty()) {
            let thread = item.threads.first().map(|t| t.ids.clone()).unwrap_or_default();
            let to = last.recipients.iter().filter_map(|r| addr::parse_list(&r.addr).ok()).flatten().collect();
            return Ok(Answering {
                in_reply_to: last.message_id.clone(),
                references: newest(thread.into_iter().chain([last.message_id.clone()]), REFERENCES_MOST),
                subject: Some(&last.subject).filter(|s| !s.trim().is_empty()).map(|s| answer_subject(s)),
                to,
                cc: Vec::new(),
                source: None,
            });
        }
        Ok(Answering { in_reply_to: String::new(), references: Vec::new(), subject: None, to: Vec::new(), cc: Vec::new(), source: None })
    }

    /// `out` written as the message it is, from `item`'s account and address, held until it may
    /// go; asking for delivery reports, and for read receipts when `receipts`.
    pub(crate) fn loop_prepare(&mut self, item: &LoopItem, out: &LoopOutgoing, receipts: bool) -> Result<Prepared, CmdError> {
        if out.body.trim().is_empty() {
            return Err(CmdError::Params("`body` is required".into()));
        }
        if out.body.len() > LOOP_BODY_MOST {
            return Err(CmdError::Params("`body` is too long for a message".into()));
        }
        if out.subject.as_ref().is_some_and(|s| s.chars().count() > LOOP_SUBJECT_MOST) {
            return Err(CmdError::Params(format!("`subject`: at most {LOOP_SUBJECT_MOST} characters")));
        }
        self.can_send(&item.account)?;
        let (to, cc) = (field(&out.to, "to")?, field(&out.cc, "cc")?);
        let answering = self.loop_answering(item, out)?;
        let inherited = addresses(answering.to.iter().chain(&answering.cc).map(|a| a.email.as_str()), PEOPLE_MOST);
        let to = if to.is_empty() { answering.to } else { to };
        let cc = if out.to.is_empty() && out.cc.is_empty() { answering.cc } else { cc };
        if to.is_empty() && cc.is_empty() {
            return Err(CmdError::Params("`to`: whom it goes to".into()));
        }
        let given = out.subject.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let subject = given.or(answering.subject).ok_or_else(|| CmdError::Params("`subject` is required for a first message".into()))?;
        let from = self.account(&item.account).map(|a| a.config.sender(&item.from).email).unwrap_or_default();
        let reply = !answering.in_reply_to.is_empty();
        let signature = Self::signature_text(self.signature_for(&item.account, &from, reply).as_ref(), self.prefs.signature_line);
        let text = out.body.trim_end();
        let body = if signature.trim().is_empty() { format!("{text}\n") } else { format!("{text}\n\n{signature}") };
        let mut answers = answering.references.clone();
        if reply && !answers.contains(&answering.in_reply_to) {
            answers.push(answering.in_reply_to.clone());
        }
        let compose = Compose {
            id: self.fresh_id(),
            account: item.account.clone(),
            from: from.clone(),
            to: addr::format_field(&to),
            cc: addr::format_field(&cc),
            subject: subject.clone(),
            body,
            signature,
            plain: true,
            in_reply_to: answering.in_reply_to.clone(),
            references: answering.references,
            mode: answering.source.as_ref().map(|_| ReplyMode::Reply),
            source: answering.source,
            read_receipt: receipts,
            dsn: Some(DsnAsk { envid: format!("mc.{}.{:08x}", item.id, self.random() & 0xffff_ffff), success: true, ret_headers: true }),
            send_after: Some(self.loop_hold_until(item)),
            attachments: out
                .files
                .iter()
                .map(|f| mailcraft_mime::OutAttachment {
                    name: f.name.clone(),
                    mime: f.mime.clone(),
                    data: f.data.clone(),
                    content_id: String::new(),
                })
                .collect(),
            ..Compose::default()
        };
        let (d, found) = self.tracked_draft(&compose)?;
        let checks = found.iter().map(check_said).collect();
        let outgoing = Outgoing {
            account: item.account.clone(),
            from,
            to: d.to.iter().map(|a| a.email.clone()).collect(),
            cc: d.cc.iter().map(|a| a.email.clone()).collect(),
            bcc: d.bcc.iter().map(|a| a.email.clone()).collect(),
            attachments: d.attachments.len(),
            in_reply_to: Some(answering.in_reply_to).filter(|i| !i.is_empty()),
        };
        Ok(Prepared { compose, outgoing, checks, answers, subject_key: subject_key(&subject), inherited })
    }

    /// When a message of `item` asked for now goes: after the hold AI settings give; a chaser not
    /// before the person's next work hours.
    pub(crate) fn loop_hold_until(&self, item: &LoopItem) -> i64 {
        let at = self.clock.now.saturating_add(self.prefs.ai.agent_send_hold());
        if !chaser(item) {
            return at;
        }
        let spans = self.work_spans(at, at.saturating_add(WORK_AHEAD));
        spans.iter().find(|(_, end)| *end > at).map_or(at, |(start, _)| (*start).max(at))
    }

    /// When a message of `item` approved now would leave the Outbox, for its card to say before
    /// the person approves it: what [`Session::loop_hold_until`] gives, and whether that's later
    /// than the hold alone (a chaser waiting for work hours).
    pub fn loop_release(&self, item: &LoopItem) -> Release {
        let at = self.loop_hold_until(item);
        Release { at, work_hours: at > self.clock.now.saturating_add(self.prefs.ai.agent_send_hold()) }
    }

    /// Whether a message of `item` still waits in the Outbox.
    pub(crate) fn loop_holds_one(&self, item: &LoopItem) -> bool {
        let Some(store) = &self.store else { return false };
        let held: Vec<u64> = store.outbox(&item.account).iter().map(|i| i.id).collect();
        item.sends.iter().any(|s| s.outbox.is_some_and(|o| held.contains(&o)))
    }

    /// The agent asks to send `out` in its loop, as `asker`: held in the Outbox when the gate lets
    /// it go without asking, else proposed (the loop waits for the person's approval). Refused
    /// while the loop is closed, waits for the person, or holds a message already.
    pub fn loop_send(&mut self, out: &LoopOutgoing, asker: &Asker) -> Result<LoopSent, CmdError> {
        let item = self.loop_item(&out.loop_id)?;
        self.loops_writable()?;
        if self.loop_holds_one(&item) {
            return Err(CmdError::Disabled(Refused::Held.to_string()));
        }
        let receipts = item.approval.as_ref().is_some_and(|a| a.receipts);
        let prepared = self.loop_prepare(&item, out, receipts)?;
        let now = self.clock.now;
        // Counted when it goes, among what goes about then: a chaser held over a weekend goes
        // with every other held till Monday.
        let goes = prepared.compose.send_after.unwrap_or(now);
        let counted = used(self.loop_items(), &item.account, goes);
        let cx = Context {
            now,
            limits: Limits::default(),
            used: &counted,
            sending_paused: self.prefs.ai.agent_sending_paused,
            send_checks: &prepared.checks,
            run: asker.run,
        };
        match gate(&item, &prepared.outgoing, &cx) {
            Verdict::Send => {
                let (message_id, until) = self.loop_go(&item, prepared, true)?;
                Ok(LoopSent::Held { message_id, until })
            }
            Verdict::Ask(why @ (Why::Closed | Why::Busy)) => Err(CmdError::Disabled(why.said())),
            Verdict::Ask(why) => {
                let said = why.said();
                // As it would go, for the window to show it without the chat it's in.
                let shown = Asked {
                    to: prepared.outgoing.to.clone(),
                    cc: prepared.outgoing.cc.clone(),
                    subject: prepared.compose.subject.clone(),
                    body: out.body.trim().to_string(),
                    why: said.clone(),
                    files: out.files.iter().map(|f| f.name.clone()).collect(),
                    checks: prepared.checks.clone(),
                    bcc: prepared.outgoing.bcc.clone(),
                    signature: prepared.compose.signature.clone(),
                }
                .sound();
                let asked = Trigger::Asked { chat: asker.chat.clone(), call: asker.call.clone() };
                self.loop_step_then(&item.id, asked, |l| {
                    if let Some(e) = l.timeline.last_mut() {
                        e.text = super::cut(&said, super::EVENT_TEXT_MOST);
                    }
                    l.asked = Some(shown);
                })?;
                Ok(LoopSent::Asked(why))
            }
        }
    }

    /// The message `out`, which the person approved, sent: held in the Outbox as the agent's
    /// are, its loop sending. What's said to the agent, or why it couldn't go.
    pub(crate) fn loop_send_approved(&mut self, out: &LoopOutgoing) -> Result<String, CmdError> {
        let item = self.loop_item(&out.loop_id)?;
        self.loops_writable()?;
        if self.loop_holds_one(&item) {
            return Err(CmdError::Disabled(Refused::Held.to_string()));
        }
        let receipts = item.approval.as_ref().is_some_and(|a| a.receipts);
        let prepared = self.loop_prepare(&item, out, receipts)?;
        let (_, until) = self.loop_go(&item, prepared, false)?;
        Ok(format!("Held in the Outbox until {}: it goes then unless the person cancels it.", mailcraft_model::dates::full_time(until, &self.clock)))
    }

    /// The agent asks, in chat `chat`'s call `call`, by a run that did `run`, to send `out`: held
    /// until the time it's given, or proposed for the reason given ([`Session::loop_send`]).
    pub(crate) fn loop_send_in_chat(&mut self, out: &LoopOutgoing, chat: &str, call: &str, run: Run) -> Result<Result<i64, Why>, CmdError> {
        let asker = Asker { chat: chat.to_string(), call: call.to_string(), run };
        Ok(match self.loop_send(out, &asker)? {
            LoopSent::Held { until, .. } => Ok(until),
            LoopSent::Asked(why) => Err(why),
        })
    }

    /// The person declined what chat `chat`'s call `call` proposed: a loop that waited for it
    /// drafts again.
    pub(crate) fn loop_send_declined(&mut self, chat: &str, call: &str) {
        let waiting = |l: &LoopItem| matches!(&l.state, LoopState::AwaitingApproval { chat: c, call: k } if c == chat && k == call);
        let Some(id) = self.loop_items().iter().find(|l| waiting(l)).map(|l| l.id.clone()) else { return };
        // A wake's chat goes on, told: its end is watched as the wake's was.
        if self.loop_item(&id).is_ok_and(|l| l.chats.iter().any(|c| c == chat)) {
            self.loop_wake_goes_on(&id, chat);
        }
        if let Err(e) = self.loop_declined(&id, true) {
            log::warn!("a declined loop message couldn't be noted: {e}");
        }
    }

    /// Loop `id`'s message, which waited for approval, declined: the chat that proposed it goes on,
    /// told (`goes_on`), else the agent is woken; replies that came meanwhile wake it for them.
    pub(crate) fn loop_declined(&mut self, id: &str, goes_on: bool) -> Result<super::Step, CmdError> {
        if goes_on && self.loop_item(id)?.replies_waiting.is_empty() {
            return self.loop_step(id, Trigger::Declined);
        }
        self.loop_trigger(id, Trigger::Declined, super::WakeCause::Declined, Vec::new())
    }

    /// `p`, a message of `item`, sent (held), and the loop sending it: recorded with what it
    /// used of the approval (`counted`: it went without asking). Its Message-ID, and when it goes.
    pub(super) fn loop_go(&mut self, item: &LoopItem, p: Prepared, counted: bool) -> Result<(String, i64), CmdError> {
        let now = self.clock.now;
        let until = p.compose.send_after.unwrap_or(now);
        // The loop must take it before it goes: a message it couldn't record would go untracked.
        next(item, Trigger::Queued { outbox: Some(p.compose.id), until }, now).map_err(|e| CmdError::Disabled(e.to_string()))?;
        let tracked = self.send_tracked(&p.compose)?;
        let held = tracked.held_until.map(|_| p.compose.id);
        let recipients = addresses(tracked.recipients.iter().map(String::as_str), PEOPLE_MOST);
        let send = LoopSend {
            compose_id: p.compose.id,
            outbox: held,
            message_id: tracked.message_id.clone(),
            envid: p.compose.dsn.as_ref().map(|d| d.envid.clone()).unwrap_or_default(),
            // When it goes: what the limits count it by.
            at: tracked.held_until.unwrap_or(now),
            by: SentBy::Agent,
            subject: p.compose.subject.clone(),
            recipients: recipients.iter().map(|a| RcptState { addr: a.clone(), ..RcptState::default() }).collect(),
            counted,
        };
        let queued = Trigger::Queued { outbox: held, until: tracked.held_until.unwrap_or(now) };
        let mid = tracked.message_id.clone();
        if let Err(e) = self.loop_step_then(&item.id, queued, |l| record(l, send, &p, &recipients)) {
            // Not recorded, it doesn't go.
            if let Some(id) = held
                && let Err(back) = self.unsend_tracked(&item.account, id)
            {
                log::warn!("a loop's message that couldn't be recorded couldn't be taken out of the Outbox: {back}");
            }
            return Err(e);
        }
        if tracked.local
            && let Err(e) = self.loop_step(&item.id, Trigger::Sent)
        {
            log::warn!("a loop's message filed at once couldn't be noted sent: {e}");
        }
        Ok((mid, tracked.held_until.unwrap_or(now)))
    }
}

/// `send` recorded in `l`: what it used of the approval, its Message-ID in the conversation
/// (and in the approval's, when it answers in the approved conversation: one the person approved
/// on its own elsewhere doesn't bring that conversation under the approval), whom it went to
/// among the loop's people.
fn record(l: &mut LoopItem, send: LoopSend, p: &Prepared, recipients: &[String]) {
    let mid = send.message_id.clone();
    let counted = send.counted;
    l.sends.push(send);
    let over = l.sends.len().saturating_sub(super::SENDS_MOST);
    l.sends.drain(..over);
    if let Some(a) = l.approval.as_mut() {
        if counted {
            a.sends_left = a.sends_left.saturating_sub(1);
        }
        if p.outgoing.in_reply_to.as_deref().is_some_and(|i| a.holds(i)) {
            a.thread_ids.insert(mid.clone());
        }
        *a = std::mem::take(a).sound();
    }
    let ids = p.answers.iter().cloned().chain([mid.clone()]);
    match l.threads.first_mut() {
        Some(t) => {
            t.ids.extend(ids);
            *t = std::mem::take(t).sound();
        }
        None => {
            let root = p.answers.first().cloned().unwrap_or_else(|| mid.clone());
            l.threads.push(ThreadRef { root_id: root, subject_key: p.subject_key.clone(), ids: ids.collect() }.sound());
        }
    }
    l.people = addresses(l.people.iter().chain(recipients).map(String::as_str), PEOPLE_MOST);
}
