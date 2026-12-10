//! Proposing a new time for a meeting (issue #238, iTIP's `COUNTER` and `DECLINECOUNTER`,
//! RFC 5546 §3.2.7 and §3.2.8), as Outlook's Propose New Time: a guest sends the organizer the
//! time they'd rather have; the organizer takes it (the meeting moves, and every guest is told)
//! or turns it down (the guest is told). An organizer who doesn't take proposals says so
//! (`X-MICROSOFT-DISALLOW-COUNTER`), and none is sent them.
//!
//! A proposal can be for one occurrence of a series alone (RFC 5546 §3.2.7: the `COUNTER` names
//! it by its `RECURRENCE-ID`): taken, that occurrence moves on its own, the guests are sent it
//! alone, and the series' others stay as they are. One for an occurrence the series no longer
//! has is out of date.

use super::*;

/// Whether the organizer takes proposals for `e` (Outlook's "Allow new time proposals").
pub fn proposals_allowed(e: &CalEvent) -> bool {
    !e.extra.iter().any(|l| {
        l.split_once(':').is_some_and(|(k, v)| k.trim().eq_ignore_ascii_case("X-MICROSOFT-DISALLOW-COUNTER") && v.trim().eq_ignore_ascii_case("TRUE"))
    })
}

/// Whether `e` repeats: a series, with a rule or dates of its own.
fn repeats(e: &CalEvent) -> bool {
    e.rrule.is_some() || !e.rdates.is_empty()
}

/// The occurrence `at` of the meeting whose parts are `parts`, as it is now: its own changed part,
/// or the series at that occurrence's time. `None`: the series has no occurrence then (taken out,
/// moved with the series, or the meeting doesn't repeat).
pub(super) fn occurrence_of(parts: &[&CalEvent], at: i64) -> Option<CalEvent> {
    if let Some(own) = parts.iter().find(|e| e.recurrence_id == Some(at)) {
        return Some((*own).clone());
    }
    let master = parts.iter().find(|e| e.recurrence_id.is_none())?;
    (repeats(master) && ical::is_occurrence(master, at)).then(|| super::series::series_at(master, at))
}

/// The occurrence a proposal in a message is for: `None` for the whole meeting (a part of it
/// naming no occurrence), else the one its parts name.
fn proposed_occurrence(msg: &[&CalEvent]) -> Option<i64> {
    if msg.iter().any(|m| m.recurrence_id.is_none()) { None } else { msg.first().and_then(|m| m.recurrence_id) }
}

