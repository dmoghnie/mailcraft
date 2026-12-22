//! MailCraft's AI as it runs: questions sent and waiting, a profile's test, and the record of
//! what went where, which outlives a restart (its sizes, never its content).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use mailcraft_model::{AiAnswer, AiChat, AiDone, AiWork, Job};
use serde::{Deserialize, Serialize};

use super::assistant::AnswerBounds;
use super::{AiProfile, AiTask};
use crate::{CmdError, Session};

mod history;
mod limits;

/// The record's file in the cache.
pub(crate) const AI_LOG_DOC: &str = "ai-log.json";
/// The most of the record kept: the oldest go first.
pub const AI_LOG_KEPT: usize = 500;
/// The most of answers kept for their askers to take.
const ANSWERS_KEPT: usize = 64;
/// What a test asks.
const TEST_QUESTION: &str = "Reply with the single word OK.";
/// The longest answer a test asks for (room for a model that thinks first).
const TEST_TOKENS: u32 = 1024;
/// What a test is recorded as being for.
pub(crate) const TEST_PURPOSE: &str = "test";

/// One question as it went: where, for what, and how big; never what it said.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiLogEntry {
    /// When it was sent (Unix seconds).
    pub at: i64,
    /// What it was for: `test`, `summary`…
    pub purpose: String,
    /// The profile asked, by its name then.
    pub profile: String,
    /// The server it went to.
    pub server: String,
    pub model: String,
    /// The account whose mail it held, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Bytes of the question, and of the answer once it came.
    pub sent: u64,
    pub received: u64,
    /// `waiting`, `answered` or `failed`.
    pub outcome: String,
}

/// A profile's last test (`ai.test`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum AiTest {
    Asking,
    Answered { text: String },
    Failed { error: String },
}

/// A question waiting for its answer.
struct Waiting {
    /// The accounts whose mail it holds: each must allow the profile asked.
    accounts: Vec<String>,
    purpose: String,
    chat: AiChat,
    /// Its answer streamed, kept as it grows ([`AiState::part`]).
    stream: bool,
    profile: String,
    /// The profiles asked so far, the one waiting last.
    tried: Vec<String>,
    /// Its line in the record.
    logged: u64,
}

/// MailCraft's AI as it runs.
#[derive(Default)]
pub struct AiState {
    /// Settings navigation requested by a command, including a script's, consumed by the window.
    pub settings_requested: Option<super::AiSection>,
    /// Next decision was asked for (`review.next`; true: the one before), consumed by the
    /// window, which keeps which decision is selected.
    pub review_step: Option<bool>,
    next: u64,
    waiting: HashMap<u64, Waiting>,
    /// Each profile's last test, by its id.
    pub tests: BTreeMap<String, AiTest>,
    /// What went where, oldest first.
    pub log: VecDeque<(u64, AiLogEntry)>,
    next_line: u64,
    pub agent_history: VecDeque<(u64, AiLogEntry)>,
    agent_history_changed: bool,
    agent_history_unread: bool,
    /// The record couldn't be read: it isn't saved over.
    log_unread: bool,
    /// The record changed since it was last saved.
    log_changed: bool,
    /// Answers come back by question, for their askers to take.
    answers: HashMap<u64, Result<AiAnswer, String>>,
    /// Why a key couldn't be kept, by profile id.
    pub key_errors: BTreeMap<String, String>,
    /// Why a profile's server couldn't say what its model takes in, by profile id.
    pub limits_errors: BTreeMap<String, String>,
    /// The profiles whose servers were asked what they take in this run (`asking/limits.rs`).
    pub(super) limits_asked: HashSet<String>,
    /// What came so far of each streamed answer waiting: its text and its thinking.
    parts: HashMap<u64, (String, String)>,
    /// The assistant's chats.
    pub assistant: super::Assistant,
    /// What each MCP server's tools are known to be, by server, once read (`servers.rs`).
    pub(crate) mcp_plugin_generation: Option<u64>,
    pub mcp_tools: Option<BTreeMap<String, super::ServerTools>>,
    /// The calls to MCP servers waiting, by call: the line of the record each is on.
    pub(super) mcp_calls: HashMap<u64, u64>,
    /// What's written about messages: summaries, translations (`about.rs`).
    pub(super) about: super::about::About,
    /// The rewrite of the message being written (`rewriting.rs`), and the questions of those
    /// let go whose answers are still on their way, to drop.
    pub(super) rewrite: Option<super::Rewrite>,
    pub(super) rewrite_dropped: HashSet<u64>,
    /// What each profile used this month (`budget.rs`), and whether it changed since saved.
    pub(super) usage: super::budget::AiUsage,
    /// The standing instructions (`settings/instructions.rs`).
    pub(super) standing: super::settings::Standing,
    /// What it remembers for the person (`memory/kept.rs`).
    pub(super) memory: super::memory::MemoryState,
    pub(super) usage_changed: bool,
    /// Which mail arriving needs the person (`needs_me.rs`).
    pub(super) needs_me: super::triage::NeedsMe,
    /// What it suggests for mail arriving (`triage/suggestions.rs`).
    pub(super) triage: super::triage::Triage,
    /// The spam check ([`super::triage`]).
    pub(super) spam: super::triage::SpamChecking,
    /// The digest (`digest.rs`).
    pub(super) digest: super::digest::DigestState,
    /// The person's writing style being learned (`style.rs`).
    pub(super) style: super::style::StyleState,
    /// Replies being drafted (`drafting.rs`).
    pub(super) drafting: super::drafting::Drafting,
    /// A rule being written from the person's words (`rule_words.rs`).
    pub(super) rule_words: Option<super::rule_words::RuleProposal>,
    /// The messages whose rules wait on a question's answer (`rule_questions.rs`).
    pub(super) rule_questions: super::rule_questions::RuleQuestions,
    /// Search by meaning's passes and searches (`meaning.rs`).
    pub(super) meaning: super::meaning::MeaningState,
}

