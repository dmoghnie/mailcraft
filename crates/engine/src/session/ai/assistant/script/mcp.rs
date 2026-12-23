//! A script's calls to the MCP servers the person added (AI settings): `find_tools`
//! finds their tools in what they listed, and `mcp(server, tool, args)` calls one, the script
//! waiting for its answer as for a message to download. A script calls only a server that's
//! on and that every account its model reads lets its mail go to (one on the web, only where
//! an account's mail may go anywhere). A tool the person always allows is called at once
//! (`trust.rs`: the server's own word that it changes nothing isn't enough); any other is
//! proposed, as a script's other changes are, and called once the person approves it, its card
//! waiting for the server's answer. Each call is recorded
//! with what MailCraft's AI sent: its server, tool and sizes, never its content.

use mailcraft_model::McpTool;

use super::*;
use crate::session::ai::McpServer;

mod asks;
mod direct;
mod forms;
mod found;
mod trust;

pub(in crate::session::ai::assistant) use asks::McpAsks;
pub(in crate::session::ai::assistant) use direct::{CALL_MCP_TOOL, direct_tools};
pub(in crate::session::ai::assistant) use forms::commands as form_commands;
pub use forms::{McpFieldError, McpForm, mcp_field_checked, mcp_form_checked};

/// Said of a tool a run arriving mail started would call: nothing is called there unasked, and
/// nobody is there to ask.
fn trust_said_mail(tool: &str) -> String {
    format!("{tool} isn't called in a run arriving mail started: an MCP tool is called once the person approves it, and nobody is asked there")
}

/// The functions' names, as a script calls them.
pub(in crate::session::ai::assistant) const FIND_TOOLS: &str = "find_tools";
pub(in crate::session::ai::assistant) const MCP: &str = "mcp";
/// The most calls a script makes to MCP servers: each takes a server's time.
const MCP_CALLS_MOST: usize = 20;
/// The most tools `find_tools` gives.
const FOUND_MOST: usize = 10;
/// The most a call gives a tool, in bytes of JSON.
const ARGS_MOST: usize = 64 * 1024;
/// The most of a proposed call's args its card shows, in characters.
const ARGS_SHOWN: usize = 400;
/// The longest query `find_tools` takes, and the most of a tool's description and of its args'
/// schema it gives the model, in characters.
const QUERY_MOST: usize = 200;
const ABOUT_SHOWN: usize = 400;
const ARGS_SCHEMA_SHOWN: usize = 1_500;

/// What the model is told of the servers' tools, when its scripts may call some.
pub(super) fn told(servers: &[String]) -> String {
    if servers.is_empty() {
        return String::new();
    }
    format!(
        " Tools of MCP servers the person added ({}) are found with find_tools(query), or find_tools() for all: each with its server, tool, about, args (a JSON Schema of the map it takes) and changes (whether it may change something). mcp(server, tool, #{{...}}) calls one that changes nothing and gives what it answered: data, or its text. A saved script waits for the person to approve a tool that may change something, then receives its actual answer. Declining stops the saved script. In run_script such tools give #{{proposed: what}} and run after approval once the script ends. At most {MCP_CALLS_MOST} calls to MCP servers.",
        servers.join(", ")
    )
}

/// A value an MCP server gave, as text: its text, or its JSON.
fn text_of(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_string)
}

impl Session {
    /// The names of the MCP servers `profile`'s scripts may call, for the model.
    pub(in crate::session::ai::assistant) fn mcp_names(&self, profile: &AiProfile) -> Vec<String> {
        if !profile.scripts {
            return Vec::new();
        }
        self.mcp_usable(profile).iter().map(|m| m.name.clone()).collect()
    }

    /// What call `id` to an MCP server gave, or why it failed: the script that made it goes
    /// on, or the change approved is done.
    pub(in crate::session::ai) fn script_mcp_came(&mut self, id: u64, came: Result<Value, String>) {
        if let Some(at) = self.ai.assistant.script_mcps.remove(&id) {
            self.script_resume(&at, Came::Mcp(came));
        } else if let Some((chat, call)) = self.ai.assistant.mcp_approved.remove(&id) {
            self.approved_mcp_came(&chat, &call, came);
        } else if let Some((chat, call)) = self.ai.assistant.mcp_reads.remove(&id) {
            self.read_mcp_came(&chat, &call, came);
        }
    }

