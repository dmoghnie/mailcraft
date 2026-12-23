//! Where a chat stands once its reply is no longer going (fork issue 191): why it ended (the
//! person stopped it, its question failed, a limit of one reply, its model's own budget), what
//! the reply did before that and what's left of its plan, whether the outcome of a send it
//! belongs to is unknown, and what can be done about it, by what failed: the answer asked for
//! again (and of which model), its automation run again, or a send's status checked. While a
//! send is unsettled the chat isn't asked again, so nothing is written on top of it. Read only:
//! the window says it, and the commands it names do the work.

use super::*;
use crate::session::ai::budget::BudgetUsed;

/// Why a chat's last reply isn't going on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplyEnd {
    /// It answered, still works, or waits on the person's decisions: nothing to recover.
    Settled,
    /// The person stopped it.
    Stopped,
    /// A question to its model failed, or couldn't be asked: the chat says why.
    Failed,
    /// A limit of one reply was reached: which, and its cap (steps; tokens; seconds; or what
    /// the reply may cost, in millionths).
    Limit { limit: ReplyLimit, cap: u64 },
    /// Its model has used a budget of its own: the model's name, which budget, and the model
    /// it falls back to that has budget left and this chat's mail may go to, by profile id
    /// (none: there's none).
    Budget { model: String, budget: BudgetUsed, fallback: Option<String> },
}

/// What a chat's last reply did before it ended, counted from its tool calls: the reply from
/// what the person last said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplyDid {
    /// The changes made (approved, or under Always allow) and not undone since, by call.
    pub made: Vec<String>,
    /// Changes made and undone since.
    pub undone: usize,
    /// What it read or looked up that ran.
    pub read: usize,
    /// The calls that failed, by call.
    pub failed: Vec<String>,
    /// Changes proposed that still wait on the person, and those declined.
    pub waiting: usize,
    pub declined: usize,
    /// The steps of its plan what happened doesn't bear out yet, as the model wrote them.
    pub left: Vec<String>,
}

impl ReplyDid {
    /// Whether there's anything to say of it.
    pub fn is_empty(&self) -> bool {
        self.made.is_empty()
            && self.undone == 0
            && self.read == 0
            && self.failed.is_empty()
            && self.waiting == 0
            && self.declined == 0
            && self.left.is_empty()
    }
}

/// What can be done about a chat that isn't going on, by what failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recover {
    /// Nothing: it answers, waits on the person, or what's said next goes on from here.
    Nothing,
    /// A send's outcome isn't known: its loop's sending status is checked first (`loop.checkSend`).
    CheckSend { loop_id: String },
    /// Its automation is run again, in a run of its own (`automation.run`): one run by hand or
    /// by its schedule, which was given no mail.
    RunAgain { automation: String },
    /// Its model is asked again as the chat is (`assistant.retry`): the model that would be
    /// asked, by profile id. What the reply already changed stays as it is.
    RetryAnswer { profile: String },
}

/// Where a chat stands: why it ended, what it did, and what can be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatStanding {
    pub end: ReplyEnd,
    pub did: ReplyDid,
    /// An answer stopped as it came is kept: the last turn, or a version to go back to.
    pub partial: bool,
    pub recover: Recover,
}

impl Chat {
    /// The calls of its last reply: those of its turns from what the person last said.
    fn reply_calls(&self) -> HashSet<&str> {
        let from = self.turns.iter().rposition(|t| t.turn.role == AiRole::User && !t.turn.text.trim().is_empty()).unwrap_or(0);
        self.turns.iter().skip(from).flat_map(|t| t.turn.calls.iter().map(|c| c.id.as_str())).collect()
    }

    /// What its last reply did ([`ReplyDid`]).
    pub fn reply_did(&self) -> ReplyDid {
        let calls = self.reply_calls();
        let mut did = ReplyDid::default();
        let theirs = |r: &&ToolRun| calls.contains(r.call.as_str()) || r.part_of.as_deref().is_some_and(|p| calls.contains(p));
        for r in self.runs.iter().filter(theirs).filter(|r| r.tool != PLAN_TOOL) {
            match r.state {
                RunState::Done if r.undone => did.undone = did.undone.saturating_add(1),
                RunState::Done => did.made.push(r.call.clone()),
                RunState::Ran => did.read = did.read.saturating_add(1),
                RunState::Failed => did.failed.push(r.call.clone()),
                RunState::Proposed | RunState::Waiting | RunState::PutOff => did.waiting = did.waiting.saturating_add(1),
                RunState::Declined => did.declined = did.declined.saturating_add(1),
            }
        }
        if let Some(plan) = &self.plan {
            // The first of its done steps that what happened bears out are done; the rest is left.
            let mut confirmed = self.plan_confirmed();
            for item in &plan.items {
                if item.state == PlanState::Done && confirmed > 0 {
                    confirmed = confirmed.saturating_sub(1);
                } else {
                    did.left.push(item.text.clone());
                }
            }
        }
        did
    }