impl Session {
    /// Propose `proposal`'s time for the meeting the user is invited to (its uid: the invitation
    /// in the open message, or `uid`'s in the calendar), or, with `occurrence`, for that
    /// occurrence of the series alone (when the series starts it); and, with `answer`, answer it
    /// so too (Outlook proposes with Tentative or Decline).
    pub fn propose_time(&mut self, uid: &str, occurrence: Option<i64>, proposal: &CalEvent, answer: Option<&str>) -> CmdResult {
        let stat = answer.map(|a| partstat(a).ok_or_else(|| CmdError::Params(format!("`{a}`: answer tentative or declined")))).transpose()?;
        let (account, meeting, open) = self.newest_meeting(uid).ok_or_else(|| CmdError::Params(format!("no meeting `{uid}`")))?;
        let (_, part, part_open) = self.proposed_for(uid, occurrence).ok_or_else(|| {
            CmdError::Params(format!("the meeting has no occurrence at {}", occurrence.map(|at| at.to_string()).unwrap_or_default()))
        })?;
        let mine = self.my_addresses();
        let Some(organizer) = meeting.organizer.clone().filter(|o| addr::is_valid_email(&o.email) && !is_mine(&o.email, &mine)) else {
            return Err(CmdError::Disabled("only a meeting someone else organizes takes a proposal".into()));
        };
        if !proposals_allowed(&meeting) || !proposals_allowed(&part) {
            return Err(CmdError::Disabled("the organizer doesn't take proposals for a new time".into()));
        }
        if proposal.end < proposal.start || (proposal.start == part.start && proposal.end == part.end) {
            return Err(CmdError::Params("propose a time other than the meeting's".into()));
        }
        // Answered first, when asked: the proposal says the answer too (the open invitation's,
        // when it's the version proposed for). For one occurrence, that occurrence's answer alone.
        if let Some(a) = answer {
            match part.recurrence_id {
                None if open => self.respond_to_invite(a).map(drop)?,
                None => self.respond_to_event(uid, a).map(drop)?,
                Some(at) => self.answer_proposed_occurrence(uid, at, part_open, a)?,
            }
        }
        let config = self.account(&account).map(|a| a.config.clone()).unwrap_or_default();
        // From the address that was invited (issue #81), as an answer is.
        let own_invited = meeting.attendees.iter().any(|a| a.email.eq_ignore_ascii_case(&config.email));
        let invited =
            meeting.attendees.iter().filter(|_| !own_invited).find_map(|a| config.identity(&a.email)).map(|i| i.email.clone()).unwrap_or_default();
        let sender = config.sender(&invited);
        // The meeting, or that one occurrence: its `RECURRENCE-ID` says which (RFC 5546 §3.2.7).
        let mut counter = part.clone();
        counter.start = proposal.start;
        counter.end = proposal.end;
        counter.all_day = proposal.all_day;
        let current = part.attendees.iter().find(|a| is_mine(&a.email, &mine)).map(|a| a.partstat.clone());
        let stat = stat.map(str::to_string).or(current).unwrap_or_else(|| "NEEDS-ACTION".into());
        counter.attendees =
            vec![Attendee { email: sender.email.clone(), name: sender.name.clone(), partstat: stat, rsvp: false, ..Default::default() }];
        counter.description.clear();
        ical::set_reminder(&mut counter, None);
        let who = if sender.name.is_empty() { sender.email.clone() } else { sender.name.clone() };
        // In the window's language (issue #235).
        let w = &self.mail_words;
        let when = w.start_time(proposal.start, proposal.all_day, &self.clock);
        let subject = MailWords::fill(&w.proposed, &[("summary", &meeting.summary)]);
        let body = match part.recurrence_id {
            None => MailWords::fill(&w.proposed_body, &[("who", &who), ("summary", &meeting.summary), ("when", &when)]),
            Some(_) => {
                let was = w.start_time(part.start, part.all_day, &self.clock);
                MailWords::fill(&w.proposed_occurrence_body, &[("who", &who), ("summary", &part.summary), ("occurrence", &was), ("when", &when)])
            }
        };
        let to = vec![EmailAddress::new(organizer.name.clone(), organizer.email.clone())];
        self.send_itip(&account, Itip { from: &invited, to, method: "COUNTER", events: &[counter], subject: &subject, body: &body })?;
        Ok(serde_json::json!({"proposed": proposal.start, "uid": uid, "occurrence": part.recurrence_id}))
    }

    /// What a proposal for the meeting `uid` is made for: the meeting as [`Session::newest_meeting`]
    /// gives it, or, with `occurrence` of a series, that occurrence as it is now (its own changed
    /// version, or the series at its time), from the calendar or the open invitation, whichever is
    /// newer. The account, that, and whether it's the open invitation's. An occurrence named of a
    /// meeting that doesn't repeat is the meeting; `None` when the series has no such occurrence.
    pub fn proposed_for(&self, uid: &str, occurrence: Option<i64>) -> Option<(String, CalEvent, bool)> {
        let newest = self.newest_meeting(uid)?;
        let Some(at) = occurrence.filter(|_| repeats(&newest.1) || newest.1.recurrence_id.is_some()) else { return Some(newest) };
        let stored = self.stored_parts(uid).and_then(|(a, parts)| {
            let parts: Vec<&CalEvent> = parts.iter().map(|p| &p.event).collect();
            Some((a.to_string(), occurrence_of(&parts, at)?))
        });
        let open = self.invite().filter(|i| i.method == "REQUEST" && i.event.uid == uid && i.problem.is_none()).and_then(|_| {
            let key = self.reading.as_ref().map(|r| r.key.clone())?;
            let (cal, _) = self.message_invitation(&key)?;
            let parts: Vec<&CalEvent> = cal.events.iter().filter(|e| e.uid == uid).collect();
            Some((key.account, occurrence_of(&parts, at)?))
        });
        match (stored, open) {
            (Some((a, s)), Some((_, o))) if o.sequence > s.sequence => Some((a, o, true)),
            (Some((a, s)), _) => Some((a, s, false)),
            (None, Some((a, o))) => Some((a, o, true)),
            (None, None) => None,
        }
    }

