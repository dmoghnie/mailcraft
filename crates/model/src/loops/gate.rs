//! Whether the agent may send a loop's message without asking: one pure function, [`gate`].
//!
//! Owner decision 1: the person approves the first message of a conversation, with its
//! recipients and a count of follow-ups; within that, the agent's later chasers and replies go
//! without asking again, and anything new (other recipients, another conversation, past the
//! count) is asked. Owner decision 5: a run woken by mail sends without asking only if it read
//! nothing outside that conversation, so a reply can't get other mail quoted to the approved
//! recipients. Owner decision 2 stands apart: a thread approval isn't Always allow, and Always
//! allow never covers sending.
//!
//! Every check must pass, and the first that doesn't says why the person is asked ([`Why`]).
//! The outbound limits are counted from the loops' own send records ([`used`]), so they hold
//! across restarts.

use std::collections::BTreeMap;

use super::reasons::{CHECKS, NEW_RECIPIENTS, RECIPIENT_DAILY, fill};
use super::{LoopItem, LoopState, SentBy, ThreadApproval, address};

const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;

/// A message the agent wants to send in a loop.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outgoing {
    pub account: String,
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub attachments: usize,
    /// The Message-ID it answers; `None` for the first of a conversation.
    pub in_reply_to: Option<String>,
}

/// How much the agent may send, across every loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// From one account in an hour, and in a day.
    pub account_hour: usize,
    pub account_day: usize,
    /// To one recipient in a day, whatever the loop.
    pub recipient_day: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { account_hour: 20, account_day: 100, recipient_day: 3 }
    }
}

/// What the agent has sent: from the account in the last hour and day, and to each recipient
/// (in lower case) in the last day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Used {
    pub account_hour: usize,
    pub account_day: usize,
    pub by_recipient: BTreeMap<String, usize>,
}

/// The run that wants to send.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Run {
    /// Incoming mail began it (a reply, a report, someone else writing).
    pub started_by_mail: bool,
    /// It read a message outside the loop's approved conversation ([`read_outside`]), or
    /// anything else that isn't the conversation: the person's calendar, people, tasks, notes or
    /// memories, an MCP server's answer, a script's run.
    pub read_outside_thread: bool,
}

/// Where the send is asked from.
#[derive(Clone, Copy, Debug)]
pub struct Context<'a> {
    pub now: i64,
    pub limits: Limits,
    pub used: &'a Used,
    /// The person's switch that stops the agent sending anything without asking.
    pub sending_paused: bool,
    /// What the checks before sending found (`send_checks`): anything stops it.
    pub send_checks: &'a [String],
    pub run: Run,
}

/// Whether the message goes without asking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Send,
    Ask(Why),
}

/// Why the person is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// The loop is done or failed.
    Closed,
    /// It waits for the person already, or a message of it is held.
    Busy,
    /// No thread approval: the first message of a conversation is always asked.
    NoApproval,
    LoopPaused,
    SendingPaused,
    OtherAccount,
    OtherFrom,
    Expired,
    CountUsed,
    /// It doesn't answer a message of the approved conversation.
    OtherThread,
    NoRecipients,
    /// Recipients the person didn't approve.
    NewRecipients(Vec<String>),
    Bcc,
    Attachments,
    /// Woken by mail, it read what's outside the conversation (owner decision 5).
    ReadOutsideThread,
    /// The checks before sending found something.
    Checks(Vec<String>),
    AccountHourly,
    AccountDaily,
    /// Too many today to this recipient.
    RecipientDaily(String),
}

