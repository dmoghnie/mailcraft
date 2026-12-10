//! Away while automatic replies are sent (gap 30): Outlook on the web's "Block my calendar for
//! this period" and "Decline new invitations for events that occur during this period", which
//! neither Exchange's servers (EWS, Graph) nor a JMAP or Sieve server keep with the replies. Done
//! here, for the account's own calendar, only as the person chooses (each off until then): an
//! event shown as away over the period, and new invitations to meetings in it declined as they
//! come in.

use mailcraft_model::ical::{self, CalEvent, ShowAs, set_show_as};
use mailcraft_model::pim::{AWAY_UIDS_MAX, AwayPlan};

use super::*;
use crate::session::pim::invite::is_mine;

/// The event's title when the replies have no subject.
const AWAY_TITLE: &str = "Away";
/// How long, once declining is chosen, the account's calendar on its server is waited for to be
/// read (what it has then was waiting before) before what this computer has stands for it.
const SETTLE_SECS: i64 = 15 * 60;

/// What the person chose for the period (`None`: as before).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AwayChoice {
    pub block: Option<bool>,
    pub decline: Option<bool>,
}

/// A change of an account's replies asked of its server, waiting for the answer: whether they
/// were to be on, and the calendar's choices, acted on once the server has them
/// ([`Session::away_follows`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AwayAsked {
    pub(crate) enabled: bool,
    pub(crate) choice: AwayChoice,
}

impl Session {
    /// The account's replies as its server has them, read or after a change (`failed`: the
    /// change was refused, `v` what the server still has; `None`: nothing known of it). The
    /// calendar's choices asked with a change are acted on once the server has the replies as
    /// asked; otherwise the plan follows the server's replies: moved with their period, gone
    /// when they're off (turned off elsewhere, or never turned on), so nothing is blocked or
    /// declined while no replies are sent.
    pub(crate) fn away_follows(&mut self, account: &str, v: Option<&Vacation>, failed: bool) {
        let asked = self.away_asked.remove(account);
        let Some(v) = v else { return };
        let done = match asked {
            Some(a) if !failed && a.enabled == v.enabled => self.plan_away(account, v, a.choice),
            asked => {
                // The answer to a read asked before the change: the change's own is to come.
                if let Some(a) = asked.filter(|_| !failed) {
                    self.away_asked.insert(account.to_string(), a);
                }
                let moment = |m: &Option<String>| m.as_deref().and_then(mailcraft_model::job::moment);
                let Some(plan) = self.pim.get(account).and_then(|p| p.away.as_ref()) else { return };
                if v.enabled && moment(&v.starts) == Some(plan.starts) && moment(&v.ends) == Some(plan.ends) {
                    return;
                }
                self.plan_away(account, v, AwayChoice::default())
            }
        };
        if let Err(e) = done {
            self.notice(format!("The calendar wasn't changed for the automatic replies: {e}"), true);
        }
    }

    /// The account's away plan after its replies are set to `v` (their moments worked out): kept
    /// while they're on over a period and something is chosen, its event made, moved or taken out;
    /// gone otherwise (the event taken out unless the period is over).
    pub(crate) fn plan_away(&mut self, account: &str, v: &Vacation, choice: AwayChoice) -> Result<(), CmdError> {
        let moment = |m: &Option<String>| m.as_deref().and_then(mailcraft_model::job::moment);
        let was = self.pim.get(account).and_then(|p| p.away.clone()).unwrap_or_default();
        let block = choice.block.unwrap_or(was.block);
        let decline = choice.decline.unwrap_or(was.decline);
        let period = match (v.enabled, moment(&v.starts), moment(&v.ends)) {
            (true, Some(s), Some(e)) if e > s && (block || decline) => Some((s, e)),
            _ => None,
        };
        let Some((starts, ends)) = period else {
            if let Some(uid) = was.event.as_deref().filter(|_| self.clock.now < was.ends) {
                self.drop_away_event(uid);
            }
            if was != AwayPlan::default() || self.pim.get(account).is_some_and(|p| p.away.is_some()) {
                self.pim_mut(account).away = None;
                self.save_pim(account);
            }
            return Ok(());
        };
        let event = match (block, was.event.clone().filter(|u| self.find_event(u).is_some())) {
            (true, Some(uid)) => {
                let (start, end, all_day) = self.away_times(starts, ends);
                let title = away_title(v);
                self.update_event(Some(account), &uid, |e| {
                    (e.start, e.end, e.all_day, e.summary) = (start, end, all_day, title);
                })?;
                Some(uid)
            }
            (true, None) => Some(self.make_away_event(account, v, starts, ends)?),
            (false, uid) => {
                if let Some(uid) = uid {
                    self.drop_away_event(&uid);
                }
                None
            }
        };
        // Those waiting for an answer as declining is chosen aren't new: left to the person.
        // Those the server's calendar has that this computer hasn't read yet (or invitations
        // held until it's found) are known once it's read: until then nothing is declined.
        let (waiting, settling) = match (decline, was.decline) {
            (false, _) => (Vec::new(), None),
            (true, true) => (was.waiting, was.settling),
            (true, false) => (self.unanswered_meetings(account), self.calendar_on_server(account).then_some(self.clock.now)),
        };
        if settling.is_some() {
            let job = Job::SyncDav { account: account.to_string() };
            if !self.jobs.contains(&job) {
                self.jobs.push(job);
            }
        }
        let declined = if decline { was.declined } else { Vec::new() };
        self.pim_mut(account).away = Some(AwayPlan { starts, ends, block, event, decline, waiting, declined, settling });
        self.save_pim(account);
        Ok(())
    }