impl AiState {
    /// A new id, for a question or a call to an MCP server.
    pub(super) fn next_id(&mut self) -> u64 {
        self.next = self.next.saturating_add(1);
        self.next
    }

    /// Questions waiting now.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Whether question `id` waits for its answer.
    pub fn is_waiting(&self, id: u64) -> bool {
        self.waiting.contains_key(&id)
    }

    /// How many questions wait for a model now: the network layer takes only a few at once.
    pub(crate) fn questions_waiting(&self) -> usize {
        self.waiting.len()
    }

    /// What came so far of streamed answer `id`, while it waits: its text and its thinking.
    pub fn part(&self, id: u64) -> Option<(&str, &str)> {
        self.parts.get(&id).map(|(text, thinking)| (text.as_str(), thinking.as_str()))
    }
}

impl Session {
    /// The record of what went where, as the last run left it.
    pub(crate) fn load_ai_log(&mut self) {
        let Some(store) = self.store.clone() else { return };
        match store.load_doc::<Vec<history::SavedEntry>>(AI_LOG_DOC) {
            Ok(entries) => {
                let skip = entries.len().saturating_sub(AI_LOG_KEPT);
                for saved in entries.into_iter().skip(skip) {
                    let line = history::sequence(saved.sequence, self.ai.next_line);
                    self.ai.next_line = line.saturating_add(1);
                    let e = saved.entry;
                    // Nothing waits as MailCraft starts: what did as it closed got no answer.
                    let e = if e.outcome == "waiting" {
                        self.ai.log_changed = true;
                        AiLogEntry { outcome: "failed".into(), ..e }
                    } else {
                        e
                    };
                    self.ai.log.push_back((line, e));
                }
            }
            Err(e) => {
                log::warn!("the record of what MailCraft's AI sent couldn't be read: {e}");
                self.ai.log_unread = true;
            }
        }
    }

    /// The record saved, once it changed: as the jobs are taken, so it's kept before a
    /// question leaves, once for all the questions a pass of the app sends.
    pub(crate) fn save_ai_log(&mut self) {
        if !std::mem::take(&mut self.ai.log_changed) || self.ai.log_unread {
            return;
        }
        let entries: Vec<_> = self.ai.log.iter().map(|(id, e)| history::EntryRef { sequence: *id, entry: e }).collect();
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(AI_LOG_DOC, &entries)
        {
            log::warn!("the record of what MailCraft's AI sent couldn't be saved: {e}");
        }
    }

