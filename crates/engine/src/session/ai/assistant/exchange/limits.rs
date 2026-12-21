//! The limits of a reply, as its model knows them, so it paces itself rather than being cut off
//! mid-thought. Its system prompt says them ([`told`]: the same each time, never the clock);
//! once one nears, what the tools give back ends with how much is left ([`Session::nearing`]);
//! and at one (its steps, its tokens or its time) no more tools run: the model is asked once
//! more, to sum up what it found and did and what's left ([`WRAP_UP`]), and the reply ends with
//! that. At what its model may cost for a reply it stops at once, as nothing more may be spent.

use super::*;

/// From how many steps left the model is told.
const STEPS_NEAR: u32 = 4;
/// From what share of its tokens, time or cost used the model is told, in percent.
const NEAR_PERCENT: u64 = 75;
/// What a note to the model on its limits begins with, after what its tools gave.
const NOTE_HEAD: &str = "[MailCraft: this reply ";
/// The longest such note, in bytes: a longer tail is what a tool gave, never a note.
const NOTE_MOST: usize = 1024;
/// What the model is told as its reply reaches a limit, after what its calls came to.
const WRAP_UP: &str = "No more tools run in this reply. Answer now, without calling any: say what you found and did, and what's left to do, so the person can go on from there.";

/// What the model's system prompt says of the limits of a reply with `profile`, in a chat whose
/// replies take at most `steps` steps ([`Session::steps_most`]).
pub(super) fn told(profile: &AiProfile, steps: u32) -> String {
    let minutes = profile.reply_seconds() / 60;
    let cost = if profile.spend_reply.is_some() { ", and at most what its model may cost for one" } else { "" };
    format!(
        "Each reply to what the person says takes at most {steps} steps (answers that call tools, at most {CALLS_MOST} calls each), {REPLY_TOKENS_MOST} tokens read and written, and {minutes} minutes{cost}: plan to finish within them, and keep a task of several steps in update_plan. As a limit nears, what the tools give back says how much is left: then finish what's in hand and answer. At a limit no more tools run, and you're asked to sum up."
    )
}

/// `content`, what a tool gave with a note on the reply's limits after it ([`with_note`]), cut
/// to `chars` characters before the note: a result cut to fit a model's context keeps what the
/// model is told of its limits.
pub(in crate::session::ai::assistant) fn cut_keeping_note(content: &str, chars: usize) -> String {
    let head = format!("\n\n{NOTE_HEAD}");
    let at = content.rfind(&head).filter(|at| content.len().saturating_sub(*at) <= NOTE_MOST);
    match at.and_then(|at| Some((content.get(..at)?, content.get(at..)?))) {
        Some((given, note)) => format!("{}{note}", cut(given, chars.saturating_sub(note.chars().count()))),
        None => cut(content, chars),
    }
}

/// What a tool gave (`content`), with `note` on the reply's limits after it.
pub(super) fn with_note(content: &str, note: &str) -> String {
    format!("{content}\n\n{note}")
}

/// `n` of `most` used, in percent (none: no most).
fn percent(n: u64, most: u64) -> Option<u64> {
    n.saturating_mul(100).checked_div(most)
}

/// How far the reply chat `chat` is working on has come, for the window's one line while it
/// works: the steps it has taken (answers that called tools) of the most it may, when it began
/// (Unix seconds; 0: not known), and what it has cost so far, where its model's prices are known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplyProgress {
    pub steps: u32,
    pub steps_most: u32,
    pub began: i64,
    pub cost: Option<u64>,
}

impl Session {
    /// How far chat `chat`'s reply has come while it works (none: no such chat). The steps are
    /// counted since the person last said something, as its limit counts them.
    pub fn reply_progress(&self, chat: &str) -> Option<ReplyProgress> {
        let c = self.ai.assistant.chats.get(chat)?;
        let a = &self.ai.assistant;
        let going = self.latest_chat_trace(chat).filter(|r| r.end == TraceEnd::Going);
        Some(ReplyProgress {
            steps: a.steps.get(chat).copied().unwrap_or(0),
            steps_most: self.steps_most(c),
            began: going.map_or(0, |r| r.began),
            cost: going.and_then(|r| r.cost),
        })
    }
}

impl Session {
    /// The most steps chat `chat` takes in a reply: a helper's fewer ([`helpers::HELPER_STEPS_MOST`]); a
    /// chat working in a browser more ([`BROWSER_STEPS_MOST`]); else [`STEPS_MOST`].
    pub(in crate::session::ai::assistant) fn steps_most(&self, chat: &Chat) -> u32 {
        if chat.helper.is_some() {
            helpers::HELPER_STEPS_MOST
        } else if self.browser_route(chat) {
            BROWSER_STEPS_MOST
        } else {
            STEPS_MOST
        }
    }

    /// Whether chat `chat` works in a browser: it holds Chrome's tools (a connection Chrome took,
    /// Chrome its browser), or its browser is CEF or agent-browser, scripts may use it, and a kept
    /// script that's on calls `browser()`. Never a helper, a loop's run or a run arriving mail
    /// started: those keep their own limits.
    pub(in crate::session::ai::assistant) fn browser_route(&self, chat: &Chat) -> bool {
        use mailcraft_model::job::BrowserTarget;
        if chat.helper.is_some() || chat.loop_id.is_some() || chat.started_by_mail {
            return false;
        }
        if !self.chrome_offered(chat).is_empty() {
            return true;
        }
        let scripted = matches!(self.prefs.ai.browser_for_chat(chat), Some(BrowserTarget::Cef | BrowserTarget::AgentBrowser));
        scripted && self.prefs.ai.script_browser_on && self.kept_loaded().iter().any(|k| !k.off && !k.retired && k.code.contains("browser("))
    }