    /// Whether the account's calendar is read from a server (Exchange, CalDAV), or is still to be
    /// found there: then it can have invitations this computer hasn't read yet.
    fn calendar_on_server(&self, account: &str) -> bool {
        self.calendars_pending(account)
            || self.exchange_places_invites(account)
            || self.pim.get(account).is_some_and(|p| p.calendars.iter().any(|c| mailcraft_model::pim::is_server_calendar(&c.id)))
    }

    /// The event over the period: all day when it's whole days here, else from moment to moment.
    fn away_times(&self, starts: i64, ends: i64) -> (i64, i64, bool) {
        let clock = &self.clock;
        let whole = |t: i64| clock.local(t).rem_euclid(86_400) == 0;
        if whole(starts) && whole(ends) {
            (clock.local_day(starts).saturating_mul(86_400), clock.local_day(ends).saturating_mul(86_400), true)
        } else {
            (starts, ends, false)
        }
    }

    fn make_away_event(&mut self, account: &str, v: &Vacation, starts: i64, ends: i64) -> Result<String, CmdError> {
        let (start, end, all_day) = self.away_times(starts, ends);
        let mut e = CalEvent { summary: away_title(v), start, end, all_day, dtstamp: self.clock.now, ..Default::default() };
        set_show_as(&mut e, ShowAs::OutOfOffice);
        let made = self.create_event(Some(account), None, e)?;
        made.get("uid").and_then(Value::as_str).map(str::to_string).ok_or_else(|| CmdError::Failed("the event wasn't made".into()))
    }

    /// Take out the event made for a period, when it's still there; one that can't be is left.
    fn drop_away_event(&mut self, uid: &str) {
        if self.find_event(uid).is_some()
            && let Err(e) = self.delete_event(None, uid, None)
        {
            log::warn!("the away event wasn't taken out: {e}");
        }
    }

    /// The meetings in the account's own calendars someone else organized that wait for the
    /// user's answer, single ones (a series' occurrences are left to the person), by uid.
    fn unanswered_meetings(&self, account: &str) -> Vec<String> {
        self.away_candidates(account, None)
    }

    /// [`Session::unanswered_meetings`], those in `plan`'s period alone when one is given.
    fn away_candidates(&self, account: &str, plan: Option<&AwayPlan>) -> Vec<String> {
        let mine = self.my_addresses();
        let Some(p) = self.pim.get(account) else { return Vec::new() };
        let theirs = p.theirs();
        let mut out: Vec<String> = Vec::new();
        for e in p.events.iter().filter(|e| !theirs.contains(&e.calendar)).map(|e| &e.event) {
            if away_candidate(e, &mine, plan) && !out.contains(&e.uid) && out.len() < AWAY_UIDS_MAX {
                out.push(e.uid.clone());
            }
        }
        out
    }

    /// Whether any account declines new invitations now (gap 30).
    pub(crate) fn declining_while_away(&self) -> bool {
        self.pim.values().filter_map(|p| p.away.as_ref()).any(|p| p.decline && self.clock.now < p.ends)
    }