    /// Ask the model `task` goes to about mail of `account` (`None`: no mail in it), for
    /// `purpose`; the answer is taken with [`Session::ai_answer`] by the id returned. Streamed,
    /// what came of it so far is [`AiState::part`] while it waits.
    pub(crate) fn ai_ask(&mut self, task: AiTask, account: Option<&str>, purpose: &str, chat: AiChat, stream: bool) -> Result<u64, CmdError> {
        let profile = self.ai_route(task, account).map_err(CmdError::Disabled)?.clone();
        Ok(self.ai_ask_profile(&profile, account.into_iter().map(str::to_string).collect(), purpose, chat, stream))
    }

    /// Ask `profile`, allowed mail of each of `accounts` (the caller checked), as
    /// [`Session::ai_ask`] does.
    pub(crate) fn ai_ask_profile(&mut self, profile: &AiProfile, accounts: Vec<String>, purpose: &str, chat: AiChat, stream: bool) -> u64 {
        self.ai.next += 1;
        let id = self.ai.next;
        let waiting = Waiting { accounts, purpose: purpose.to_string(), chat, stream, profile: profile.id.clone(), tried: Vec::new(), logged: 0 };
        self.ai_send(id, waiting, profile);
        id
    }

    /// Ask `profile` question `id`, and record it.
    fn ai_send(&mut self, id: u64, mut w: Waiting, profile: &AiProfile) {
        // The server told what the model takes in (Ollama's own format) is told what the chat was
        // fitted into, so it neither cuts it short nor sets aside more than it needs.
        // Its temperature and how much it thinks are the profile's.
        let chat = AiChat {
            max_tokens: w.chat.max_tokens.min(profile.max_tokens.max(1)),
            context: profile.takes_in(),
            temperature: profile.temperature,
            effort: profile.effort,
            ..w.chat.clone()
        };
        let size = chat.size();
        w.logged = self.ai_record(AiLogEntry {
            at: self.clock.now,
            purpose: w.purpose.clone(),
            profile: profile.name.clone(),
            server: server_of(&profile.endpoint.url),
            model: profile.endpoint.model.clone(),
            account: (!w.accounts.is_empty()).then(|| w.accounts.join(", ")),
            sent: u64::try_from(size).unwrap_or(u64::MAX),
            received: 0,
            outcome: "waiting".into(),
        });
        w.profile = profile.id.clone();
        w.tried.push(profile.id.clone());
        // Its server asked once a run, for the questions after this one: a server started again
        // with another setting (llama.cpp's `-c`) is followed.
        self.ask_limits(profile, false);
        let key = profile.has_key.then(|| profile.id.clone());
        let stream = w.stream;
        self.jobs.push(Job::Ai { work: AiWork::Ask { id, endpoint: profile.endpoint.clone(), key, chat, stream } });
        if stream {
            // A fallback asked starts again.
            self.ai.parts.insert(id, Default::default());
        }
        self.ai.waiting.insert(id, w);
    }

    pub(super) fn ai_record(&mut self, entry: AiLogEntry) -> u64 {
        let line = self.ai.next_line;
        self.ai.next_line += 1;
        self.ai.log.push_back((line, entry));
        while self.ai.log.len() > AI_LOG_KEPT {
            self.ai.log.pop_front();
        }
        self.ai.log_changed = true;
        line
    }

    /// Line `line` of the record sent `more` bytes besides (a pass that goes on).
    pub(super) fn ai_log_sent(&mut self, line: u64, more: u64) {
        if let Some((_, e)) = self.ai.log.iter_mut().find(|(l, _)| *l == line) {
            e.sent = e.sent.saturating_add(more);
            self.ai.log_changed = true;
        }
    }

    pub(super) fn ai_settle(&mut self, line: u64, outcome: &str, received: u64) {
        if let Some((_, e)) = self.ai.log.iter_mut().find(|(l, _)| *l == line) {
            e.outcome = outcome.into();
            e.received = received;
            self.ai.log_changed = true;
        }
    }