    /// Answer the occurrence `at` of `uid` alone, as a proposal for it says: in the calendar, or
    /// by its own invitation open (one naming that occurrence alone). An invitation to the whole
    /// series not answered yet is answered first: answering it here would answer every occurrence.
    fn answer_proposed_occurrence(&mut self, uid: &str, at: i64, open: bool, answer: &str) -> Result<(), CmdError> {
        if !open {
            return self.respond_to_occurrence(uid, at, answer).map(drop);
        }
        let key = self.reading.as_ref().map(|r| r.key.clone());
        let only_it = key.and_then(|k| self.message_invitation(&k)).is_some_and(|(cal, _)| {
            let parts: Vec<&CalEvent> = cal.events.iter().filter(|e| e.uid == uid).collect();
            !parts.is_empty() && parts.iter().all(|e| e.recurrence_id == Some(at))
        });
        if !only_it {
            return Err(CmdError::Disabled("answer the invitation first: then the proposal answers that occurrence alone".into()));
        }
        self.respond_to_invite(answer).map(drop)
    }

    /// The meeting `uid` as a proposal or a forward is made of: its newest version, the calendar's copy or
    /// the invitation in the open message when that's newer (an update not answered yet: a
    /// proposal for the version before was out of date to the organizer). The account, the
    /// meeting, and whether it's the open invitation's.
    pub fn newest_meeting(&self, uid: &str) -> Option<(String, CalEvent, bool)> {
        let stored = self.stored_parts(uid).and_then(|(a, parts)| {
            let master = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first())?;
            Some((a.to_string(), master.event.clone()))
        });
        let open = self.invite().filter(|i| i.method == "REQUEST" && i.event.uid == uid && i.problem.is_none()).map(|i| i.event);
        let account = || self.reading.as_ref().map(|r| r.key.account.clone()).unwrap_or_default();
        match (stored, open) {
            (Some((a, s)), Some(o)) if o.sequence > s.sequence => Some((a, o, true)),
            (Some((a, s)), _) => Some((a, s, false)),
            (None, Some(o)) => Some((account(), o, true)),
            (None, None) => None,
        }
    }

    /// Take the proposal in the open message: the meeting moves to its time, and every guest is
    /// sent the meeting as it is now. A proposal for one occurrence of a series moves that
    /// occurrence alone (a changed occurrence, as the calendar's "this occurrence" keeps it), and
    /// the guests are sent it alone (a `REQUEST` naming it); the series' others stay. Its mail goes
    /// where an answered invitation's does (#31).
    pub fn accept_proposal(&mut self) -> CmdResult {
        let (account, uid, proposal, _) = self.open_proposal()?;
        let key = self.reading.as_ref().map(|r| r.key.clone());
        let move_to = |e: &mut CalEvent| {
            e.start = proposal.start;
            e.end = proposal.end;
            e.all_day = proposal.all_day;
        };
        let now = match proposal.recurrence_id {
            None => {
                let before = self.find_event(&uid).map(|(_, e)| e.event.sequence).unwrap_or_default();
                self.update_event(None, &uid, move_to)?;
                self.find_event(&uid).map(|(_, e)| e.event.clone()).filter(|e| e.sequence != before)
            }
            Some(at) => {
                let before = self.occurrence_event(&uid, at).map(|e| e.sequence).unwrap_or_default();
                self.update_occurrence(&uid, at, move_to)?;
                self.occurrence_event(&uid, at).filter(|e| e.sequence != before)
            }
        };
        if let Some(stored) = now {
            let route = self.meeting_route(&account, &uid);
            self.tell_guests(&account, &stored, "UPDATE", route, "")?;
        }
        // Answered, the proposal leaves the Inbox as an answered invitation does (issue #238);
        // that message alone, another guest's is theirs to read.
        let moved = self.tidy_meeting_mail(&account, &uid, &[], None, &[], key.as_ref());
        Ok(serde_json::json!({"uid": uid, "start": proposal.start, "end": proposal.end, "moved": moved}))
    }

    /// Turn down the proposal in the open message: its guest is told (`DECLINECOUNTER`, naming the
    /// occurrence a proposal for one was for), and the meeting stays as it is. Its mail goes where
    /// an answered invitation's does (#31).
    pub fn decline_proposal(&mut self) -> CmdResult {
        let (account, uid, proposal, guest) = self.open_proposal()?;
        let key = self.reading.as_ref().map(|r| r.key.clone());
        let meeting = match proposal.recurrence_id {
            None => self.find_event(&uid).map(|(_, e)| e.event.clone()),
            Some(at) => self.occurrence_event(&uid, at),
        };
        let Some(meeting) = meeting else {
            return Err(CmdError::Params(format!("no meeting `{uid}`")));
        };
        let config = self.account(&account).map(|a| a.config.clone()).unwrap_or_default();
        let from = meeting.organizer.as_ref().and_then(|o| config.identity(&o.email)).map(|i| i.email.clone()).unwrap_or_default();
        let mut declined = meeting.clone();
        declined.attendees = vec![guest.clone()];
        declined.description.clear();
        ical::set_reminder(&mut declined, None);
        let w = &self.mail_words;
        let subject = MailWords::fill(&w.proposal_declined, &[("summary", &meeting.summary)]);
        let body = MailWords::fill(&w.proposal_declined_body, &[("summary", &meeting.summary)]);
        let to = vec![EmailAddress::new(guest.name.clone(), guest.email.clone())];
        self.send_itip(&account, Itip { from: &from, to, method: "DECLINECOUNTER", events: &[declined], subject: &subject, body: &body })?;
        // That message alone: another guest's proposal for the same meeting is still to answer.
        let moved = self.tidy_meeting_mail(&account, &uid, &[], None, &[], key.as_ref());
        Ok(serde_json::json!({"uid": uid, "declined": guest.email, "moved": moved}))
    }

    /// The proposal in the open message, when it can be taken or turned down: the account, the
    /// meeting, the time proposed and the guest who proposed it.
    fn open_proposal(&self) -> Result<(String, String, CalEvent, Attendee), CmdError> {
        let inv = self.invite().filter(|i| i.method == "COUNTER").ok_or_else(|| CmdError::Disabled("this message proposes no new time".into()))?;
        if let Some(p) = inv.problem {
            return Err(CmdError::Disabled(p.reason().into()));
        }
        let guest = inv.replier.clone().ok_or_else(|| CmdError::Disabled(InviteProblem::NotFromGuest.reason().into()))?;
        let account = self
            .stored_parts(&inv.event.uid)
            .map(|(a, _)| a.to_string())
            .ok_or_else(|| CmdError::Disabled("the meeting isn't in your calendar".into()))?;
        Ok((account, inv.event.uid.clone(), inv.event, guest))
    }

    /// Why a proposal (the parts `msg` of a `COUNTER` from `sender`) can't be taken, if it can't:
    /// for the user's own meeting, from one of its guests (one not on the list proposes nothing),
    /// for the meeting, or the occurrence it names, as it is now. A proposal for an occurrence the
    /// series no longer has is out of date: never taken for the series.
    pub(super) fn counter_problem(&self, msg: &[&CalEvent], sender: &str) -> Option<InviteProblem> {
        let uid = msg.first().map(|e| e.uid.as_str())?;
        let (_, parts) = self.stored_parts(uid)?;
        let parts: Vec<&CalEvent> = parts.iter().map(|p| &p.event).collect();
        let master = parts.iter().find(|e| e.recurrence_id.is_none()).or_else(|| parts.first())?;
        let current = match proposed_occurrence(msg) {
            None => Some((*master).clone()),
            Some(at) => occurrence_of(&parts, at),
        };
        let on_list = |e: &CalEvent| e.attendees.iter().any(|a| same_address(&a.email, sender));
        let guest = (on_list(master) || current.as_ref().is_some_and(on_list)) && msg.iter().any(|e| on_list(e));
        if !guest {
            return Some(InviteProblem::NotFromGuest);
        }
        let Some(current) = current else { return Some(InviteProblem::OutOfDate) };
        msg.iter().any(|m| m.sequence < current.sequence).then_some(InviteProblem::OutOfDate)
    }
}