impl Why {
    /// Said to the person and the agent.
    pub fn said(&self) -> String {
        match self {
            Why::Closed => "the loop is closed".into(),
            Why::Busy => "the loop waits for the person, or a message of it is held".into(),
            Why::NoApproval => "the first message of a conversation is always approved by the person".into(),
            Why::LoopPaused => "the loop is paused".into(),
            Why::SendingPaused => "sending by MailCraft's AI is paused".into(),
            Why::OtherAccount => "it's from another account than the one approved".into(),
            Why::OtherFrom => "it's from another address than the one approved".into(),
            Why::Expired => "the approval for this conversation expired".into(),
            Why::CountUsed => "the follow-ups approved for this conversation are used up".into(),
            Why::OtherThread => "it isn't a reply in the approved conversation".into(),
            Why::NoRecipients => "it has no recipients".into(),
            Why::NewRecipients(new) => fill(NEW_RECIPIENTS, &[("people", &new.join(", "))]),
            Why::Bcc => "it has Bcc recipients".into(),
            Why::Attachments => "it has attachments".into(),
            Why::ReadOutsideThread => "woken by mail, it read what's outside this conversation: other mail, your calendar, people, tasks, notes or memories, or what an MCP server or a script gave".into(),
            Why::Checks(found) => fill(CHECKS, &[("found", &found.join("; "))]),
            Why::AccountHourly => "too many sent from this account in the last hour".into(),
            Why::AccountDaily => "too many sent from this account today".into(),
            Why::RecipientDaily(to) => fill(RECIPIENT_DAILY, &[("to", to)]),
        }
    }
}

/// Whether `out` goes without asking from `item`, in `cx`.
pub fn gate(item: &LoopItem, out: &Outgoing, cx: &Context<'_>) -> Verdict {
    match first_why(item, out, cx) {
        Some(why) => Verdict::Ask(why),
        None => Verdict::Send,
    }
}

fn first_why(item: &LoopItem, out: &Outgoing, cx: &Context<'_>) -> Option<Why> {
    if item.state.closed() {
        return Some(Why::Closed);
    }
    if matches!(item.state, LoopState::AwaitingApproval { .. } | LoopState::Sending { .. } | LoopState::Escalated { .. }) {
        return Some(Why::Busy);
    }
    let Some(approval) = &item.approval else { return Some(Why::NoApproval) };
    if item.paused {
        return Some(Why::LoopPaused);
    }
    if cx.sending_paused {
        return Some(Why::SendingPaused);
    }
    sender_why(item, approval, out)
        .or_else(|| approval_why(approval, out, cx.now))
        .or_else(|| recipients_why(approval, out))
        .or_else(|| run_why(cx.run, cx.send_checks))
        .or_else(|| limits_why(out, cx))
}

/// Whether `out`, proposed in `item` by a run like `run`, is a reply inside the loop's approved
/// conversation, to people approved, that a notification may approve on its own (owner decision
/// 7: low risk): [`gate`]'s checks of the sender, the conversation, the approval's count and
/// date (at `now`), the recipients and the run; not the switch over all sending or the limits,
/// which the person's own approval of this one message answers. Past its count or its date the
/// reply is no longer inside the approval, so it's looked at in MailCraft. The first message of a conversation
/// (no approval), new recipients, a paused loop, one no longer waiting on the person's approval
/// (closed, escalated as someone else wrote or a message wasn't delivered, or holding one), and
/// a mail-woken run that read other mail (owner decision 5) aren't: those are looked at in
/// MailCraft.
pub fn inside_approval(item: &LoopItem, out: &Outgoing, run: Run, send_checks: &[String], now: i64) -> bool {
    let Some(approval) = &item.approval else { return false };
    // Escalated, the loop asks the person (someone else writing is an injection guard): it
    // can't send until they've looked, so Approve would only fail.
    if !matches!(item.state, LoopState::AwaitingApproval { .. }) || item.paused {
        return false;
    }
    approval_why(approval, out, now).is_none()
        && sender_why(item, approval, out).is_none()
        && recipients_why(approval, out).is_none()
        && run_why(run, send_checks).is_none()
}

/// The account and address it goes from are the approved ones (and the loop's).
fn sender_why(item: &LoopItem, approval: &ThreadApproval, out: &Outgoing) -> Option<Why> {
    if out.account != approval.account || out.account != item.account {
        return Some(Why::OtherAccount);
    }
    if address(&out.from).is_none_or(|from| from != approval.from) {
        return Some(Why::OtherFrom);
    }
    None
}