    /// An invitation that arrived in mail `key`, while invitations aren't put in the calendar
    /// (File › Options › Calendar): declined from its message all the same when it's new and for
    /// a single meeting in the account's away period, declining chosen, as
    /// [`Session::decline_while_away`] does for those in the calendar. Exchange's are left to
    /// that, on the copy its server puts in the calendar. The caller has checked it's one to
    /// answer, of a meeting the calendar hasn't. Whether it was declined.
    pub(crate) fn decline_arrived_while_away(&mut self, key: &MessageKey, cal: &ical::ICalendar) -> bool {
        let account = key.account.as_str();
        let Some(plan) = self.pim.get(account).and_then(|p| p.away.clone()).filter(|p| p.decline && self.clock.now < p.ends) else { return false };
        if plan.settling.is_some()
            || !cal.method.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("REQUEST"))
            || self.exchange_places_invites(account)
        {
            return false;
        }
        let mine = self.my_addresses();
        let [e] = cal.events.as_slice() else { return false };
        let new = !plan.waiting.contains(&e.uid) && !plan.declined.contains(&e.uid);
        if !new || !away_candidate(e, &mine, Some(&plan)) {
            return false;
        }
        let uid = e.uid.clone();
        if let Err(err) = self.answer_invitation(key.clone(), "DECLINED") {
            self.notice(format!("A meeting while you're away wasn't declined: {err}"), true);
            return false;
        }
        if let Some(p) = self.pim_mut(account).away.as_mut() {
            p.declined.push(uid);
            let over = p.declined.len().saturating_sub(AWAY_UIDS_MAX);
            p.declined.drain(..over);
        }
        self.save_pim(account);
        true
    }

    /// New invitations to meetings in the account's away period, declined as they come in (the
    /// calendar just took one, or was read from the server: `read`), when the person chose that
    /// and the period isn't over. Each is declined once; one that can't be is said. The first
    /// read of the server's calendar after declining was chosen (or, past [`SETTLE_SECS`], what
    /// this computer has) only settles what was waiting before.
    pub(crate) fn decline_while_away(&mut self, account: &str, read: bool) {
        let Some(plan) = self.pim.get(account).and_then(|p| p.away.clone()).filter(|p| p.decline && self.clock.now < p.ends) else { return };
        if let Some(since) = plan.settling {
            if read || self.clock.now.saturating_sub(since) >= SETTLE_SECS {
                let found: Vec<String> = self.unanswered_meetings(account).into_iter().filter(|u| !plan.declined.contains(u)).collect();
                if let Some(p) = self.pim_mut(account).away.as_mut() {
                    for uid in found {
                        if !p.waiting.contains(&uid) && p.waiting.len() < AWAY_UIDS_MAX {
                            p.waiting.push(uid);
                        }
                    }
                    p.settling = None;
                }
                self.save_pim(account);
            }
            return;
        }
        let due: Vec<String> =
            self.away_candidates(account, Some(&plan)).into_iter().filter(|u| !plan.waiting.contains(u) && !plan.declined.contains(u)).collect();
        if due.is_empty() {
            return;
        }
        for uid in &due {
            if let Err(e) = self.respond_to_event_in(Some(account), uid, "declined") {
                self.notice(format!("A meeting while you're away wasn't declined: {e}"), true);
            }
        }
        if let Some(p) = self.pim_mut(account).away.as_mut() {
            p.declined.extend(due);
            let over = p.declined.len().saturating_sub(AWAY_UIDS_MAX);
            p.declined.drain(..over);
        }
        self.save_pim(account);
    }
}

/// Whether `e` is a meeting someone else organized that waits for the user's answer (one of
/// `mine` is a guest who hasn't answered), single (a series' occurrences are left to the person)
/// and not cancelled, in `plan`'s period when one is given.
fn away_candidate(e: &CalEvent, mine: &[String], plan: Option<&AwayPlan>) -> bool {
    let organizer = e.organizer.as_ref().is_some_and(|o| !is_mine(&o.email, mine));
    let unanswered =
        e.attendees.iter().filter(|a| is_mine(&a.email, mine)).any(|a| a.partstat.is_empty() || a.partstat.eq_ignore_ascii_case("NEEDS-ACTION"));
    let single = e.rrule.is_none() && e.recurrence_id.is_none();
    let live = !e.status.eq_ignore_ascii_case("CANCELLED");
    organizer && unanswered && single && live && plan.is_none_or(|p| p.overlaps(e.start, e.end))
}

/// The away event's title: the replies' subject, else "Away".
fn away_title(v: &Vacation) -> String {
    let s = v.subject.trim();
    if s.is_empty() { AWAY_TITLE.to_string() } else { s.chars().take(200).collect() }
}
