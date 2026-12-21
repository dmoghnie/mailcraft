//! A kept script's calls to the agents' store: `agents(method, args)` reaches its channels, task
//! board, mailbox and scratch data ([`crate::agents::SCRIPT_STORE`]). The store is the desktop
//! app's, so the engine, which runs everywhere, only queues each call for the window and waits for
//! its answer, as a script waits for a message to download. The window acts as a session of the
//! script's own (agent `script`, run the script's name), whose credential it keeps, in the
//! keychain past a restart, under the script's own id: neither the script nor the model ever
//! has it. A change is asked about in the window as the same call from
//! an MCP client is; a read isn't. Where no window answers (the browser build, the phones) the call
//! fails at once, plainly.

use super::*;
use crate::agents::SCRIPT_STORE;

/// The function's name, as a script calls it.
pub(in crate::session::ai::assistant) const AGENTS: &str = "agents";
/// The most calls a script makes to the agents' store: a change each waits for the person.
const STORE_CALLS_MOST: usize = 40;
/// The most a call gives the store, in bytes of JSON.
const ARGS_MOST: usize = 64 * 1024;
/// What a script is told where there's no agents' store.
pub(super) const NO_STORE: &str = "there is no agents' store here: it is in MailCraft on a desktop computer";

/// A kept script's call to the agents' store, for the window to make: `method` (`agents.…`) with
/// `args`, as the session of the kept script named `script`, whose own id is `key`
/// ([`KeptScript::id`]): what its session is kept under, through renames.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptStoreCall {
    pub id: u64,
    pub script: String,
    pub key: String,
    pub method: String,
    pub args: Value,
}

/// The most ids of kept scripts gone waiting for the window: more than are ever kept.
const GONE_MOST: usize = 256;

/// The calls to the agents' store waiting for the window, and whether a window answers them.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct StoreCalls {
    open: bool,
    queued: Vec<ScriptStoreCall>,
    /// The ids of kept scripts deleted while a window answers: it forgets their sessions.
    gone: Vec<String>,
    /// How many ids of new kept scripts this run made.
    ids_made: u64,
}

/// What the model is told of `agents()`, where a window answers it.
const TOLD: &str = " A kept script can use the agents' store, as its own agent session, with agents(method, #{...}): channels (channelCreate, channelSubscribe, channelUnsubscribe, channelPublish, channelRead, channelAcknowledge), the task board (taskOffer, taskClaim, taskRenew, taskRelease, taskFinish, taskReply, taskWithdraw, tasks, task), the mailbox (conversationCreate, messageSend, messageAcknowledge, memberSet, conversations, messages), events and scratch data (scratchRead, scratchWrite), each taking the arguments the MCP tool of the same purpose takes, less session and credential. Each change waits for the person to allow it in MailCraft's window, and so does a script's first call, which makes its session; the session is kept for the script past a restart, and reads answer at once.";

/// `method` as the store names it: `agents.` and the name a script gives, which may have it.
fn store_method(given: &str) -> Option<&'static str> {
    let name = given.strip_prefix("agents.").unwrap_or(given);
    SCRIPT_STORE.iter().copied().find(|m| m.strip_prefix("agents.") == Some(name))
}

impl Session {
    /// Whether a window answers kept scripts' calls to the agents' store: the desktop app says so
    /// while its store runs. Elsewhere a call fails at once.
    pub fn set_agent_store(&mut self, open: bool) {
        self.ai.assistant.store.open = open;
    }

    /// Each kept script's name and its own id ([`KeptScript::id`]): the window gives each its
    /// agent session kept from before.
    pub fn kept_script_keys(&mut self) -> Vec<(String, String)> {
        self.kept_load();
        self.kept_loaded().iter().map(|k| (k.name.clone(), k.id.clone())).collect()
    }

    /// The ids of the kept scripts deleted since the last call, for the window to forget the
    /// agent session each had.
    pub fn take_scripts_gone(&mut self) -> Vec<String> {
        std::mem::take(&mut self.ai.assistant.store.gone)
    }

    /// One more id of a new kept script made this run: how many, for it to be like no other.
    pub(super) fn store_ids_made(&mut self) -> u64 {
        let store = &mut self.ai.assistant.store;
        store.ids_made = store.ids_made.saturating_add(1);
        store.ids_made
    }

    /// The kept scripts read again, a plugin's turned on or off, or an earlier revision of a
    /// library restored: those no longer among them told to the window, whose agent session each
    /// had is forgotten ([`Session::take_scripts_gone`]). Not when they couldn't be read: that
    /// isn't their deletion. Those never read before can't be told: they're read first
    /// ([`Session::kept_load`]).
    pub(in crate::session::ai::assistant) fn kept_reload(&mut self) {
        let before = self.ai.assistant.kept.take().unwrap_or_default();
        if self.kept_read() {
            let gone = before.into_iter().filter(|was| !self.kept_loaded().iter().any(|k| k.id == was.id)).map(|k| k.id).collect();
            self.store_scripts_gone(gone);
        }
    }

    /// `gone`, kept scripts no longer kept, told to the window, where one answers.
    pub(super) fn store_scripts_gone(&mut self, gone: Vec<String>) {
        let store = &mut self.ai.assistant.store;
        if store.open {
            store.gone.extend(gone);
            let over = store.gone.len().saturating_sub(GONE_MOST);
            store.gone.drain(..over);
        }
    }

    /// The kept scripts' calls to the agents' store not made yet, for the window to make: each
    /// answered with [`Session::script_store_came`].
    pub fn take_script_store_calls(&mut self) -> Vec<ScriptStoreCall> {
        std::mem::take(&mut self.ai.assistant.store.queued)
    }