    fn ai_completed(&mut self, id: u64, answer: Option<mailcraft_model::AiAnswer>, error: Option<String>, provider_context_full: bool) {
        let Some(w) = self.ai.waiting.remove(&id) else { return };
        self.ai.parts.remove(&id);
        if provider_context_full {
            self.assistant_context_rejected(id);
        }
        let result = match (answer, error) {
            (Some(a), _) => Ok(a),
            (None, e) => Err(e.unwrap_or_else(|| "no answer came".into())),
        };
        let received = result.as_ref().map_or(0, |a| a.received);
        self.ai_settle(w.logged, if result.is_ok() { "answered" } else { "failed" }, received);
        let cost = result.as_ref().ok().and_then(|a| self.ai_count(&w.profile, &w.purpose, w.chat.size(), a));
        let bounds = AnswerBounds::of(self.prefs.ai.profile(&w.profile), cost);
        // A chat stopped or deleted is let go: its mail goes to no other model.
        if result.is_err()
            && !self.ai.assistant.let_go(id)
            && let Some((next, chat)) = self.ai_fallback(id, &w)
        {
            // What the fallback is told of memory came from these accounts too: recorded so.
            let held = self.assistant_fallback_sent(id, &next, &chat);
            let accounts = w.accounts.iter().chain(held.iter().filter(|a| !w.accounts.contains(a))).cloned().collect();
            return self.ai_send(id, Waiting { chat, accounts, ..w }, &next);
        }
        if w.purpose == TEST_PURPOSE {
            let test = match &result {
                Ok(a) => AiTest::Answered { text: a.text.trim().chars().take(200).collect() },
                Err(e) => AiTest::Failed { error: e.clone() },
            };
            self.ai.tests.insert(w.profile.clone(), test);
            return;
        }
        if self.assistant_summary_came(id, &result, w.chat.size(), cost)
            || self.assistant_seeing_came(id, &result, cost)
            || self.about_came(id, &w.profile, &result)
            || self.rewrite_came(id, &w.profile, &result)
            || self.needs_me_came(id, &result)
            || self.triage_came(id, &result)
            || self.digest_came(id, &w.profile, &result)
            || self.style_came(id, &result)
            || self.drafting_came(id, &result)
            || self.rule_words_came(id, &w.profile, &result)
            || self.rule_question_came(id, &result)
            || self.spam_check_came(id, &result)
            || self.commitments_came(id, &result)
            || self.mcp_sampled(id, &w.profile, &result, w.chat.size(), cost)
        {
            return;
        }
        if self.ai.answers.len() >= ANSWERS_KEPT
            && let Some(oldest) = self.ai.answers.keys().min().copied()
        {
            self.ai.answers.remove(&oldest);
        }
        self.ai.answers.insert(id, result);
        if self.ai.assistant.owns(id) {
            self.assistant_heard(id, bounds, provider_context_full);
        }
    }

    /// What the network layer's models did.
    pub(crate) fn ai_done(&mut self, done: AiDone) {
        match done {
            AiDone::Part { id, text, thinking } => {
                if let Some((t, th)) = self.ai.parts.get_mut(&id) {
                    t.push_str(&text);
                    th.push_str(&thinking);
                }
            }
            AiDone::ContextRejected { id } => {
                self.ai_completed(id, None, Some("The provider rejected this request because it exceeds its context window.".into()), true)
            }
            AiDone::Answered { id, answer, error } => self.ai_completed(id, answer, error, false),
            AiDone::Embedded { id, vectors, error } => {
                if !self.spam_likeness_came(id, &vectors, error.as_deref())
                    && !self.memory_embedded(id, &vectors, error.as_deref())
                    && !self.meaning_embedded(id, vectors, error)
                {
                    log::debug!("vectors came for a search no longer waiting");
                }
            }
            AiDone::ChromeAsked { request, profile } => self.chrome_asked(request, profile),
            AiDone::ChromeAskEnded { request } => self.chrome_ask_ended(request),
            AiDone::ChromeConnection { binding, connected } => self.chrome_connection(binding, connected),
            AiDone::BrowserHandoff { id } => self.browser_handoff(id),
            AiDone::Browser { id, result } => {
                if let Err(result) = self.browser_pane_reply(id, result.0)
                    && let Err(result) = self.chrome_tool_came(id, result)
                {
                    self.script_browser_came(id, result);
                }
            }
            AiDone::ScriptHttp { id, result } => self.script_http_came(id, result),
            AiDone::WebSearched { id, result } => self.web_searched(id, result),
            AiDone::WebFetched { id, result } => self.web_fetched(id, result),
            AiDone::BrowsersChecked { id, states } => self.browsers_checked(id, states),
            done @ AiDone::Meaning { .. } => self.meaning_came(done),
            AiDone::MeaningNearest { id, hits, counts, error } => self.meaning_nearest_came(id, hits, counts, error),
            AiDone::Limits { profile, endpoint, limits, error } => self.limits_came(&profile, &endpoint, limits, error),
            AiDone::KeySaved { name, error } => match error {
                Some(e) => {
                    if let Some(p) = self.prefs.ai.profiles.iter_mut().find(|p| p.id == name) {
                        p.has_key = false;
                    }
                    // A search provider's key that couldn't be kept: not searched through.
                    if self.prefs.ai.web_keys.iter().any(|p| p.key_name() == name) {
                        self.prefs.ai.web_keys.retain(|p| p.key_name() != name);
                        self.prefs.ai.web_search = self.prefs.ai.web_search.filter(|p| p.key_name() != name);
                    }
                    self.ai.key_errors.insert(name, e);
                }
                None => {
                    self.ai.key_errors.remove(&name);
                }
            },
        }
    }

