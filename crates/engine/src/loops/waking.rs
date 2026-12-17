//! Waking the agent for an open loop: each wake begins a chat of its own, linked to the loop
//! and told where the loop stands ([`wake_text`]), its `started_by_mail` set when a reply or a
//! report woke it, or the wake carries on such mail's work (a retry or a restart of a wake mail
//! began, or a reply not yet worked on). Its model must be allowed the loop's account's mail, as for any chat holding
//! it, so a local-only account's loops only ever wake a model on this computer or its network.
//! Two wakes run at once, one a loop, twelve a loop and a hundred in all a day ([`Wakes`]); a
//! wake that can't begin, or whose run stops on an error, asks the person
//! ([`Trigger::WakeFailed`]). So does one whose run ends leaving its loop unsettled (drafting or
//! replied to, nothing else woken for it): nothing else would move it on.

use super::{LoopItem, LoopState, Trigger, WakeAsk, WakeCause, wake_text};
use crate::{ContextItem, Session};

/// What the person is told of a loop a wake left unsettled.
pub(super) const LEFT_UNSETTLED: &str = "the agent stopped without saying what's next";

/// Whether the agent's work on `item` isn't settled: drafting, or replied to, and not paused.
pub(super) fn unsettled(item: &LoopItem) -> bool {
    matches!(item.state, LoopState::Drafting | LoopState::Replied) && item.agent_works() && !item.paused
}

impl Session {
    /// The agent to be woken for loop `id`, for `cause`, pointed at `messages` (their keys' ids):
    /// begun at the next tick, when its turn comes.
    pub(crate) fn loop_wake_ask(&mut self, id: &str, cause: WakeCause, messages: Vec<String>) {
        self.loops.wakes.ask(WakeAsk { loop_id: id.to_string(), cause, messages });
    }

    /// The wakes that ended told their loops (one that stopped on an error failed), then those
    /// waiting begun, as many as may run.
    pub(crate) fn loop_wakes_run(&mut self) {
        let running = self.loops.wakes.running.clone();
        for (l, chat) in running {
            let Some(ended) = self.assistant_run_over(&chat) else { continue };
            self.loops.wakes.running.retain(|(_, c)| *c != chat);
            let Err(why) = ended else {
                self.loop_wake_ended(&l);
                continue;
            };
            let by_mail = self.assistant_by_mail(&chat);
            if let Err(e) = self.loop_step(&l, Trigger::WakeFailed { why, by_mail }) {
                log::warn!("an open loop couldn't take that its wake failed: {e}");
            }
        }
        let day = self.clock.local_day(self.clock.now);
        while let Some((ask, over)) = self.loops.wakes.next(day) {
            self.loop_wake_begin(ask, over);
        }
    }

    /// Loop `id`'s wake ended well: left unsettled, with nothing else woken for it, it asks the
    /// person.
    fn loop_wake_ended(&mut self, id: &str) {
        let Ok(item) = self.loop_item(id) else { return };
        if !unsettled(&item) || self.loops.wakes.busy(id) {
            return;
        }
        if let Err(e) = self.loop_step(id, Trigger::Escalate { why: LEFT_UNSETTLED.into() }) {
            log::warn!("an open loop its wake left unsettled couldn't ask the person: {e}");
        }
    }

    /// Chat `chat`, a wake of loop `id`, goes on (the person declined what it proposed): its end
    /// is watched as a wake's.
    pub(crate) fn loop_wake_goes_on(&mut self, id: &str, chat: &str) {
        let wakes = &mut self.loops.wakes;
        if !wakes.running.iter().any(|(_, c)| c == chat) {
            wakes.started(id, chat);
        }
    }

    /// `ask` begun, unless the day's wakes are used up (`over`): in a chat of its own.
    fn loop_wake_begin(&mut self, ask: WakeAsk, over: Option<super::Over>) {
        let Ok(item) = self.loop_item(&ask.loop_id) else { return };
        // Closed, paused or the person's own since it was asked: nothing to wake.
        if item.state.closed() || item.paused || !item.agent_works() {
            return;
        }
        // Replied to, what it works on is the reply, whoever woke it (the person resuming it).
        // Started, or written into, by a run arriving mail began, what it's told may be mail's.
        let by_mail = ask.cause.by_mail() || item.state == LoopState::Replied || item.started_by_mail;
        let trigger = match over {
            Some(o) => Trigger::WakeFailed { why: o.said(), by_mail },
            None => {
                let text = wake_text(&item, ask.cause, self.clock.now);
                let context: Vec<ContextItem> = ask.messages.iter().map(|id| ContextItem::Message { id: id.clone() }).collect();
                match self.assistant_begin(&text, &context, &item.id, &item.account, by_mail) {
                    Ok(chat) => {
                        self.loops.wakes.started(&item.id, &chat);
                        Trigger::WakeRan { chat }
                    }
                    Err(e) => Trigger::WakeFailed { why: e.to_string(), by_mail },
                }
            }
        };
        if let Err(e) = self.loop_step(&item.id, trigger) {
            log::warn!("an open loop couldn't take how its wake began: {e}");
        }
    }
}
