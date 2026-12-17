//! Delivery and read reports attached to open loops. A report (a DSN, RFC 3464; a read receipt,
//! RFC 8098) arriving for an account with a loop that sent mail is downloaded, read with
//! `mailcraft_mime::reports`, and matched with the loop's sends: by the envelope id it was sent
//! with (`ENVID`), else by the reported message's Message-ID. What it says of each recipient is
//! recorded, the loop moves (delivered, read, or asking the person when it wasn't delivered),
//! and the report is marked read and moved to the account's Archive (owner decision 8; not on
//! Undo: MailCraft did it, as follow-ups' flags; `loop.reportToInbox` moves it back). A report
//! that matches nothing is left alone.
//!
//! Reports are unauthenticated: a forged one can only change a loop's state. A failure asks the
//! person, and while a loop asks, nothing it sends goes without asking (the gate's `Busy`).

use mailcraft_mime::reports::{DeliveryAction, DeliveryReport, Disposition, DispositionReport, Report, report_of};
use mailcraft_model::{Flag, FolderRole, MessageKey, Op, ReportKind};
use serde_json::{Value, json};

use super::triggers::{LEEWAY, report_address, same_id};
use super::{Delivery, EVENT_TEXT_MOST, EventKind, LoopEvent, LoopItem, LoopSend, Trigger, WakeCause, cut};
use crate::{CmdError, CmdResult, Session, p};

/// Reports whose source is asked for at once, at most: the rest wait for the folder's next change.
const WANTED_MOST: usize = 50;
/// Reports remembered as looked at this run, at most: past it, forgotten all at once.
const SEEN_MOST: usize = 5_000;
/// A delivery status kept, at most, in characters.
const STATUS_MOST: usize = 300;
/// What a loop notes when its server sends no delivery reports.
pub(super) const NO_REPORTS: &str = "the outgoing server doesn't send delivery reports";

/// What `d` says of `send`, recorded in it: the trigger for its loop, if it says anything.
pub(super) fn delivery_seen(send: &mut LoopSend, d: &DeliveryReport) -> Option<Trigger> {
    let mut failed: Vec<String> = Vec::new();
    let (mut arrived, mut delayed) = (false, false);
    for r in &d.recipients {
        let addrs: Vec<String> = [&r.original, &r.recipient].into_iter().filter_map(|a| report_address(a)).collect();
        let state = send.recipients.iter_mut().find(|s| addrs.contains(&s.addr));
        match r.action {
            DeliveryAction::Failed => {
                let who = addrs.first().cloned().unwrap_or_else(|| "a recipient".into());
                failed.push(format!("{who} ({})", if r.status.is_empty() { "failed" } else { r.status.as_str() }));
                if let Some(s) = state {
                    s.delivery = Delivery::Failed { status: cut(&r.status, STATUS_MOST), diag: cut(&r.diagnostic, STATUS_MOST) };
                }
            }
            DeliveryAction::Delayed => {
                delayed = true;
                if let Some(s) = state.filter(|s| s.delivery == Delivery::Unknown) {
                    s.delivery = Delivery::Delayed;
                }
            }
            DeliveryAction::Delivered => {
                arrived = true;
                if let Some(s) = state {
                    s.delivery = Delivery::Delivered;
                }
            }
            DeliveryAction::Relayed | DeliveryAction::Expanded => {
                arrived = true;
                if let Some(s) = state.filter(|s| s.delivery != Delivery::Delivered) {
                    s.delivery = Delivery::Relayed;
                }
            }
            DeliveryAction::Unknown => {}
        }
    }
    if !failed.is_empty() {
        return Some(Trigger::DeliveryFailed { why: cut(&failed.join(", "), EVENT_TEXT_MOST) });
    }
    if arrived {
        let every_recipient = send.recipients.iter().all(|s| matches!(s.delivery, Delivery::Delivered | Delivery::Relayed));
        return Some(Trigger::Delivered { every_recipient });
    }
    delayed.then_some(Trigger::DeliveryDelayed)
}