    /// Whether a script still waits for the answer to its call `id` to the agents' store: once it
    /// doesn't (its chat stopped), the window takes the call back.
    pub fn script_store_waits(&self, id: u64) -> bool {
        self.ai.assistant.scripts.values().any(|p| matches!(p.on, Wait::Store { id: waits, .. } if waits == id))
    }

    /// What the agents' store answered call `id`, or why it didn't: the script goes on. The time
    /// it waited, mostly for the person to allow a change, doesn't count against its HTTP time
    /// limit, as an MCP call's approval doesn't: the change is stored by then, and a script
    /// failed for the person's slowness would tell the model so, which might make it again.
    pub fn script_store_came(&mut self, id: u64, came: Result<Value, String>) {
        let now = self.clock.now;
        let waited = self.ai.assistant.scripts.iter_mut().find_map(|(at, p)| match p.on {
            Wait::Store { id: waits, since } if waits == id => {
                p.script.budget_start = p.script.budget_start.saturating_add(now.saturating_sub(since).max(0));
                Some(at.clone())
            }
            _ => None,
        });
        if let Some(at) = waited {
            self.script_resume(&at, Came::Store(came));
        }
    }

    /// The run_script tool told of `agents()` where a window answers it.
    pub(in crate::session::ai::assistant) fn store_told(&self, tools: &mut [AiTool]) {
        if !self.ai.assistant.store.open {
            return;
        }
        for t in tools.iter_mut().filter(|t| t.name == RUN_SCRIPT) {
            t.description.push_str(TOLD);
        }
    }

    /// Call `script`'s queued call `id`, if it is still queued, taken back: its script stopped.
    pub(super) fn store_call_let_go(&mut self, id: u64) {
        self.ai.assistant.store.queued.retain(|c| c.id != id);
    }

    /// `agents(method, args)` from `script`, as call `made`: queued for the window, the script
    /// waiting for its answer; or why it can't be. Its run shows under the script's card.
    pub(super) fn script_store(&mut self, chat: &mut Chat, script: &Script, made: AiToolCall) -> Result<Answer, Wait> {
        let given = made.input.get("method").and_then(Value::as_str).unwrap_or_default();
        let method = store_method(given);
        let what = phrase!("Agents' store: {method}", method = method.unwrap_or("").trim_start_matches("agents."));
        let args = made.input.get("args").cloned().unwrap_or_else(|| json!({}));
        let called = script.log.iter().filter(|(c, _)| c.name == AGENTS).count();
        let refused = match method {
            None => Some(format!(
                "the agents' store has no method {} a script calls: channelPublish, taskOffer, tasks… (run_script's description lists them)",
                given.chars().take(64).collect::<String>()
            )),
            Some(_) if script.params.is_none() => {
                Some("only a kept script, run as its own tool, calls the agents' store: keep the script first".into())
            }
            Some(_) if called >= STORE_CALLS_MOST => Some(format!("a script calls the agents' store at most {STORE_CALLS_MOST} times")),
            Some(_) if !args.is_object() || serde_json::to_vec(&args).map_or(true, |a| a.len() > ARGS_MOST) => {
                Some(format!("agents(method, args) takes a map of at most {ARGS_MOST} bytes"))
            }
            Some(_) if args.get("session").is_some() || args.get("credential").is_some() => {
                Some("a kept script calls the agents' store as its own session: leave out session and credential".into())
            }
            Some(_) if !self.ai.assistant.store.open => Some(NO_STORE.into()),
            Some(_) => None,
        };
        // Its own id: what its session is kept under. One deleted as it ran has none.
        let key = self.kept_loaded().iter().find(|k| k.name == script.call.name).map(|k| k.id.clone());
        let refused = refused.or_else(|| key.is_none().then(|| format!("no script named {} is kept now", script.call.name)));
        let (state, result, answer) = match (refused, method, key) {
            (None, Some(method), Some(key)) => {
                let id = self.ai.next_id();
                let call = ScriptStoreCall { id, script: script.call.name.clone(), key, method: method.into(), args };
                self.ai.assistant.store.queued.push(call);
                (RunState::Waiting, String::new(), Err(Wait::Store { id, since: self.clock.now }))
            }
            (why, ..) => {
                let why = why.unwrap_or_else(|| NO_STORE.into());
                (RunState::Failed, why.clone(), Ok(Answer::Failed(why)))
            }
        };
        let run = ToolRun {
            script_owner: None,
            script_base: None,
            call: made.id,
            tool: AGENTS.into(),
            state,
            what: what.text(),
            line: what.worded(),
            messages: Vec::new(),
            found: Vec::new(),
            result,
            part_of: Some(script.call.id.clone()),
            input: Value::Null,
            by_always: false,
            undone: false,
            next_model: None,
        };
        match chat.run_mut(&run.call) {
            Some(r) => *r = run,
            None => chat.runs.push(run),
        }
        answer
    }
}

/// What the store answered, as the script's call shows it under the script's card, and as the
/// script gets it.
pub(super) fn came(chat: &mut Chat, part: &str, came: Result<Value, String>) -> Answer {
    match came {
        Ok(value) => {
            if let Some(r) = chat.run_mut(part) {
                r.state = RunState::Ran;
                r.result = cut(&value.to_string(), VALUE_MOST);
            }
            Answer::Gave(value)
        }
        Err(e) => Answer::Failed(format!("the agents' store didn't do it: {e}")),
    }
}