    /// The servers `profile`'s scripts may call: on, and let have the mail of every account
    /// the profile reads.
    fn mcp_usable(&self, profile: &AiProfile) -> Vec<&McpServer> {
        let ai = &self.prefs.ai;
        let read: Vec<&str> = self.accounts.iter().map(|a| a.config.id.as_str()).filter(|a| ai.allows(profile, Some(a))).collect();
        let lets = |m: &McpServer| if read.is_empty() { ai.allows_server(m, None) } else { read.iter().all(|a| ai.allows_server(m, Some(a))) };
        // Its agent's servers alone, where the conversation is one's (`kept/agents/granting.rs`).
        let granted = |m: &McpServer| profile.blueprint.as_ref().and_then(|b| b.mcp.as_ref()).is_none_or(|names| names.contains(&m.name));
        ai.mcp.iter().filter(|m| m.on && lets(m) && granted(m)).collect()
    }

    /// `find_tools(query)`: the tools of the servers `profile` may call, ranked for the query's
    /// words ([`found`]), the best [`FOUND_MOST`]; every one, as listed, for no query. A script
    /// gets them as data; the model, called directly, as lines with each one's args.
    pub(in crate::session::ai::assistant) fn script_find_tools(&mut self, chat: &Chat, profile: &AiProfile, input: &Value) -> Outcome {
        let query = input.get("query").and_then(Value::as_str).unwrap_or_default().trim().chars().take(QUERY_MOST).collect::<String>();
        let what = if query.is_empty() {
            phrase!("Find MCP tools")
        } else {
            phrase!("Find MCP tools: {query}", query = query.chars().take(80).collect::<String>())
        };
        let servers: Vec<McpServer> = self.mcp_usable(profile).into_iter().cloned().collect();
        let usable: Vec<(String, String)> = servers.iter().map(|m| (m.id.clone(), m.name.clone())).collect();
        if usable.is_empty() {
            return Outcome::failed(
                &what,
                "no MCP server is on for this chat's mail: the person adds them, and says where mail may go, in AI settings".into(),
            );
        }
        let known = self.mcp_tools().clone();
        let listed: Vec<(&str, &McpTool)> = usable
            .iter()
            .flat_map(|(id, server)| known.get(id).map(|k| k.tools.as_slice()).unwrap_or_default().iter().map(move |t| (server.as_str(), t)))
            .collect();
        let only: Vec<&McpTool> = listed.iter().map(|(_, t)| *t).collect();
        let ranked = found::ranked(&query, &only);
        // Found past the best given: the model is told, so it needn't think a tool isn't there.
        let more = ranked.len().saturating_sub(FOUND_MOST);
        let tools: Vec<Value> = ranked
            .into_iter()
            .filter_map(|i| listed.get(i))
            .take(FOUND_MOST)
            .map(|(server, t)| {
                // Asked first, unless the person always allows that tool as it stands.
                let asks = servers.iter().find(|m| m.name == *server).is_none_or(|m| !self.mcp_unasked(chat, m, t));
                json!({"server": server, "tool": t.name, "title": t.title, "about": t.about, "args": t.schema, "changes": !t.read_only, "asks": asks})
            })
            .collect();
        let lines: Vec<String> = tools
            .iter()
            .map(|t| {
                let changes =
                    if t["asks"] == true { "proposed first: the person approves it" } else { "the person always allows it: called at once" };
                format!(
                    "- server {}, tool {} ({changes}): {}\n  args: {}",
                    t["server"].as_str().unwrap_or_default(),
                    t["tool"].as_str().unwrap_or_default(),
                    cut(t["about"].as_str().unwrap_or_default(), ABOUT_SHOWN),
                    cut(&t["args"].to_string(), ARGS_SCHEMA_SHOWN)
                )
            })
            .collect();
        let mut result = if lines.is_empty() { "No tool found: try other words, or none for every tool.".to_string() } else { lines.join("\n") };
        if more > 0 {
            result.push_str(&format!("\n{more} more found: these are the best {FOUND_MOST}. Say more of what you need to find the others."));
        }
        Outcome::Ran { what, messages: Vec::new(), found: Vec::new(), result, data: Value::Array(tools) }
    }