/// What read receipt `r` says of `send` at `now`, recorded in it: the trigger for its loop.
pub(super) fn disposition_seen(send: &mut LoopSend, r: &DispositionReport, now: i64) -> Trigger {
    let displayed = r.disposition == Disposition::Displayed;
    if displayed {
        let addrs: Vec<String> = [&r.original, &r.recipient].into_iter().filter_map(|a| report_address(a)).collect();
        for s in send.recipients.iter_mut().filter(|s| addrs.contains(&s.addr)) {
            s.read_at.get_or_insert(now);
        }
    }
    Trigger::Disposition { displayed }
}

/// The loop of `account` and its send that `envid` (first) or the reported Message-ID
/// `original` names: open loops before closed ones.
pub(super) fn send_reported(items: &[LoopItem], account: &str, envid: &str, original: &str) -> Option<(String, usize)> {
    let mine = || items.iter().filter(|l| l.account == account);
    let by = |hit: &dyn Fn(&LoopSend) -> bool| {
        let open = mine().filter(|l| !l.state.closed()).chain(mine().filter(|l| l.state.closed()));
        open.into_iter().find_map(|l| l.sends.iter().rposition(hit).map(|at| (l.id.clone(), at)))
    };
    let envid = envid.trim();
    (!envid.is_empty())
        .then(|| by(&|s: &LoopSend| !s.envid.is_empty() && s.envid == envid))
        .flatten()
        .or_else(|| by(&|s: &LoopSend| same_id(&s.message_id, original)))
}

/// Whether report `id` (its own Message-ID) is attached to a loop of `account` already: taken
/// once, wherever it's moved to after (Archive, back to the Inbox) and however often it's seen.
fn attached(items: &[LoopItem], account: &str, id: &str) -> bool {
    !id.trim().is_empty()
        && items.iter().filter(|l| l.account == account).any(|l| l.timeline.iter().any(|e| e.message.as_deref().is_some_and(|m| same_id(m, id))))
}

impl Session {
    /// The delivery and read reports in `account`'s `folder` that may be about a loop's sends,
    /// and not attached to one already: asked for (their sources), each once a run.
    pub(super) fn loops_reports_arrived(&mut self, account: &str, folder: &str) {
        let earliest =
            self.loop_items().iter().filter(|l| l.account == account && !l.state.closed()).flat_map(|l| l.sends.iter().map(|s| s.at)).min();
        let Some(earliest) = earliest.map(|at| at.saturating_sub(LEEWAY)) else { return };
        let reports: Vec<(MessageKey, String)> = self
            .folder_state(account, folder)
            .messages
            .iter()
            .filter(|m| matches!(m.report, ReportKind::Delivery | ReportKind::Disposition) && !m.flags.deleted && m.when() >= earliest)
            .map(|m| (m.key.clone(), m.message_id.clone()))
            .collect();
        let items = self.loop_items();
        let mut keys: Vec<MessageKey> = reports.into_iter().filter(|(_, id)| !attached(items, account, id)).map(|(k, _)| k).collect();
        keys.retain(|k| !self.loops.reports_seen.contains(k));
        for key in keys {
            if self.loops.reports_wanted.len() >= WANTED_MOST {
                break;
            }
            if self.loops.reports_seen.len() >= SEEN_MOST {
                self.loops.reports_seen.clear();
            }
            self.loops.reports_seen.insert(key.clone());
            self.loops.reports_wanted.insert(key.clone());
            self.jobs.push(mailcraft_model::Job::FetchBody { key });
        }
    }

    /// A message's source came ([`mailcraft_model::Event::Body`]): a report asked for is read,
    /// matched with a loop's send, and filed.
    pub(crate) fn loops_body(&mut self, key: &MessageKey, raw: &[u8]) {
        if !self.loops.reports_wanted.remove(key) {
            return;
        }
        let own_id = self.report_id(key);
        if attached(self.loop_items(), &key.account, &own_id) {
            return;
        }
        let Some(report) = report_of(raw) else { return };
        let (envid, original) = match &report {
            Report::Delivery(d) => (d.envelope_id.as_str(), d.original_message_id.as_str()),
            Report::Disposition(r) => ("", r.original_message_id.as_str()),
        };
        let Some((l, at)) = send_reported(self.loop_items(), &key.account, envid, original) else { return };
        let Ok(mut item) = self.loop_item(&l) else { return };
        let now = self.clock.now;
        let Some(send) = item.sends.get_mut(at) else { return };
        let trigger = match &report {
            Report::Delivery(d) => delivery_seen(send, d),
            Report::Disposition(r) => Some(disposition_seen(send, r, now)),
        };
        item.updated = now;
        let kept = match trigger {
            // A wake for a report points at nothing: the report is filed away at once, and what
            // it said is in the timeline.
            Some(t) => self.loop_apply(item, t, WakeCause::Report, Some(&own_id)).map(drop),
            None => self.loop_put(item),
        };
        match kept {
            Ok(()) => self.file_report(key),
            Err(e) => log::warn!("an open loop couldn't take a report: {e}"),
        }
    }

