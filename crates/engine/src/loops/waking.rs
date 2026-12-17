//! Waking the agent for an open loop: each wake begins a chat of its own, linked to the loop
//! and told where the loop stands ([`wake_text`]), its `started_by_mail` set when a reply or a
//! report woke it. Its model must be allowed the loop's account's mail, as for any chat holding
//! it, so a local-only account's loops only ever wake a model on this computer or its network.
//! Two wakes run at once, one a loop, twelve a loop and a hundred in all a day ([`Wakes`]); a
//! wake that can't begin, or whose run stops on an error, asks the person
//! ([`Trigger::WakeFailed`]).

use super::{Trigger, WakeAsk, WakeCause, wake_text};
use crate::{ContextItem, Session};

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
            if let Err(why) = ended
                && let Err(e) = self.loop_step(&l, Trigger::WakeFailed { why })
            {
                log::warn!("an open loop couldn't take that its wake failed: {e}");
            }
        }
        let day = self.clock.local_day(self.clock.now);
        while let Some((ask, over)) = self.loops.wakes.next(day) {
            self.loop_wake_begin(ask, over);
        }
    }

    /// `ask` begun, unless the day's wakes are used up (`over`): in a chat of its own.
    fn loop_wake_begin(&mut self, ask: WakeAsk, over: Option<super::Over>) {
        let Ok(item) = self.loop_item(&ask.loop_id) else { return };
        // Closed, paused or the person's own since it was asked: nothing to wake.
        if item.state.closed() || item.paused || !item.agent_works() {
            return;
        }
        let trigger = match over {
            Some(o) => Trigger::WakeFailed { why: o.said() },
            None => {
                let text = wake_text(&item, ask.cause, self.clock.now);
                let context: Vec<ContextItem> = ask.messages.iter().map(|id| ContextItem::Message { id: id.clone() }).collect();
                match self.assistant_begin(&text, &context, &item.id, &item.account, ask.cause.by_mail()) {
                    Ok(chat) => {
                        self.loops.wakes.started(&item.id, &chat);
                        Trigger::WakeRan { chat }
                    }
                    Err(e) => Trigger::WakeFailed { why: e.to_string() },
                }
            }
        };
        if let Err(e) = self.loop_step(&item.id, trigger) {
            log::warn!("an open loop couldn't take how its wake began: {e}");
        }
    }
}