    /// `mcp(server, tool, args)` from `script`, as call `made`: a tool the person always allows
    /// called, the script waiting for what it gives; any other proposed, to be called once
    /// approved; or why it can't be. Its run shows under the script's card.
    pub(super) fn script_mcp(&mut self, chat: &mut Chat, profile: &AiProfile, script: &Script, made: AiToolCall) -> Result<Answer, Wait> {
        let parent = script.call.id.clone();
        let server = made.input.get("server").and_then(Value::as_str).unwrap_or_default().to_string();
        let tool = made.input.get("tool").and_then(Value::as_str).unwrap_or_default().to_string();
        let mut what = phrase!(
            "Call {tool} on {server}",
            tool = tool.chars().take(64).collect::<String>(),
            server = server.chars().take(40).collect::<String>()
        );
        let mine = |r: &&ToolRun| r.part_of.as_deref() == Some(parent.as_str());
        let called = chat.runs.iter().filter(mine).filter(|r| r.tool == MCP).count();
        let proposed = chat.runs.iter().filter(mine).filter(|r| !r.input.is_null()).count();
        let args = made.input.get("args").cloned().unwrap_or_else(|| json!({}));
        let found = self.mcp_refused(profile, called, &server, &tool, &args).map(|(m, t)| {
            let unasked = self.mcp_unasked(chat, &m, &t);
            (m, unasked)
        });
        let (state, result, input, wait) = match found {
            Err(why) => (RunState::Failed, why, Value::Null, None),
            Ok((_, false)) if chat.started_by_mail => (RunState::Failed, trust_said_mail(&tool), Value::Null, None),
            Ok((_, false)) if proposed >= PROPOSALS_MOST => {
                (RunState::Failed, format!("a script proposes at most {PROPOSALS_MOST} changes: propose the rest after it"), Value::Null, None)
            }
            Ok((m, false)) => {
                // Asked with where the call goes: the server's program, or its address's host.
                what = phrase!("Call {tool} on {server}", tool = tool.chars().take(64).collect::<String>(), server = trust::server_said(&m));
                what = phrase!("{call}: {args}", call = what, args = cut(&args.to_string(), ARGS_SHOWN));
                let wait = script.params.is_some().then(|| Wait::McpApproval { call: made.id.clone(), since: self.clock.now, server: Box::new(m) });
                (RunState::Proposed, String::new(), json!({"server": server, "tool": tool, "args": args}), wait)
            }
            Ok((m, true)) => {
                let id = self.mcp_call(&m, &tool, args, chat.accounts.clone());
                self.ai.assistant.script_mcps.insert(id, (chat.id.clone(), parent.clone()));
                (RunState::Waiting, String::new(), Value::Null, Some(Wait::Mcp(id)))
            }
        };
        let answer = match (&state, wait) {
            (_, Some(on)) => Err(on),
            (RunState::Proposed, None) => Ok(Answer::Gave(json!({"proposed": what.text()}))),
            _ => Ok(Answer::Failed(result.clone())),
        };
        let run = ToolRun {
            script_owner: (state == RunState::Proposed).then(|| script.owner.clone()).flatten(),
            script_base: None,
            call: made.id,
            tool: MCP.into(),
            state,
            what: what.text(),
            line: what.worded(),
            messages: Vec::new(),
            found: Vec::new(),
            result,
            part_of: Some(parent),
            input,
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

    /// The server a script's `called`th call to `server`'s `tool` goes to, and the tool as the
    /// server listed it; or why it can't.
    fn mcp_refused(&mut self, profile: &AiProfile, called: usize, server: &str, tool: &str, args: &Value) -> Result<(McpServer, McpTool), String> {
        if called >= MCP_CALLS_MOST {
            return Err(format!("a script calls MCP servers at most {MCP_CALLS_MOST} times"));
        }
        if !args.is_object() || serde_json::to_vec(args).map_or(true, |a| a.len() > ARGS_MOST) {
            return Err(format!("mcp(server, tool, args) takes a map of at most {ARGS_MOST} bytes"));
        }
        self.mcp_tool(profile, server, tool)
    }

    /// Server `server`, if `profile`'s scripts may call it, and its `tool` as it listed it; or
    /// why it can't be called.
    fn mcp_tool(&mut self, profile: &AiProfile, server: &str, tool: &str) -> Result<(McpServer, McpTool), String> {
        let usable = self.mcp_usable(profile).into_iter().find(|m| m.name == server).cloned();
        let Some(m) = usable else {
            let added = self.prefs.ai.mcp.iter().find(|m| m.name == server);
            let ungranted = profile.blueprint.as_ref().filter(|b| b.mcp.as_ref().is_some_and(|names| !names.contains(server)));
            return Err(match added {
                Some(m) if !m.on => format!("the MCP server {server} is off: the person turns it on in AI settings"),
                Some(_) if let Some(b) = ungranted => super::super::mcp_ungranted(&b.agent, server),
                Some(_) => {
                    format!("this chat's mail doesn't go to {server}: choose which models may see each account's mail in AI settings › Accounts")
                }
                None => format!(
                    "no MCP server is named {}: find_tools(query) finds tools, and their servers",
                    server.chars().take(40).collect::<String>()
                ),
            });
        };
        let listed = self.mcp_tools().get(&m.id).and_then(|k| k.tools.iter().find(|t| t.name == tool)).cloned();
        match listed {
            None => Err(format!("{server} has no tool {}: find_tools(query) finds them", tool.chars().take(64).collect::<String>())),
            Some(found) => Ok((m, found)),
        }
    }

    /// The person approved `call`, a script's call to an MCP server's tool that may change
    /// something: it's made, if the server may still be called, and waits for its answer.
    pub(in crate::session::ai::assistant) fn mcp_approve(&mut self, chat: &Chat, call: &AiToolCall) -> (RunState, String) {
        let profile = match self.assistant_profile(chat) {
            Ok(p) => p,
            Err(e) => return (RunState::Failed, said(&e)),
        };
        let at = chat.run(&call.id).and_then(|r| r.part_of.clone()).map(|parent| (chat.id.clone(), parent));
        let waiting = at.as_ref().and_then(|at| self.ai.assistant.scripts.get(at)).and_then(|p| match &p.on {
            Wait::McpApproval { call: pending, since, server } if pending == &call.id => Some((p.script.call.name.clone(), *since, server.clone())),
            _ => None,
        });
        if waiting.is_none() && at.as_ref().and_then(|(_, parent)| chat.run(parent)).is_some_and(|r| r.tool != RUN_SCRIPT && r.state != RunState::Ran)
        {
            return (RunState::Failed, "The saved script is no longer waiting for this call.".into());
        }
        let profile = if let Some((name, _, _)) = &waiting {
            self.kept_load();
            if !profile.scripts || self.kept_on(name).is_none() {
                return (RunState::Failed, "The saved script is disabled.".into());
            }
            permissions::profile(&profile, self.ai.assistant.script_grants.get(name))
        } else {
            profile
        };
        let named = |k: &str| call.input.get(k).and_then(Value::as_str).unwrap_or_default();
        let (server, tool) = (named("server"), named("tool"));
        match self.mcp_tool(&profile, server, tool) {
            Err(why) => (RunState::Failed, why),
            Ok((m, _)) if waiting.as_ref().is_some_and(|(_, _, proposed)| proposed.id != m.id || proposed.target != m.target) => {
                (RunState::Failed, "The MCP server changed since the script requested approval.".into())
            }
            Ok((m, _)) => {
                let args = call.input.get("args").cloned().unwrap_or_else(|| json!({}));
                let id = self.mcp_call(&m, tool, args, chat.accounts.clone());
                if let (Some(at), Some((_, since, _))) = (at, waiting)
                    && let Some(paused) = self.ai.assistant.scripts.get_mut(&at)
                {
                    paused.on = Wait::Mcp(id);
                    paused.script.budget_start = paused.script.budget_start.saturating_add(self.clock.now.saturating_sub(since).max(0));
                    self.ai.assistant.script_mcps.insert(id, at);
                } else {
                    // A completed legacy script proposed this change without awaiting its value.
                    self.ai.assistant.mcp_approved.insert(id, (chat.id.clone(), call.id.clone()));
                }
                (RunState::Waiting, String::new())
            }
        }
    }

    pub(in crate::session::ai::assistant) fn refused_mcp_approval(&mut self, chat: &str, child: &str, why: String) {
        let at = self
            .ai
            .assistant
            .scripts
            .iter()
            .find(|((owner, _), p)| owner == chat && matches!(&p.on,Wait::McpApproval{call,..} if call == child))
            .map(|(at, _)| at.clone());
        if let Some(at) = at {
            self.script_resume(&at, Came::McpRefused(why));
        }
    }

    /// What the server answered `call` of chat `id`, a change the person approved: done, or
    /// why not; and the chat goes on once nothing else waits.
    fn approved_mcp_came(&mut self, id: &str, call: &str, came: Result<Value, String>) {
        let Ok(mut chat) = self.take_chat(id) else { return };
        if let Some(r) = chat.run_mut(call).filter(|r| r.state == RunState::Waiting) {
            (r.state, r.result) = match came {
                Ok(value) => (RunState::Done, cut(text_of(&value).trim(), VALUE_MOST)),
                Err(e) => (RunState::Failed, format!("the MCP server couldn't do it: {e}")),
            };
        }
        self.put_chat(chat);
        self.assistant_go_on(id);
    }
}
