//! Helpers started and ended: the calls of `delegate` queued, each helper started as places free
//! up, and its answer given back to the call that started it. Never started inside a chat's
//! calls, while that chat is taken out to work on (what's written to it then would be lost):
//! from the end of an answer heard, a decision or a chat going on, and from the session's tick.
//! The network layer waits for only a few answers at once and refuses the rest: helpers start
//! while fewer than [`QUESTIONS_AT_ONCE`] questions wait, [`HELPERS_AT_ONCE`] at most, so the
//! person's own chats keep a place.

use std::collections::{BTreeMap, VecDeque};

use super::*;
use crate::session::ai::assistant::ContextItem;

/// The most helpers at work at once, in every chat.
const HELPERS_AT_ONCE: usize = 2;
/// A helper starts while fewer questions than this wait for a model: one fewer than the network
/// layer takes at once (`net/src/worker/ai.rs`).
const QUESTIONS_AT_ONCE: usize = 3;
/// The most of a helper's answer its parent's model is given, in characters: the whole is in the
/// helper's chat.
const ANSWER_CHARS_MOST: usize = 6_000;
/// The most messages and other finds of a helper's the call that started it carries, for its
/// parent's links.
const SEEN_MOST: usize = 500;
const FOUND_MOST: usize = 200;

/// A helper waiting to start.
pub(in crate::session::ai::assistant) struct HelperAsk {
    pub parent: String,
    pub call: String,
    pub title: String,
    pub task: String,
    pub helper: HelperOf,
    /// The messages it starts from, by full id.
    pub pointed: Vec<String>,
    /// The accounts whose mail its parent held as it was asked for: in its task, so its too.
    pub holds: Vec<String>,
}

/// The helpers waiting to start, and those at work, by chat: the chat and call that started each.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct Helpers {
    queue: VecDeque<HelperAsk>,
    running: BTreeMap<String, (String, String)>,
    /// Starting or ending them now: a chat that goes on meanwhile doesn't start another round.
    pumping: bool,
}

impl Helpers {
    pub(in crate::session::ai::assistant) fn queue(&mut self, ask: HelperAsk) {
        self.queue.push_back(ask);
    }

    /// Chat `id` going: the helpers it started let go. A helper going keeps its place until it's
    /// given back (`helper_check`): its parent still waits for it.
    pub(in crate::session::ai::assistant) fn forget(&mut self, id: &str) {
        self.queue.retain(|a| a.parent != id);
        self.running.retain(|_, (parent, _)| parent != id);
    }
}

impl Session {
    /// The helpers queued started, as many as may run at once; those that ended given back.
    pub(in crate::session::ai::assistant) fn helpers_pump(&mut self) {
        if std::mem::replace(&mut self.ai.assistant.helpers.pumping, true) {
            return;
        }
        loop {
            let ended: Vec<String> = self.ai.assistant.helpers.running.keys().cloned().collect();
            let mut moved = false;
            for child in ended {
                moved |= self.helper_ended(&child);
            }
            let room = self.ai.assistant.helpers.running.len() < HELPERS_AT_ONCE && self.ai.questions_waiting() < QUESTIONS_AT_ONCE;
            if room && let Some(ask) = self.ai.assistant.helpers.queue.pop_front() {
                self.helper_start(ask);
                moved = true;
            }
            if !moved {
                break;
            }
        }
        self.ai.assistant.helpers.pumping = false;
    }

    /// The session's tick: helpers waiting for a place, or that ended unheard, go on.
    pub(crate) fn assistant_helpers_due(&mut self) {
        let h = &self.ai.assistant.helpers;
        if !h.queue.is_empty() || !h.running.is_empty() {
            self.helpers_pump();
        }
    }

    /// Chat `id`, if it's a helper whose run is over: its answer given back to its parent.
    pub(in crate::session::ai::assistant) fn helper_check(&mut self, id: &str) {
        if !self.ai.assistant.helpers.pumping && self.ai.assistant.helpers.running.contains_key(id) {
            self.helper_ended(id);
        }
    }

    /// Call `call` of chat `parent` stopped before its helper finished: the helper stopped too,
    /// or never started.
    pub(in crate::session::ai::assistant) fn helper_stopped(&mut self, parent: &str, call: &str) {
        let h = &mut self.ai.assistant.helpers;
        h.queue.retain(|a| a.parent != parent || a.call != call);
        let child = h.running.iter().find(|(_, (p, c))| p == parent && c == call).map(|(child, _)| child.clone());
        if let Some(child) = child {
            h.running.remove(&child);
            if let Err(e) = self.assistant_stop(&child) {
                log::warn!("a helper couldn't be stopped: {e}");
            }
        }
    }

    /// Helper `child`, if its run is over, given back to the call that started it: whether it was.
    fn helper_ended(&mut self, child: &str) -> bool {
        let Some((parent, call)) = self.ai.assistant.helpers.running.get(child).cloned() else { return false };
        // Its parent taken out to work on: given back once it's put back.
        if !self.ai.assistant.chats.contains_key(&parent) && self.ai.assistant.heads.iter().any(|h| h.id == parent) {
            return false;
        }
        let Some(over) = self.assistant_run_over(child) else { return false };
        self.ai.assistant.helpers.running.remove(child);
        let chat = self.ai.assistant.chats.get(child).cloned();
        let given = match (over, chat) {
            (_, None) => Err("the helper's chat was deleted".to_string()),
            (over, Some(c)) => self.helper_answer(&c, over.err()),
        };
        self.helper_give_back(&parent, &call, given);
        true
    }