    /// Report `key`'s own Message-ID, from its folder's list (whichever folder is in view).
    fn report_id(&mut self, key: &MessageKey) -> String {
        self.folder_state(&key.account, &key.folder).messages.iter().find(|m| m.key == *key).map(|m| m.message_id.clone()).unwrap_or_default()
    }

    /// A message's source couldn't be had ([`mailcraft_model::Event::BodyFailed`]): a report
    /// asked for is left alone.
    pub(crate) fn loops_body_failed(&mut self, key: &MessageKey) {
        self.loops.reports_wanted.remove(key);
    }

    /// Report `key`, matched, marked read and moved to its account's Archive (none: left where
    /// it is, read).
    fn file_report(&mut self, key: &MessageKey) {
        let archive = self.account(&key.account).and_then(|a| a.folder(FolderRole::Archive)).map(|f| f.path.clone());
        self.apply_op(&key.account, Op::SetFlag { keys: vec![key.clone()], flag: Flag::Seen, on: true });
        if let Some(to) = archive.filter(|to| *to != key.folder) {
            self.apply_op(&key.account, Op::Move { keys: vec![key.clone()], to });
        }
    }

    /// What came of message `id`'s ask for delivery reports ([`mailcraft_model::Event::DeliveryReports`]):
    /// a server that doesn't send them is noted on the loop that sent it, once.
    pub(crate) fn loops_delivery_reports(&mut self, account: &str, id: u64, offered: bool) {
        if offered || id == 0 {
            return;
        }
        let found = self.loop_items().iter().find(|l| l.account == account && l.sends.iter().any(|s| s.compose_id == id)).cloned();
        let Some(mut item) = found else { return };
        if item.timeline.iter().any(|e| e.kind == EventKind::NoReports) {
            return;
        }
        item.noted(LoopEvent { at: self.clock.now, kind: EventKind::NoReports, text: NO_REPORTS.into(), ..LoopEvent::default() });
        item.updated = self.clock.now;
        if let Err(e) = self.loop_put(item) {
            log::warn!("an open loop couldn't note its server sends no delivery reports: {e}");
        }
    }

    /// `loop.reportToInbox`: a report attached to the loop (`message`, its Message-ID), moved
    /// from the account's Archive back to its Inbox (Show in Inbox).
    pub(crate) fn loop_report_to_inbox(&mut self, v: &Value) -> CmdResult {
        let item = self.loop_item(p::req_str(v, "loop")?)?;
        let id = p::req_str(v, "message")?;
        if !item.timeline.iter().any(|e| e.message.as_deref().is_some_and(|m| same_id(m, id))) {
            return Err(CmdError::Params("`message` isn't one attached to this loop".into()));
        }
        let a = self.account(&item.account).ok_or_else(|| CmdError::Failed("the loop's account isn't here any more".into()))?;
        let folders = (a.folder(FolderRole::Archive).map(|f| f.path.clone()), a.folder(FolderRole::Inbox).map(|f| f.path.clone()));
        let (Some(archive), Some(inbox)) = folders else {
            return Err(CmdError::Disabled("the account has no Archive or no Inbox".into()));
        };
        let key = self
            .folder_state(&item.account, &archive)
            .messages
            .iter()
            .find(|m| !m.flags.deleted && same_id(&m.message_id, id))
            .map(|m| m.key.clone());
        let key = key.ok_or_else(|| CmdError::Failed("the report isn't in Archive any more".into()))?;
        self.apply_op(&item.account, Op::Move { keys: vec![key], to: inbox.clone() });
        Ok(json!({"moved": id, "to": inbox}))
    }
}
