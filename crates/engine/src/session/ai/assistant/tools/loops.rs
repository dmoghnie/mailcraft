//! The open loops' tools in a chat (`mailcraft_model::loops::tools` says them to the model): which chat may
//! act on which loop, and what each call comes to. A loop's own chat (a wake) moves its loop on,
//! and no other: what arriving mail began can't reach another loop. Any chat may read the loops
//! whose account its model may read, and propose starting one (owner decision 1: approving it is
//! the thread approval).

use mailcraft_model::AiToolCall;
use mailcraft_model::loops::{ESCALATE_LOOP, FINISH_LOOP, LOOP_NOTE, LOOP_STATUS, SEND_IN_LOOP, START_LOOP, WAIT_IN_LOOP};
use serde_json::{Value, json};

use super::super::changes::{Change, loop_card_line};
use super::super::looking::said;
use super::*;

/// What a call that moved a loop on says it did, on its card.
fn done_line(name: &str) -> Phrase {
    match name {
        WAIT_IN_LOOP => phrase!("Waiting in the open loop"),
        FINISH_LOOP => phrase!("Closed the open loop"),
        ESCALATE_LOOP => phrase!("Handed the open loop to the person"),
        LOOP_NOTE => phrase!("Kept the open loop's notes"),
        _ => phrase!("Read the open loop"),
    }
}

impl Session {
    /// Loop tool `call` in chat `chat`: what it read, did or proposes, or why not.
    pub(super) fn tool_loop(&mut self, chat: &mut Chat, call: &AiToolCall) -> Outcome {
        let name = call.name.as_str();
        let given = call.input.get("loop").and_then(Value::as_str).map(str::trim).filter(|l| !l.is_empty()).map(str::to_string);
        match name {
            START_LOOP if chat.loop_id.is_some() => {
                Outcome::failed(Phrase::plain(name), "a loop's own chat doesn't start another: finish or escalate this one".into())
            }
            START_LOOP => match self.change_of(chat, name, &call.input) {
                Ok(change) => Outcome::Proposed { what: change.what(self), messages: change.ids() },
                Err(why) => Outcome::failed(Phrase::plain(name), why),
            },
            // A loop's own chat reads its loop alone: another's notes and timeline are from other
            // conversations, which a run arriving mail woke mustn't carry into its own unasked
            // (owner decision 5).
            LOOP_STATUS if chat.loop_id.as_ref().is_some_and(|own| given.as_ref().is_some_and(|g| g != own)) => {
                Outcome::failed(Phrase::plain(name), format!("this chat works on open loop {} alone", chat.loop_id.as_deref().unwrap_or_default()))
            }
            LOOP_STATUS => match given.or_else(|| chat.loop_id.clone()) {
                Some(id) => self.loop_status_said(chat, &id),
                None => {
                    let accounts: Vec<String> = self.loop_items().iter().map(|l| l.account.clone()).collect();
                    let readable: HashSet<String> = accounts.into_iter().filter(|a| self.readable_by(chat, a).is_ok()).collect();
                    let listed = self.loops_status_list(|a| readable.contains(a));
                    Outcome::ran(phrase!("Listed the open loops"), Vec::new(), listed, Value::Null)
                }
            },
            _ => {
                let Some(own) = chat.loop_id.clone() else {
                    return Outcome::failed(Phrase::plain(name), "only in an open loop's own chat, as it's woken for it".into());
                };
                if given.as_ref().is_some_and(|g| *g != own) {
                    return Outcome::failed(Phrase::plain(name), format!("this chat works on open loop {own} alone"));
                }
                if name == SEND_IN_LOOP {
                    return self.tool_send_in_loop(chat, call);
                }
                match self.loop_tool_on(&own, name, &call.input, chat.started_by_mail) {
                    Ok(result) => Outcome::ran(done_line(name), Vec::new(), result, Value::Null),
                    Err(e) => Outcome::failed(Phrase::plain(name), said(&e)),
                }
            }
        }
    }

    /// Loop `id` whole, for `chat` (its model must be allowed the loop's account's mail).
    fn loop_status_said(&mut self, chat: &Chat, id: &str) -> Outcome {
        let account = match self.loop_item(id) {
            Ok(item) => item.account,
            Err(e) => return Outcome::failed(Phrase::plain(LOOP_STATUS), said(&e)),
        };
        if let Err(why) = self.readable_by(chat, &account) {
            return Outcome::failed(Phrase::plain(LOOP_STATUS), why);
        }
        match self.loop_tool_on(id, LOOP_STATUS, &json!({}), false) {
            Ok(result) => Outcome::ran(done_line(LOOP_STATUS), Vec::new(), result, Value::Null),
            Err(e) => Outcome::failed(Phrase::plain(LOOP_STATUS), said(&e)),
        }
    }

    /// `send_in_loop`, through the gate: held in the Outbox within the thread approval, else
    /// proposed (its loop waits for the person). What the run read is weighed (owner decision 5).
    fn tool_send_in_loop(&mut self, chat: &Chat, call: &AiToolCall) -> Outcome {
        let out = match self.change_of(chat, SEND_IN_LOOP, &call.input) {
            Ok(Change::LoopSend(out)) => out,
            Ok(_) => return Outcome::failed(Phrase::plain(SEND_IN_LOOP), "that isn't a loop's message".into()),
            Err(why) => return Outcome::failed(Phrase::plain(SEND_IN_LOOP), why),
        };
        let item = match self.loop_item(&out.loop_id) {
            Ok(item) => item,
            Err(e) => return Outcome::failed(Phrase::plain(SEND_IN_LOOP), said(&e)),
        };
        let run = self.loop_run_of(chat, &item);
        let messages: Vec<String> = out.reply_to.iter().cloned().collect();
        match self.loop_send_in_chat(&out, &chat.id, &call.id, run) {
            Ok(Ok(until)) => {
                let when = mailcraft_model::dates::full_time(until, &self.clock);
                let said = format!("Held in the Outbox until {when}: it goes then unless the person cancels it.");
                Outcome::ran(phrase!("Sent in the open loop"), messages, said, Value::Null)
            }
            Ok(Err(why)) => {
                Outcome::Proposed { what: phrase!("{line} ({why})", line = loop_card_line(&out), why = Part::Reason(why.said())), messages }
            }
            Err(e) => Outcome::failed(Phrase::plain(SEND_IN_LOOP), said(&e)),
        }
    }
}