    /// What helper chat `c` gives back: its answer, cut, with where it stopped (`stopped`), and
    /// the messages and other finds it relied on; why not, when it answered nothing.
    fn helper_answer(&self, c: &Chat, stopped: Option<String>) -> Result<Given, String> {
        let said = c.turns.iter().rev().find(|t| t.turn.role == AiRole::Assistant && !t.turn.text.trim().is_empty()).map(|t| t.turn.text.trim());
        let Some(said) = said else { return Err(stopped.unwrap_or_else(|| "the helper answered nothing".into())) };
        let model = c.helper.as_ref().and_then(|h| self.prefs.ai.profile(&h.profile)).map_or_else(String::new, |p| format!(" ({})", p.name));
        let stopped = stopped.map(|e| format!("\n(It stopped: {e})")).unwrap_or_default();
        let text = format!(
            "Helper {}{model} answered:\n{}{stopped}\n[Its whole answer: helper chat {}]",
            c.title,
            limits::cut_keeping_note(said, ANSWER_CHARS_MOST),
            c.id
        );
        let mut messages: Vec<String> = Vec::new();
        for id in c.seen() {
            if messages.len() >= SEEN_MOST {
                break;
            }
            if !messages.iter().any(|m| m == id) {
                messages.push(id.to_string());
            }
        }
        let found = c.runs.iter().flat_map(|r| r.found.iter().cloned()).take(FOUND_MOST).collect();
        Ok(Given { text, messages, found, accounts: c.accounts.clone() })
    }

    /// What helper call `call` of chat `parent` came to put in its run, and the chat goes on.
    fn helper_give_back(&mut self, parent: &str, call: &str, given: Result<Given, String>) {
        let Ok(mut p) = self.take_chat(parent) else { return };
        let waiting = p.run(call).is_some_and(|r| r.state == RunState::Waiting && r.tool == DELEGATE);
        if !waiting {
            self.put_chat(p);
            return;
        }
        match given {
            Ok(g) => {
                // Its mail is in the chat now: what it said may quote it.
                for a in &g.accounts {
                    p.holds(a);
                }
                if let Some(r) = p.run_mut(call) {
                    r.state = RunState::Ran;
                    r.result = g.text;
                    r.messages = g.messages;
                    r.found = g.found;
                }
            }
            Err(why) => {
                if let Some(r) = p.run_mut(call) {
                    r.state = RunState::Failed;
                    r.result = why;
                }
            }
        }
        self.put_chat(p);
        // Past what its reply may cost, all told, once no helper of its works: it stops there,
        // rather than asking on (`spending.rs`).
        let helping = self.ai.assistant.chats.get(parent).is_some_and(|c| c.runs.iter().any(|r| r.state == RunState::Waiting && r.tool == DELEGATE));
        if !helping {
            self.stopped_at_cost(parent);
        }
        self.assistant_go_on(parent);
    }

    /// Helper `ask` started: a chat of its own, handed its task and the messages it starts
    /// from. One that couldn't begin fails the call that asked for it.
    fn helper_start(&mut self, ask: HelperAsk) {
        let Some(parent) = self.ai.assistant.chats.get(&ask.parent) else { return };
        // Stopped or decided meanwhile: not started.
        if !parent.run(&ask.call).is_some_and(|r| r.state == RunState::Waiting && r.tool == DELEGATE) {
            return;
        }
        // Turned off since it was asked for: it never starts (`ai.helpers`).
        if self.prefs.ai.helpers_off {
            self.helper_give_back(&ask.parent, &ask.call, Err(HELPERS_OFF.into()));
            return;
        }
        // The reply that asked for it is past a limit already, what its helpers spent counted
        // in it: it would only spend more (`spending.rs`).
        if let Some(l) = self.parent_over(&ask.parent) {
            let why = self.ai.assistant.chats.get(&ask.parent).map_or_else(String::new, |p| self.limit_said(p, l));
            self.helper_give_back(&ask.parent, &ask.call, Err(format!("not started: the reply that asked for it stopped after {why}")));
            return;
        }
        let (scope, by_mail, origin, automation) =
            (parent.plugin_scope.clone(), parent.started_by_mail, parent.automation_origin, parent.automation.clone());
        // Memory left out of its parent is left out of it.
        let memory_out = parent.memory_out;
        // A helper is part of its parent's instance: its agent is its parent's.
        let agent = self.agent_to_keep(&ask.parent);
        let id = self.assistant_new(&ask.title, None);
        if let Some(c) = self.ai.assistant.chats.get_mut(&id) {
            c.agent = agent;
            c.helper = Some(ask.helper);
            c.accounts = ask.holds;
            c.plugin_scope = scope;
            c.started_by_mail = by_mail;
            c.automation_origin = origin;
            c.automation = automation;
            c.memory_out = memory_out;
        }
        self.assistant_changed(&id);
        self.ai.assistant.helpers.running.insert(id.clone(), (ask.parent.clone(), ask.call.clone()));
        let context: Vec<ContextItem> = ask.pointed.into_iter().map(|id| ContextItem::Message { id }).collect();
        if let Err(e) = self.assistant_send(Some(&id), &ask.task, &context, None, None, SendOptions::default()) {
            self.ai.assistant.helpers.running.remove(&id);
            // Never begun: not kept, it would be empty.
            if self.ai.assistant.chats.get(&id).is_some_and(|c| c.turns.is_empty())
                && let Err(e) = self.assistant_delete(&id)
            {
                log::warn!("a helper's empty chat couldn't be deleted: {e}");
            }
            self.helper_give_back(&ask.parent, &ask.call, Err(format!("the helper couldn't start: {}", said(&e))));
        }
    }
}

/// What a helper gives back to the call that started it.
struct Given {
    text: String,
    messages: Vec<String>,
    found: Vec<Found>,
    accounts: Vec<String>,
}
