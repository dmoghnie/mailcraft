//! What a helper spends, counted against the reply of the chat that started it (owner decision
//! 9): its tokens, time and cost added to its parent's, and held to its parent's limits. A
//! helper's own limit is its steps ([`HELPER_STEPS_MOST`]); its tokens, its time and what it may
//! cost are those of its parent's reply, so a helper reaching one says it's the assistant's.
//! Each question is recorded for what it was ([`HELPER_PURPOSE`]), so AI settings › Spending
//! counts it with its parent's feature, and its own model's budgets hold as for any question.

use super::*;
use crate::session::ai::assistant::trace::Used;
use crate::session::ai::budget::{AUTOMATION_HELPER_PURPOSE, AUTOMATION_PURPOSE, HELPER_PURPOSE};

/// What a question of chat `chat` is recorded as being for (`ai-log.json`, budget history):
/// `own`, the assistant's, unless it's an automation's chat or a helper.
pub(in crate::session::ai::assistant) fn purpose_of(chat: &Chat, own: &'static str) -> &'static str {
    match (chat.helper.is_some(), chat.automation_origin.is_some()) {
        (true, true) => AUTOMATION_HELPER_PURPOSE,
        (true, false) => HELPER_PURPOSE,
        (false, true) => AUTOMATION_PURPOSE,
        (false, false) => own,
    }
}

/// What a reply used between `before` and `after`: tokens read and written, and its cost.
fn spent_between(before: Option<Used>, after: Used) -> (u64, u64, Option<u64>) {
    let (read, written, cost) = before.map_or((0, 0, None), |b| (b.read, b.written, b.cost));
    let cost = after.cost.map(|c| c.saturating_sub(cost.unwrap_or(0)));
    (after.read.saturating_sub(read), after.written.saturating_sub(written), cost)
}

impl Session {
    /// Helper chat `chat` was answered, its reply having used `before` until then: what the
    /// answer used counts in its parent's reply too. The limit of its parent's reply that's
    /// reached now, if one.
    pub(in crate::session::ai::assistant) fn helper_heard(&mut self, chat: &Chat, before: Option<Used>) -> Option<ReplyLimit> {
        let h = chat.helper.as_ref()?;
        if let Some(after) = self.ai.assistant.traces.used(&chat.id) {
            let (read, written, cost) = spent_between(before, after);
            self.ai.assistant.traces.add_used(&h.parent, read, written, cost);
        }
        self.tree_over(chat)
    }

    /// What a question asked for chat `id` besides its answers (summing up its start, a
    /// server's question) read, wrote and cost: counted with its reply, and a helper's with its
    /// parent's too.
    pub(in crate::session::ai::assistant) fn reply_used(&mut self, id: &str, read: u64, written: u64, cost: Option<u64>) {
        let a = &mut self.ai.assistant;
        a.traces.add_used(id, read, written, cost);
        if let Some(parent) = a.chats.get(id).and_then(|c| c.helper.as_ref()).map(|h| h.parent.clone()) {
            a.traces.add_used(&parent, read, written, cost);
        }
    }

    /// Helper `chat`'s parent chat and the profile it asks, if it's a helper and its parent is
    /// there.
    pub(in crate::session::ai::assistant) fn helper_parent(&self, chat: &Chat) -> Option<(&Chat, AiProfile)> {
        let parent = self.ai.assistant.chats.get(&chat.helper.as_ref()?.parent)?;
        Some((parent, self.assistant_profile(parent).ok()?))
    }

    /// The limit of its parent's reply that helper `chat`'s work has reached, all told (none:
    /// none, or it's no helper): its tokens, its time since the person last said or decided
    /// something in it, or what its parent's model may cost for one.
    pub(in crate::session::ai::assistant) fn tree_over(&self, chat: &Chat) -> Option<ReplyLimit> {
        let (parent, profile) = self.helper_parent(chat)?;
        self.reply_over(parent, &profile)
    }

    /// The limit chat `id`'s reply going now has reached, its helpers' work counted in it (none:
    /// none, or no reply of its is going): a helper waiting to start for it never starts then.
    pub(super) fn parent_over(&self, id: &str) -> Option<ReplyLimit> {
        let parent = self.ai.assistant.chats.get(id)?;
        self.reply_over(parent, &self.assistant_profile(parent).ok()?)
    }

    /// The limit chat `parent`'s reply going now has reached, asking `profile`: its tokens, its
    /// time since the person last said or decided something in it, or what it may cost.
    fn reply_over(&self, parent: &Chat, profile: &AiProfile) -> Option<ReplyLimit> {
        let used = self.ai.assistant.traces.used(&parent.id)?;
        if used.tokens > REPLY_TOKENS_MOST {
            Some(ReplyLimit::Tokens)
        } else if self.clock.now.saturating_sub(used.since) > profile.reply_seconds() {
            Some(ReplyLimit::Time)
        } else if profile.spend_reply.is_some_and(|most| used.cost.unwrap_or(0) >= most) {
            Some(ReplyLimit::Money)
        } else {
            None
        }
    }

    /// Why chat `chat`'s reply stopped at `limit`, "after …": a helper's steps are its own, and
    /// its other limits its parent's reply's.
    pub(in crate::session::ai::assistant) fn limit_said(&self, chat: &Chat, limit: ReplyLimit) -> String {
        let steps = self.steps_most(chat);
        let own = || self.assistant_profile(chat).ok().map_or(REPLY_SECONDS_MOST, |p| p.reply_seconds());
        if chat.helper.is_none() || limit == ReplyLimit::Steps {
            return limit.said(steps, own());
        }
        let seconds = self.helper_parent(chat).map_or_else(own, |(_, p)| p.reply_seconds());
        match limit {
            ReplyLimit::Tokens => format!("{}, with the assistant's reply it works for", limit.said(steps, seconds)),
            ReplyLimit::Time => format!("{}, the time the assistant's reply it works for may take", limit.said(steps, seconds)),
            _ => "costing what the assistant's reply it works for may cost".into(),
        }
    }
}