    /// The profile a failed question goes to next: along the fallbacks of the one asked, the
    /// first allowed and not asked yet (each looked at once, however they loop).
    fn ai_fallback(&self, id: u64, w: &Waiting) -> Option<(AiProfile, AiChat)> {
        let ai = &self.prefs.ai;
        let spent = self.ai_spent();
        let mut seen: Vec<&str> = vec![w.profile.as_str()];
        let mut at = ai.profile(&w.profile).and_then(|p| p.fallback.as_deref()).and_then(|id| ai.profile(id));
        while let Some(p) = at.filter(|p| !seen.contains(&p.id.as_str())) {
            if !w.tried.contains(&p.id)
                && ai.allows_all(p, &w.accounts)
                && !spent.contains_key(&p.id)
                && self.mcp_fallback_may(id, p)
                && let Some(chat) = self.chat_for(id, w, p)
            {
                return Some((p.clone(), chat));
            }
            seen.push(&p.id);
            at = p.fallback.as_deref().and_then(|id| ai.profile(id));
        }
        None
    }

    /// Question `id`'s chat as `profile` takes it in: a chat with the assistant fitted again for
    /// its context, another as it is when it fits; none when it can't hold it (a server would
    /// cut it short, or refuse it).
    fn chat_for(&self, id: u64, w: &Waiting, profile: &AiProfile) -> Option<AiChat> {
        if let Some(fitted) = self.assistant_refit(id, profile) {
            return fitted.ok().map(|f| f.request);
        }
        let context = profile.takes_in();
        let answer = w.chat.max_tokens.min(profile.max_tokens.max(1));
        let size = u32::try_from(w.chat.size() / 3).unwrap_or(u32::MAX);
        (size.saturating_add(answer) <= context).then(|| w.chat.clone())
    }

    /// The answer to question `id`, once it came (taken: asked again, it's gone).
    pub(crate) fn ai_answer(&mut self, id: u64) -> Option<Result<AiAnswer, String>> {
        self.ai.answers.remove(&id)
    }

    /// Ask profile `id` a question that holds no mail, to see that it answers.
    pub(crate) fn ai_test(&mut self, id: &str) -> Result<(), CmdError> {
        let ai = &self.prefs.ai;
        let profile = ai.profile(id).ok_or_else(|| CmdError::Params(format!("no model profile {id}")))?.clone();
        if !ai.allows(&profile, None) {
            return Err(CmdError::Disabled(format!(
                "{} isn't on this computer or its network, and MailCraft's AI is set to local models only",
                profile.name
            )));
        }
        self.ai.next += 1;
        let question = self.ai.next;
        let waiting = Waiting {
            accounts: Vec::new(),
            purpose: TEST_PURPOSE.into(),
            chat: AiChat::ask("", TEST_QUESTION, TEST_TOKENS),
            stream: false,
            profile: profile.id.clone(),
            // Its own answer alone: a fallback's would say nothing of this one.
            tried: ai.profiles.iter().map(|p| p.id.clone()).collect(),
            logged: 0,
        };
        self.ask_limits(&profile, true);
        self.ai_send(question, waiting, &profile);
        self.ai.tests.insert(profile.id, AiTest::Asking);
        Ok(())
    }
}

/// The host (and port) of a server's address, as the record and AI settings name it.
pub fn server_of(url: &str) -> String {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or_default().rsplit('@').next().unwrap_or_default().to_ascii_lowercase()
}