/// The approval is in date, has sends left, and covers the conversation.
fn approval_why(approval: &ThreadApproval, out: &Outgoing, now: i64) -> Option<Why> {
    if now >= approval.expires_at {
        return Some(Why::Expired);
    }
    if approval.sends_left == 0 {
        return Some(Why::CountUsed);
    }
    if !out.in_reply_to.as_deref().is_some_and(|id| approval.holds(id)) {
        return Some(Why::OtherThread);
    }
    None
}

/// To and Cc only those approved; no Bcc, no attachments.
fn recipients_why(approval: &ThreadApproval, out: &Outgoing) -> Option<Why> {
    if !out.bcc.is_empty() {
        return Some(Why::Bcc);
    }
    if out.attachments > 0 {
        return Some(Why::Attachments);
    }
    let all: Vec<&String> = out.to.iter().chain(&out.cc).collect();
    if all.is_empty() {
        return Some(Why::NoRecipients);
    }
    let mut new: Vec<String> = Vec::new();
    for a in all {
        // What isn't an address can't be an approved one.
        let kept = address(a).unwrap_or_else(|| a.trim().to_string());
        if !approval.recipients.contains(&kept) && !new.contains(&kept) {
            new.push(kept);
        }
    }
    if new.is_empty() { None } else { Some(Why::NewRecipients(new)) }
}

/// A run woken by mail read nothing outside the conversation; the checks before sending found
/// nothing.
fn run_why(run: Run, send_checks: &[String]) -> Option<Why> {
    if run.started_by_mail && run.read_outside_thread {
        return Some(Why::ReadOutsideThread);
    }
    if !send_checks.is_empty() {
        return Some(Why::Checks(send_checks.to_vec()));
    }
    None
}

/// Within the outbound limits, counting this message.
fn limits_why(out: &Outgoing, cx: &Context<'_>) -> Option<Why> {
    if cx.used.account_hour >= cx.limits.account_hour {
        return Some(Why::AccountHourly);
    }
    if cx.used.account_day >= cx.limits.account_day {
        return Some(Why::AccountDaily);
    }
    out.to
        .iter()
        .chain(&out.cc)
        .filter_map(|a| address(a))
        .find(|a| cx.used.by_recipient.get(a).copied().unwrap_or(0) >= cx.limits.recipient_day)
        .map(Why::RecipientDaily)
}

/// What the agent sent from `account` across `loops`, by `now`: in the last hour and day, and
/// to each recipient in the last day (any account). The person's own sends don't count. One
/// recorded for a time still to come (held in the Outbox until then, or the clock set back)
/// counts as sent this hour, up to a day ahead: left out, a run could hold any number at once.
pub fn used<'a>(loops: impl IntoIterator<Item = &'a LoopItem>, account: &str, now: i64) -> Used {
    let mut used = Used::default();
    let recent = |at: i64| (-DAY + 1..DAY).contains(&now.saturating_sub(at));
    for item in loops {
        for send in item.sends.iter().filter(|s| s.by == SentBy::Agent && recent(s.at)) {
            if item.account == account {
                used.account_day = used.account_day.saturating_add(1);
                if now.saturating_sub(send.at) < HOUR {
                    used.account_hour = used.account_hour.saturating_add(1);
                }
            }
            for r in &send.recipients {
                let n = used.by_recipient.entry(r.addr.clone()).or_insert(0);
                *n = n.saturating_add(1);
            }
        }
    }
    used
}

/// Whether a run that read `read` (Message-IDs; an empty one for a message that has none) read
/// anything outside `approval`'s conversation (owner decision 5).
pub fn read_outside<'a>(read: impl IntoIterator<Item = &'a str>, approval: &ThreadApproval) -> bool {
    read.into_iter().any(|id| !approval.holds(id))
}
