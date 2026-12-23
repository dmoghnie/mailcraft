//! `start_loop`, checked as the loop it asks for, and said on its card as what the person
//! approves with it (owner decision 1): the first message and its recipients, then how many
//! follow-ups to them in that conversation, for how many days.

use mailcraft_model::loops::{
    APPROVAL_DAYS, APPROVAL_DAYS_DEFAULT, FOLLOW_UPS_DEFAULT, FOLLOW_UPS_MOST, GOAL_MOST, LoopOutgoing, LoopStart, START_LOOP,
};

use super::loop_send::{addresses_in, loop_message_of};
use super::*;
use crate::CmdError;

/// How far ahead its deadline may be.
const REPLY_BY_MOST: i64 = 365 * DAY;
const DAY: i64 = 86_400;

/// Param `name`, a whole number in `range`; `default` when it isn't given.
fn number(input: &Value, name: &str, default: i64, range: std::ops::RangeInclusive<i64>) -> Result<i64, String> {
    match input.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(n) => n.as_i64().filter(|n| range.contains(n)).ok_or_else(|| format!("`{name}`: {} to {}", range.start(), range.end())),
    }
}

/// `start`'s line on its card: what the person approves.
pub(super) fn card_line(start: &LoopStart, recipients: &[String]) -> Phrase {
    let people = if recipients.is_empty() { Part::Phrase(phrase!("them")) } else { Part::Text(recipients.join(", ")) };
    let then = phrase!(
        "then up to {n} follow-ups to {people} in this conversation for {days} days without asking again",
        n = u64::from(start.follow_ups),
        people = people.clone(),
        days = start.days
    );
    let goal = start.goal.as_str();
    match &start.first {
        Some(first) => match first.subject.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(about) => phrase!(
                "Start an open loop: {goal}. Send {people} “{subject}” now, {then}",
                goal = goal,
                people = people,
                subject = about,
                then = then
            ),
            None => phrase!("Start an open loop: {goal}. Send {people} now, {then}", goal = goal, people = people, then = then),
        },
        None => phrase!("Start an open loop: {goal}. Follow the conversation, {then}", goal = goal, then = then),
    }
}

impl Session {
    /// `start_loop`'s call `call` in chat `chat`, waiting for the person, changed by them before
    /// they approve it: up to `follow_ups` (0 to 10) after its first message, for `days` (1 to
    /// 90), each as it was where it's `None`. What it's made from once approved says them from
    /// now (the model's call, or a script's run), and so does its card. With `track`, its first
    /// message is taken out of it (its text, subject and whom it went to): what's left follows
    /// the conversation that message answered, and sends nothing.
    pub(crate) fn loop_start_terms(
        &mut self,
        chat: &str,
        call: &str,
        follow_ups: Option<i64>,
        days: Option<i64>,
        track: bool,
    ) -> Result<(), CmdError> {
        let set = |input: &mut Value| -> bool {
            let Some(o) = input.as_object_mut() else { return false };
            if track {
                for dropped in ["body", "subject", "to", "cc"] {
                    o.remove(dropped);
                }
            }
            if let Some(n) = follow_ups {
                o.insert("follow_ups".into(), json!(n));
            }
            if let Some(n) = days {
                o.insert("days".into(), json!(n));
            }
            true
        };
        let mut c = self.take_chat(chat)?;
        let waits = c.runs.iter().any(|r| r.call == call && r.tool == START_LOOP && r.state == RunState::Proposed);
        let mut found = false;
        if waits && let Some(t) = c.turns.last_mut() {
            for k in t.turn.calls.iter_mut().filter(|k| k.id == call && k.name == START_LOOP) {
                found |= set(&mut k.input);
            }
        }
        let model_input = c.turns.last().and_then(|t| t.turn.calls.iter().find(|k| k.id == call)).map(|k| k.input.clone());
        let mut inputs = Vec::new();
        for r in c.runs.iter_mut().filter(|r| r.call == call && r.tool == START_LOOP && r.state == RunState::Proposed) {
            // A script's: what it's made from is the run's own.
            if !r.input.is_null() {
                found |= set(&mut r.input);
            }
            inputs.push(if r.input.is_null() { model_input.clone() } else { Some(r.input.clone()) });
        }
        // Its card says what's approved now, as it was checked when proposed.
        let lines: Vec<Option<Phrase>> = inputs
            .iter()
            .map(|input| match input.as_ref().map(|i| self.loop_start_of(&c, i)) {
                Some(Ok(Change::StartLoop(start, recipients))) => Some(card_line(&start, &recipients)),
                _ => None,
            })
            .collect();
        for (r, line) in c.runs.iter_mut().filter(|r| r.call == call && r.tool == START_LOOP && r.state == RunState::Proposed).zip(lines) {
            if let Some(line) = line {
                r.say(line);
            }
        }
        self.put_chat(c);
        if found { Ok(()) } else { Err(CmdError::Disabled("that open loop doesn't wait for approval any more".into())) }
    }