    /// What's left of chat `chat`'s reply, said to its model once a limit nears (none: none
    /// does): its steps, its tokens, its time and what it may cost, as `profile` allows. A
    /// helper's are its own steps, and its parent's reply's others, as its parent's profile allows.
    pub(super) fn nearing(&self, chat: &Chat, profile: &AiProfile) -> Option<String> {
        let a = &self.ai.assistant;
        let parent = self.helper_parent(chat);
        let (owner, profile) = parent.as_ref().map_or((chat.id.as_str(), profile), |(c, p)| (c.id.as_str(), p));
        let mut left = Vec::new();
        let steps = self.steps_most(chat).saturating_sub(a.steps.get(&chat.id).copied().unwrap_or(0));
        if steps <= STEPS_NEAR {
            left.push(match steps {
                0 => "no more steps that call tools".to_string(),
                1 => "1 more step that calls tools".to_string(),
                n => format!("{n} more steps that call tools"),
            });
        }
        if let Some(used) = a.traces.used(owner) {
            if percent(used.tokens, REPLY_TOKENS_MOST).is_some_and(|p| p >= NEAR_PERCENT) {
                left.push(format!("about {} tokens", REPLY_TOKENS_MOST.saturating_sub(used.tokens)));
            }
            let most = profile.reply_seconds();
            let taken = self.clock.now.saturating_sub(used.since).max(0);
            let share = percent(u64::try_from(taken).unwrap_or(0), u64::try_from(most).unwrap_or(0));
            if share.is_some_and(|p| p >= NEAR_PERCENT) {
                let minutes = most.saturating_sub(taken).saturating_add(59) / 60;
                left.push(if minutes == 1 { "about a minute".to_string() } else { format!("about {minutes} minutes") });
            }
            if let (Some(cost), Some(most)) = (used.cost, profile.spend_reply)
                && percent(cost, most).is_some_and(|p| p >= NEAR_PERCENT)
            {
                left.push("little of what its model may cost for one reply".into());
            }
        }
        (!left.is_empty())
            .then(|| format!("{NOTE_HEAD}nears its limits. Left: {}. Finish what's in hand and answer, saying what's left to do.]", left.join("; ")))
    }

    /// Chat `chat`'s reply reached `limit`, short of what it may cost: its calls aren't made,
    /// and its model is asked once more, to sum up. Whether it was (once a reply).
    pub(super) fn wrap_up(&mut self, chat: &Chat, limit: ReplyLimit) -> bool {
        if limit == ReplyLimit::Money || self.ai.assistant.wrapping.contains_key(&chat.id) || self.past_cost(chat) {
            return false;
        }
        self.ai.assistant.wrapping.insert(chat.id.clone(), limit);
        true
    }

    /// Whether chat `chat`'s reply has cost what its model may cost for one: a limit reached
    /// with it (its steps or its tokens, which are looked at first) is no reason to spend more.
    /// A helper's is its parent's reply's (`helpers/spending.rs`).
    pub(in crate::session::ai::assistant) fn past_cost(&self, chat: &Chat) -> bool {
        let (id, most) = match self.helper_parent(chat) {
            Some((parent, profile)) => (parent.id.as_str(), profile.spend_reply),
            None if chat.helper.is_some() => return false,
            None => (chat.id.as_str(), self.assistant_profile(chat).ok().and_then(|p| p.spend_reply)),
        };
        let cost = self.ai.assistant.traces.used(id).and_then(|u| u.cost);
        matches!((cost, most), (Some(cost), Some(most)) if cost >= most)
    }

    /// Chat `id`'s reply, past what its model may cost for one (summing up its start took it
    /// there), stopped there rather than asked on. Whether it was.
    pub(in crate::session::ai::assistant) fn stopped_at_cost(&mut self, id: &str) -> bool {
        let Some(chat) = self.ai.assistant.chats.get(id) else { return false };
        if !self.past_cost(chat) {
            return false;
        }
        let error = stopped_at(&self.limit_said(chat, ReplyLimit::Money));
        let now = self.clock.now;
        let a = &mut self.ai.assistant;
        a.wrapping.remove(id);
        if let Some(c) = a.chats.get_mut(id) {
            c.error = Some(error);
            c.answer_due = false;
            a.traces.end(c, TraceEnd::Limit, Some(ReplyLimit::Money), now);
        }
        self.assistant_changed(id);
        true
    }

    /// What the model is told with what its calls came to, as a limit nears or is reached.
    pub(super) fn limits_note(&self, chat: &Chat) -> Option<String> {
        let profile = self.assistant_profile(chat).ok()?;
        if let Some(l) = self.ai.assistant.wrapping.get(&chat.id) {
            return Some(format!("{NOTE_HEAD}stopped after {}. {WRAP_UP}]", self.limit_said(chat, *l)));
        }
        self.nearing(chat, &profile)
    }
}