    /// Whether an answer stopped as it came is kept in it: its last turn, or a version of the
    /// chat from some turn on whose last turn was stopped.
    pub fn keeps_partial(&self) -> bool {
        let stopped = |turns: &[ChatTurn]| turns.last().is_some_and(|t| t.stopped && !t.turn.text.trim().is_empty());
        stopped(&self.turns) || self.forks.iter().any(|f| f.versions.iter().any(|v| stopped(&v.turns)))
    }
}

impl Session {
    /// The profile chat `chat` asks before any it falls back to: the one chosen for it, its
    /// agent's, or the one chat work goes to.
    fn first_profile(&self, chat: &Chat) -> Option<&AiProfile> {
        let ai = &self.prefs.ai;
        if let Some(id) = &chat.profile {
            return ai.profile(id);
        }
        let agents = self.agent_told(chat).profile;
        let first = agents.as_deref().and_then(|id| ai.profile(id));
        first.or_else(|| ai.uses.get(&AiTask::Chat).and_then(|id| ai.profile(id))).or_else(|| ai.profiles.first())
    }

    /// Why chat `chat`'s last reply isn't going on ([`ReplyEnd`]).
    fn reply_end(&self, chat: &Chat) -> ReplyEnd {
        let a = &self.ai.assistant;
        if a.asking(&chat.id).is_some() || a.summarising(&chat.id).is_some() || chat.helper.is_some() {
            return ReplyEnd::Settled;
        }
        // Its model can't be asked for its budget: said whatever ended the reply before.
        if let (Err(_), Some(first)) = (self.own_profile(chat), self.first_profile(chat))
            && let Some(budget) = self.ai_budget(first)
        {
            let spent = self.ai_spent();
            let fallback = self.prefs.ai.allowed_for_all(first, &chat.accounts, &spent).map(|p| p.id.clone());
            return ReplyEnd::Budget { model: first.name.clone(), budget, fallback };
        }
        let trace = self.latest_chat_trace(&chat.id);
        match trace.map(|t| (t.end, t.limit)) {
            Some((TraceEnd::Limit, Some(limit))) => {
                let profile = self.own_profile(chat).ok();
                let cap = match limit {
                    ReplyLimit::Steps => u64::from(self.steps_most(chat)),
                    ReplyLimit::Tokens => REPLY_TOKENS_MOST,
                    ReplyLimit::Time => u64::try_from(profile.as_ref().map_or(REPLY_SECONDS_MOST, AiProfile::reply_seconds)).unwrap_or(0),
                    ReplyLimit::Money => profile.as_ref().and_then(|p| p.spend_reply).unwrap_or(0),
                };
                ReplyEnd::Limit { limit, cap }
            }
            Some((TraceEnd::Stopped, _)) if chat.can_ask_again() || chat.turns.last().is_some_and(|t| t.stopped) => ReplyEnd::Stopped,
            Some((TraceEnd::Failed | TraceEnd::ContextFull | TraceEnd::ProviderContextFull, _)) if chat.error.is_some() => ReplyEnd::Failed,
            _ if chat.error.is_some() => ReplyEnd::Failed,
            _ => ReplyEnd::Settled,
        }
    }

    /// Where chat `id` stands ([`ChatStanding`]); none: no such chat.
    pub fn chat_standing(&self, id: &str) -> Option<ChatStanding> {
        let chat = self.ai.assistant.chats.get(id)?;
        let end = self.reply_end(chat);
        let busy = self.ai.assistant.asking(id).is_some() || self.ai.assistant.summarising(id).is_some();
        let recover = if let Some(l) = self.loop_unsettled_of(chat) {
            Recover::CheckSend { loop_id: l.id.clone() }
        } else if busy || chat.helper.is_some() || !chat.can_ask_again() {
            Recover::Nothing
        } else if let Some(name) = chat.automation.clone().filter(|_| !chat.started_by_mail && chat.loop_id.is_none()) {
            Recover::RunAgain { automation: name }
        } else {
            match self.own_profile(chat) {
                Ok(p) => Recover::RetryAnswer { profile: p.id },
                // Its model can't be asked: what ended it says why, and what's allowed.
                Err(_) => Recover::Nothing,
            }
        };
        Some(ChatStanding { end, did: chat.reply_did(), partial: chat.keeps_partial(), recover })
    }

    /// Whether chat `chat` belongs to a loop whose send's outcome isn't known: its model isn't
    /// asked again until that's reconciled.
    pub(super) fn send_unsettled_for(&self, chat: &Chat) -> bool {
        self.loop_unsettled_of(chat).is_some()
    }
}