    /// The open loop proposed as call `call` of chat `chat`, still waiting for the person,
    /// checked as it would be made.
    pub(crate) fn loop_start_proposed(&mut self, chat: &str, call: &str) -> Result<LoopStart, CmdError> {
        let c = self.assistant_chat(chat)?.clone();
        let proposed = c.proposals().into_iter().find(|p| p.id == call && p.name == START_LOOP);
        let proposed = proposed.ok_or_else(|| CmdError::Disabled("that open loop doesn't wait for approval any more".into()))?;
        match self.change_to_make(&c, START_LOOP, &proposed.input, &[]) {
            Ok(Change::StartLoop(start, _)) => Ok(*start),
            Ok(_) => Err(CmdError::Failed("that isn't an open loop to start".into())),
            Err(why) => Err(CmdError::Failed(why)),
        }
    }

    /// `start_loop`'s `input`, in chat `chat`, checked as the loop it asks for: its account one
    /// the chat's model may read, its messages ones the chat saw.
    pub(super) fn loop_start_of(&mut self, chat: &Chat, input: &Value) -> Result<Change, String> {
        let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let goal = s("goal").ok_or("`goal` is required")?;
        if goal.chars().count() > GOAL_MOST {
            return Err(format!("`goal`: at most {GOAL_MOST} characters"));
        }
        let reply_to = match s("reply_to") {
            Some(id) => Some(chat.message_named(id).ok_or("`reply_to` must be a message's id, as the tools give it")?),
            None => None,
        };
        let account = match (s("account"), &reply_to) {
            (Some(a), Some(k)) if a != k.account => return Err("`account`: the account of the message it answers".into()),
            (_, Some(k)) => k.account.clone(),
            (Some(a), None) => a.to_string(),
            (None, None) => match chat.accounts.as_slice() {
                [one] => one.clone(),
                _ => return Err("`account` is required: the account it writes from".into()),
            },
        };
        if self.account(&account).is_none() {
            return Err(format!("there's no account `{}`", account.chars().take(64).collect::<String>()));
        }
        self.readable_by(chat, &account)?;
        let follow_ups = number(input, "follow_ups", FOLLOW_UPS_DEFAULT.into(), 0..=FOLLOW_UPS_MOST.into())?;
        let days = number(input, "days", APPROVAL_DAYS_DEFAULT, APPROVAL_DAYS)?;
        let reply_by = match s("reply_by") {
            Some(text) => Some(self.reply_by_of(text)?),
            None => None,
        };
        let first = match input.get("body").and_then(Value::as_str).filter(|b| !b.trim().is_empty()) {
            Some(_) => {
                let (to, cc) = (addresses_in(input, "to")?, addresses_in(input, "cc")?);
                let (body, subject) = loop_message_of(input)?;
                if reply_to.is_none() && (to.is_empty() || subject.is_none()) {
                    return Err("a first message needs `to` and `subject`, or `reply_to` to answer a message".into());
                }
                Some(LoopOutgoing {
                    loop_id: String::new(),
                    body,
                    to,
                    cc,
                    subject,
                    reply_to: reply_to.as_ref().map(MessageKey::to_id),
                    files: Vec::new(),
                })
            }
            None if reply_to.is_some() => None,
            None => return Err("give its first message (`body`), or `reply_to`: the conversation it follows".into()),
        };
        let follows = if first.is_none() { reply_to.as_ref().map(MessageKey::to_id) } else { None };
        let start = LoopStart {
            chat: chat.id.clone(),
            started_by_mail: chat.started_by_mail,
            goal: goal.to_string(),
            account,
            first,
            follows,
            follow_ups: u8::try_from(follow_ups).unwrap_or(FOLLOW_UPS_DEFAULT),
            days,
            reply_by,
        };
        let recipients = self.loop_start_recipients(&start).map_err(|e| said(&e))?;
        if recipients.is_empty() {
            return Err("nobody to write to: give `to`".into());
        }
        Ok(Change::StartLoop(Box::new(start), recipients))
    }

    /// A deadline the agent gave: a day (its end) or a day and a time, to come, within a year.
    fn reply_by_of(&self, text: &str) -> Result<i64, String> {
        let (at, all_day) = crate::parse_local(text, &self.clock).ok_or("`reply_by`: a day (YYYY-MM-DD) or a day and a time (YYYY-MM-DDTHH:MM)")?;
        let at = if all_day { self.clock.utc(at.saturating_add(DAY - 1)) } else { at };
        if at <= self.clock.now {
            return Err("`reply_by` has passed".into());
        }
        if at > self.clock.now.saturating_add(REPLY_BY_MOST) {
            return Err("`reply_by`: within a year".into());
        }
        Ok(at)
    }
}
