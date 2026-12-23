//! The assistant's scripts (code mode): a script the model writes in Rhai, run here, calling
//! the tools that find and read as functions that give data rather than text, so that what
//! would take the model many steps (a call, its answer read, the next call) takes one. Its
//! calls are the tools' own, with their checks (an account's mail goes only to a model it may
//! go to), and each shows on the chat under the script's card. A change it calls for is
//! proposed, as the model's own are: the script is told so, and the person approves it or not
//! once the script ended. A read of a message still to download waits for it; the script then
//! runs again from its start with what its calls were answered so far ([`run`]). It finds and
//! calls the tools of the MCP servers the person added, waiting for each answer as for a
//! message; one that may change something is proposed ([`mcp`]). A model runs scripts only when
//! the person let it (AI settings).

mod agents;
mod asking;
mod check;
mod contracts;
mod drafts;
mod kept;
mod mcp;
mod permissions;
mod run;
mod secrets;
mod store_calls;
mod strings;
#[cfg(test)]
mod tests;
mod values;
mod web;

use mailcraft_model::{AiTool, AiToolCall, MessageKey};
use serde_json::{Value, json};

pub(super) use self::asking::ASK;
#[doc(hidden)]
pub use self::asking::script_answer_against;
pub(super) use self::check::{CHECK_SCRIPT, check_tool};
pub use self::drafts::{ScriptAgent, ScriptAuthorship, ScriptReview};
pub(crate) use self::kept::commands as script_commands;
pub(super) use self::kept::{KEEP_SCRIPT, import_checked as check_import, keep_tool, kept_tools};
pub use self::kept::{KeptScript, ScriptCreator, ScriptParam};
pub(super) use self::mcp::{CALL_MCP_TOOL, FIND_TOOLS, MCP, McpAsks, direct_tools, form_commands};
pub use self::mcp::{McpFieldError, McpForm, mcp_field_checked, mcp_form_checked};
use self::run::{Answer, CALLS_MOST, Call, OPS_ALL, RHAI, Ran, Runner, With};
pub use self::secrets::HeldKey;
pub(super) use self::secrets::tell_secrets;
use self::store_calls::AGENTS;
pub use self::store_calls::ScriptStoreCall;
pub(super) use self::store_calls::StoreCalls;
use super::context::cut;
use super::exchange::run_of;
use super::looking::said;
use super::tools::{Outcome, reads, tools};
use super::*;
use crate::Session;

/// The tool's name.
pub(super) const RUN_SCRIPT: &str = "run_script";
/// The longest script run, in characters.
const SOURCE_MOST: usize = 20_000;
/// The most of what a script came to given back, in characters.
const VALUE_MOST: usize = 8_000;
/// The most changes a script proposes: each is a card to decide, and approved, a write opens
/// a message.
const PROPOSALS_MOST: usize = 20;
/// What a change says when its script failed after proposing it.
const WITHDRAWN: &str = "not made: the script failed before it ended";

/// The tools a script calls, as functions of its own: every one the model has (not scripts),
/// and `recall`, which reads what MailCraft's AI remembers as the model's own call does (only
/// what the chat's model may be given), and `save_to_folder`, with the chat's grants and
/// refusals. Memory's writes aren't a script's.
fn script_tools() -> Vec<String> {
    let more = [crate::session::ai::memory::RECALL, super::tools::SAVE_TO_FOLDER];
    tools().into_iter().map(|t| t.name).chain(more.map(str::to_string)).collect()
}

/// The example the model is shown: it runs, as a test checks.
pub(super) const EXAMPLE: &str = r#"let found = find_messages(#{query: "from:acme.example", limit: 50});
let unread = found.messages.filter(|m| m.unread);
for m in unread { print(`${m.when}: ${m.subject}`); }
let ids = unread.map(|m| m.id);
if ids.len() > 0 { print(move_messages(#{ids: ids, folder: "archive"}).proposed); }
ids.len()"#;

/// More the model is shown, each for what scripts were written wrong (issue #227): a loop
/// building a map, JSON in and out, an error caught. Each runs, as a test checks.
pub(super) const EXAMPLE_LOOP: &str = r#"let count = #{};
for m in find_messages(#{query: "is:unread", limit: 50}).messages {
    let who = m.from.email;
    count[who] = if who in count { count[who] + 1 } else { 1 };
}
count"#;
pub(super) const EXAMPLE_JSON: &str = r#"let data = parse_json(`{"items": [{"id": 7, "note": null}]}`);
let first = data.items[0];
let note = if first.note == () { "none" } else { first.note };
#{id: first.id, note: note}.to_json()"#;
pub(super) const EXAMPLE_ERROR: &str = r#"let texts = [];
for id in ids {
    try { texts.push(read_message(id).text); } catch (e) { print(`skipped ${id}: ${e}`); }
}
texts.len()"#;
/// A kept script's request, with a header, a secret and JSON both ways: it runs, as a test checks.
pub(super) const EXAMPLE_HTTP: &str = r#"let r = http(#{url: "https://api.example.com/orders", method: "POST",
    headers: #{Authorization: "Bearer " + secret("orders_key"), "Content-Type": "application/json"},
    body: #{since: params.since}.to_json()});
if r.status != 200 { throw `orders: HTTP ${r.status}`; }
parse_json(r.body).orders.map(|o| o.id)"#;

/// What a kept script may reach besides the mail, as the person set it (AI settings): HTTPS
/// requests, and a local browser.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::session::ai::assistant) struct Reach {
    pub(in crate::session::ai::assistant) http: bool,
    pub(in crate::session::ai::assistant) browser: bool,
}

/// What `run_script` says of a kept script's HTTPS requests, its browser, and runs mail
/// triggers: each told only when it's on.
const HTTP_TOLD: &str = r#" For HTTPS requests, propose a kept script: its own tool can use http(#{url, method, headers, body, timeout_ms}) when script internet access is enabled, except on blocked domains. Only url is required. HTTP evidence is redirectResponse for a redirect, emptyResponse for an empty body, or responseBody for returned bytes. A redirect stub does not establish what the destination contains. A body that isn't text (a PDF), or any with file: true (up to 10 MB), is kept as a file in this chat, never shown: evidence responseFile, r.file is #{id, name, type, bytes}, e.g. let r = http(#{url: params.url, file: true}); r.file.id. secret("name") gives a secret the person kept, only for headers or body to its hosts. A kept script's request, JSON out and in:
"#;
const BROWSER_TOLD: &str = r#" A successful browser navigation alone does not read the page: inspect its actual content. With local browser access enabled, a kept script can call browser(#{action, ...}). Use browser(#{action: "navigate", url: params.url}), then browser(#{action: "evaluate", expression: "document.body.innerText"}) to read text or browser(#{action: "screenshot"}) for an image. On desktop, wait_for checks whether a CSS selector exists. wait_actionable waits until its element can receive a click. click waits automatically. request_handoff pauses for the person to operate this tab and resume. check_verification checks for a verification notice after page changes. For a search form, click its visible field, type the query, then use press_key with key set to Enter to submit. On managed desktop providers snapshot returns accessible names and roles. click_role takes role and name, replace_label takes label and text (empty clears). read_title and read_url take no arguments, read_text and read_value take a CSS selector. wait_outcome takes a map of outcome names to visible CSS selectors and a timeout_ms, and returns a map with outcome. Other actions include tabs and close. Pass selector and text as named map fields when required. Desktop runs get a fresh private page by default. On the first browser call, a managed desktop driver can opt into a chat session by passing session: "chat". To select a named page, also pass page: "research" on that first call. Subsequent calls in the same script stay on that page even when the person switches tabs. Other runs with the same chat and permissions can select that name again."#;
const MAIL_TRIGGERED_TOLD: &str = r#" Mail-triggered runs cannot use http() or browser()."#;

/// The tool, as the model is told it, with the kept scripts named as functions and the MCP
/// servers `servers` its scripts may call.
fn description(kept: &[KeptScript], servers: &[String], reach: Reach) -> String {
    let names: Vec<&str> = kept::told_kept(kept).into_iter().map(|k| k.name.as_str()).collect();
    let mut said = described();
    // Only what the person turned on is told: a model needn't read of what it can't use.
    if reach.http {
        said.push_str(HTTP_TOLD);
        said.push_str(EXAMPLE_HTTP);
    }
    if reach.browser {
        said.push_str(BROWSER_TOLD);
    }
    if reach.http || reach.browser {
        said.push_str(MAIL_TRIGGERED_TOLD);
    }
    if !names.is_empty() {
        said.push_str(&format!(" The scripts kept are functions too, each taking one map, as their tools do: {}.", names.join(", ")));
    }
    said.push_str(&mcp::told(servers));
    said
}

/// The tool, as the model is told it.
fn described() -> String {
    format!(
        "Run a script, in Rhai, that calls the tools as functions, to do in one step what would take many calls. Each tool takes ONE map, written #{{key: value}}, or nothing: find_messages(#{{query: \"is:unread\", limit: 50}}), move_messages(#{{ids: ids, folder: \"archive\"}}); read_message(id) takes an id. {RHAI} The tools give data (maps and arrays) rather than text, for example:\n{EXAMPLE}\nA loop building a map (\"key\" in map tests for a key):\n{EXAMPLE_LOOP}\nJSON in and out (a JSON null is ()):\n{EXAMPLE_JSON}\nAn error caught, with ids a list of ids:\n{EXAMPLE_ERROR}\nA message has id, account, folder, date, when, from, to, cc, subject, unread, flagged, answered, bulk, files, categories and preview: from is #{{name, email}}, to and cc are arrays of those, bulk says it came from a list or a mass sender, and files says whether it has any (read_message's lists their names, and adds its text). Messages, events, people, tasks and notes have the ids the tools take; dates are Unix seconds, with `when` as the person reads them; now() is the time now. What it prints, and the value it ends with, come back to you. ask(question) or ask(question, text) asks the language model a question, about the text when given, and gives its answer as a string: for what code can't judge (does this message ask for a quote?); ask(question, text, schema) with a JSON Schema map gives its answer as data kept to it, e.g. ask(\"Who asks what, by when?\", r.text, #{{type: \"object\", properties: #{{who: #{{type: \"string\"}}, by: #{{type: \"string\"}}}}}}).who, or #{{type: \"boolean\"}} for a yes or no; at most 20, each taking the model's time. A tool that fails throws an error (try/catch). A tool that changes (move_messages, create_folder, add_task…) proposes the change and gives #{{proposed: what it does}}: nothing changes until the person approves it, after the script ended, and you're told what they decided. create_folder(#{{name: \"Receipts\", account: id}}) proposes a new folder (parent: the folder it goes in); a move_messages to it (its name) after it in the script is proposed with it, and made after it. add_rule(#{{name: \"Receipts\", account: id, where: #{{\"if\": \"from\", value: \"shop.example\", op: \"endsWith\"}}, actions: [#{{\"do\": \"moveTo\", value: \"Receipts\"}}]}}) proposes a rule, as the add_rule tool takes it (\"if\" and \"do\" in quotes: Rhai keeps those words); it acts on mail as it arrives, so propose moving the mail that's there too. list_rules() gives the rules with their ids, which change_rule and delete_rule take. recall(#{{query: \"supplier invoices\"}}) looks in what MailCraft remembers for the person, where memory is on, as the recall tool does: it only reads. parse_json(text) reads any JSON, and map.to_json() writes it. check_script checks a script without running it. At most 100 calls and 20 changes; no files or modules."
    )
}

/// `run_script`, as the model is told it.
pub(super) fn tool(kept: &[KeptScript], servers: &[String], reach: Reach) -> AiTool {
    AiTool {
        name: RUN_SCRIPT.into(),
        description: description(kept, servers, reach),
        schema: json!({"type": "object", "properties": {
            "script": {"type": "string", "description": "The script, in Rhai"},
            "what": {"type": "string", "description": "What it does, in a few words, for the person (\"Find who I haven't answered\")"}}, "required": ["script"]}),
    }
}

/// A script as it runs: its call, what its card says it does, its code (and what it was called
/// with, a kept script), and what its calls were answered so far.
struct Script {
    owner: Option<exchange::PluginScope>,
    grant: Option<mailcraft_store::plugins::Permissions>,
    nested_seen: std::collections::BTreeMap<String, u64>,
    run_id: u64,
    /// A default change applies to later runs. Each action still checks current permissions.
    browser_closed: bool,
    chrome_binding: Option<u64>,
    browser_endpoint: Option<mailcraft_model::job::BrowserTarget>,
    chat: String,
    call: AiToolCall,
    what: Phrase,
    source: String,
    params: Option<Value>,
    /// What `now()` gives: the time it began.
    now: i64,
    /// The run's time budget excludes time spent waiting for the person.
    budget_start: i64,
    log: Vec<(Call, Answer)>,
    /// The operations its runs took, in all.
    ops: u64,
}

/// What a script waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Wait {
    /// A message to download.
    Message(MessageKey),
    /// The answer to question `q`, which it asked.
    Answer(u64),
    /// A saved script needs the person to decide its named child call.
    McpApproval {
        call: String,
        since: i64,
        server: Box<crate::session::ai::McpServer>,
    },
    /// What call `id` to an MCP server gives.
    Mcp(u64),
    Browser(u64),
    Http(u64),
    /// What call `id` to the agents' store gives, once the window made it, queued at `since`:
    /// the person's answer to a change is waited for, and that time isn't the script's own.
    Store {
        id: u64,
        since: i64,
    },
    /// The vector search by meaning's question `id` asked for, for a search.
    Meaning(u64),
}

/// What came for a script waiting.
pub(super) enum Came {
    /// The message it waits for (or why it couldn't be downloaded).
    Body {
        failed: Option<String>,
    },
    /// The answer to its question (or why none came).
    Answer(Result<String, String>),
    /// What its call to an MCP server gave (or why it failed).
    Mcp(Result<Value, String>),
    /// A refused approval stops the script without overwriting the child card.
    McpRefused(String),
    Browser(Result<Value, String>),
    Http(Result<mailcraft_model::ScriptHttpResponse, String>),
    /// What its call to the agents' store gave (or why it didn't).
    Store(Result<Value, String>),
    /// Its search's question's vector (kept now, or why it isn't).
    Meaning,
}

/// A script waiting: the call that waits, and for what; how many times that call waited so far
/// (a search waits twice by meaning: [`super::MEANING_WAITS_MOST`]).
pub(crate) struct Paused {
    script: Script,
    waits: Call,
    on: Wait,
    waited: u8,
}

/// What a script's card says it does.
fn what_of(input: &Value) -> Phrase {
    let what = input.get("what").and_then(Value::as_str).map(str::trim).filter(|w| !w.is_empty());
    // The model's own words, as it wrote them; "Run a script" where it didn't say.
    what.map_or_else(|| phrase!("Run a script"), |w| Phrase::plain(w.chars().take(80).collect::<String>()))
}

/// What a script that ran gives back: what it printed, and what it came to.
fn came_to(printed: &str, value: &Value) -> String {
    let mut out = printed.trim_end().to_string();
    if !value.is_null() {
        let v = match value {
            Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!("It came to: {}", cut(&v, VALUE_MOST)));
    }
    if out.is_empty() { "It ran, and printed nothing.".into() } else { out }
}

impl Session {
    /// `run_script`: the script run, to its end or to a message one of its calls waits for.
    pub(super) fn tool_run_script(&mut self, chat: &mut Chat, profile: &AiProfile, call: &AiToolCall) -> Outcome {
        let what = what_of(&call.input);
        if !profile.scripts {
            return Outcome::failed(&what, format!("{} may not run scripts: the person decides that in AI settings", profile.name));
        }
        let source = call.input.get("script").and_then(Value::as_str).unwrap_or_default();
        if source.trim().is_empty() {
            return Outcome::failed(&what, "`script` is the script to run".into());
        }
        if source.chars().count() > SOURCE_MOST {
            return Outcome::failed(&what, format!("a script is at most {SOURCE_MOST} characters"));
        }
        let script = Script {
            owner: None,
            grant: None,
            nested_seen: Default::default(),
            run_id: self.ai.next_id(),
            browser_closed: false,
            chrome_binding: self.chrome_binding(&chat.id),
            browser_endpoint: self.prefs.ai.browser_for_chat(chat),
            chat: chat.id.clone(),
            call: call.clone(),
            what,
            source: source.to_string(),
            params: None,
            now: self.clock.now,
            budget_start: self.clock.now,
            log: Vec::new(),
            ops: 0,
        };
        self.script_go(chat, profile, script)
    }

    /// Run `script` as far as it goes: to its end, or to a message one of its calls waits for
    /// (kept then, for [`Session::script_body`]).
    fn script_go(&mut self, chat: &mut Chat, profile: &AiProfile, mut script: Script) -> Outcome {
        let what = script.what.clone();
        if !profile.scripts {
            withdraw(chat, &script.call.id);
            return Outcome::failed(&what, "This model may no longer run scripts.".into());
        }
        if self.clock.now.saturating_sub(script.budget_start) >= web::RUN_SECONDS && script.log.iter().any(|(call, _)| call.name == "http") {
            withdraw(chat, &script.call.id);
            return Outcome::failed(&what, "the script HTTP time limit was reached".into());
        }
        let names = script_tools();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.kept_load();
        let called = script.params.as_ref().map(|_| script.call.name.as_str());
        if called.is_some_and(|name| self.kept_on(name).is_none()) {
            withdraw(chat, &script.call.id);
            return Outcome::failed(&what, "the saved script was disabled".into());
        }
        let (library, grant) = self.script_permissions(called);
        if grant != script.grant || called.is_some_and(|name| self.script_owner(name).as_ref().ok() != Some(&script.owner)) {
            withdraw(chat, &script.call.id);
            return Outcome::failed(&what, "the plugin permissions changed during this run".into());
        }
        let profile = &permissions::profile(profile, grant.as_ref());
        let with = With { library: &library, params: script.params.as_ref() };
        let mut runner = match Runner::with(&script.source, with, &names, script.now) {
            Ok(r) => r,
            Err(why) => return Outcome::failed(&what, why),
        };
        // Each turn answers one more call, or ends: the calls and the operations are bounded.
        loop {
            let (ran, ops) = runner.run(&script.log, OPS_ALL.saturating_sub(script.ops));
            self.record_nested_uses(&runner.entries.borrow(), &mut script.nested_seen, script.params.as_ref().map(|_| script.call.name.as_str()));
            script.ops = script.ops.saturating_add(ops);
            let call = match ran {
                Ran::Done { printed, value } => return Outcome::ran(&what, Vec::new(), came_to(&printed, &value), Value::Null),
                Ran::Failed(why) => {
                    withdraw(chat, &script.call.id);
                    return Outcome::failed(&what, why);
                }
                Ran::Needs(call) => call,
            };
            if let Err(reason) = permissions::allows(grant.as_ref(), &call) {
                withdraw(chat, &script.call.id);
                return Outcome::failed(&what, reason.into());
            }
            match self.script_call(chat, profile, &mut script, &call) {
                Ok(answer) => script.log.push((call, answer)),
                Err(on) => {
                    let at = (script.chat.clone(), script.call.id.clone());
                    self.ai.assistant.scripts.insert(at, Paused { script, waits: call, on, waited: 1 });
                    return Outcome::Scripting { what };
                }
            }
        }
    }

    /// Make a script's call (its next): what it was answered, or what it waits for. Its run
    /// shows under the script's card, and holds what it found, as the model's own do; a change
    /// proposed holds what it was called with, to be made from once approved.
    fn script_call(&mut self, chat: &mut Chat, profile: &AiProfile, script: &mut Script, call: &Call) -> Result<Answer, Wait> {
        let id = format!("{}#{}", script.call.id, script.log.len().saturating_add(1));
        let made = AiToolCall { id, name: call.name.clone(), input: call.input.clone() };
        if call.name == secrets::SECRET {
            return Ok(self.script_secret(chat, &call.input));
        }
        // A secret goes into an http() request alone: given to anything else, the run stops.
        if call.name != "http" && secrets::holds_secret(&call.input) {
            return Ok(Answer::Stopped(secrets::ONLY_HTTP.into()));
        }
        if call.name == "script_review_facts" {
            return Ok(match self.review_facts(call.input["name"].as_str().unwrap_or_default()) {
                Ok(data) => Answer::Gave(data),
                Err(reason) => Answer::Failed(reason),
            });
        }
        if call.name == "browser" {
            return self.script_browser(chat, profile, script, &call.input);
        }
        if call.name == "http" {
            return self.script_http(chat, profile, script, &call.input);
        }
        if call.name == ASK {
            return self.script_ask(chat, profile, script, made);
        }
        if call.name == MCP {
            return self.script_mcp(chat, profile, script, made);
        }
        if call.name == AGENTS {
            return self.script_store(chat, script, made);
        }
        let proposed = chat.runs.iter().filter(|r| r.part_of.as_deref() == Some(script.call.id.as_str()) && !r.input.is_null()).count();
        let outcome = if !reads(&call.name) && script.owner.as_ref().is_some_and(|o| !o.allows_proposal(self, chat, &made)) {
            Outcome::failed(Phrase::plain(&call.name), "this change is outside the plugin permissions".into())
        } else if call.name == FIND_TOOLS {
            self.script_find_tools(chat, profile, &call.input)
        } else if !script_tools().contains(&call.name) {
            Outcome::failed(Phrase::plain(&call.name), format!("a script can't call `{}`", call.name.chars().take(64).collect::<String>()))
        } else if proposed >= PROPOSALS_MOST && !reads(&call.name) {
            Outcome::failed(Phrase::plain(&call.name), format!("a script proposes at most {PROPOSALS_MOST} changes: propose the rest after it"))
        } else {
            self.tool_call(chat, profile, &made)
        };
        let (answer, input) = match &outcome {
            Outcome::Ran { data, .. } => (Ok(Answer::Gave(data.clone())), Value::Null),
            Outcome::Failed { result, .. } => (Ok(Answer::Failed(result.clone())), Value::Null),
            Outcome::Waiting { key, .. } => (Err(Wait::Message(key.clone())), Value::Null),
            Outcome::Meaning { id, .. } => (Err(Wait::Meaning(*id)), Value::Null),
            Outcome::Proposed { what, .. } => (Ok(Answer::Gave(json!({"proposed": what}))), call.input.clone()),
            Outcome::Scripting { .. } => (Ok(Answer::Failed("a script can't run a script".into())), Value::Null),
        };
        let mut run = ToolRun { part_of: Some(script.call.id.clone()), input, ..run_of(&made, outcome) };
        if run.state == RunState::Proposed {
            run.script_owner = script.owner.clone();
        }
        match chat.run_mut(&run.call) {
            Some(r) => *r = run,
            None => chat.runs.push(run),
        }
        answer
    }

    /// A message came, or couldn't: the scripts waiting for it go on.
    /// Search by meaning's question `id` was answered: the scripts whose searches waited go on.
    pub(super) fn script_meaning(&mut self, id: u64) {
        let on = Wait::Meaning(id);
        let waiting: Vec<(String, String)> = self.ai.assistant.scripts.iter().filter(|(_, p)| p.on == on).map(|(at, _)| at.clone()).collect();
        for at in waiting {
            self.script_resume(&at, Came::Meaning);
        }
    }

    pub(super) fn script_body(&mut self, key: &MessageKey, failed: Option<&str>) {
        let on = Wait::Message(key.clone());
        let waiting: Vec<(String, String)> = self.ai.assistant.scripts.iter().filter(|(_, p)| p.on == on).map(|(at, _)| at.clone()).collect();
        for at in waiting {
            self.script_resume(&at, Came::Body { failed: failed.map(str::to_string) });
        }
    }

    /// What script `at` (its chat and call) waited for came: it goes on from there, and its chat
    /// with it once it ends.
    pub(super) fn script_resume(&mut self, at: &(String, String), came: Came) {
        let Some(Paused { mut script, waits, on, waited }) = self.ai.assistant.scripts.remove(at) else { return };
        let browser = (waits.name == "browser" || script.log.iter().any(|(c, _)| c.name == "browser")).then_some(script.run_id);
        let Ok(mut chat) = self.take_chat(&script.chat) else {
            self.close_script_browser(browser);
            return;
        };
        // Stopped meanwhile: let go.
        if !chat.run(&script.call.id).is_some_and(|r| r.state == RunState::Waiting) {
            self.close_script_browser(browser);
            self.put_chat(chat);
            return;
        }
        let part = format!("{}#{}", script.call.id, script.log.len().saturating_add(1));
        let outcome = match self.assistant_profile(&chat) {
            Err(e) => {
                if let Came::Mcp(result) = &came
                    && let Some(r) = chat.run_mut(&part)
                {
                    // The call already ran. Settle the card without releasing its response to the revoked profile.
                    r.state = match result {
                        Ok(_) if r.input.is_null() => RunState::Ran,
                        Ok(_) => RunState::Done,
                        Err(_) => RunState::Failed,
                    };
                    r.result = "The script's model is no longer available.".into();
                }
                withdraw(&mut chat, &script.call.id);
                Outcome::failed(&script.what, said(&e))
            }
            Ok(profile) => {
                let answer = match came {
                    Came::Body { failed: Some(e) } => Answer::Failed(format!("the message couldn't be downloaded: {e}")),
                    Came::Body { failed: None } => self
                        .script_call(&mut chat, &profile, &mut script, &waits)
                        .unwrap_or_else(|_| Answer::Failed("the message came, but couldn't be read".into())),
                    Came::Answer(Ok(text)) => match asking::answer_value(&waits.input, &text) {
                        Ok((value, shown)) => {
                            if let Some(r) = chat.run_mut(&part) {
                                r.state = RunState::Ran;
                                r.result = cut(&shown, VALUE_MOST);
                            }
                            Answer::Gave(value)
                        }
                        Err(why) => Answer::Failed(why),
                    },
                    Came::Answer(Err(e)) => Answer::Failed(format!("the model couldn't answer: {e}")),
                    Came::McpRefused(why) => Answer::Stopped(why),
                    Came::Mcp(Ok(value)) => {
                        if let Some(r) = chat.run_mut(&part) {
                            r.state = if r.input.is_null() { RunState::Ran } else { RunState::Done };
                            r.result = cut(value.as_str().map_or_else(|| value.to_string(), str::to_string).trim(), VALUE_MOST);
                        }
                        Answer::Gave(value)
                    }
                    Came::Mcp(Err(e)) => Answer::Failed(format!("the MCP server couldn't answer: {e}")),
                    Came::Browser(Ok(value)) if waits.input["action"] == "close" => {
                        self.close_browser_page(&chat.id, script.run_id);
                        script.browser_closed = true;
                        Answer::Gave(value)
                    }
                    Came::Browser(Ok(value)) => Answer::Gave(value),
                    Came::Browser(Err(why))
                        if waits.input["action"] == "wait_outcome"
                            && (why == mailcraft_model::job::BrowserResult::SESSION_CLOSED || why == "The browser page was closed.") =>
                    {
                        self.forget_browser_sharing(script.run_id);
                        script.browser_closed = true;
                        Answer::Gave(serde_json::json!({"outcome":"closed"}))
                    }
                    // Chrome is used only under its chat's connection. Its failed URL must never
                    // become a retry in a managed browser.
                    Came::Browser(Err(why)) if script.browser_endpoint == Some(mailcraft_model::job::BrowserTarget::ChromeTab) => {
                        let operation = waits.input["action"].as_str().unwrap_or("request");
                        let reason = why.trim_end_matches('.');
                        Answer::Stopped(format!("Chrome {operation} failed: {reason}. This operation returned no page content."))
                    }
                    Came::Browser(Err(why)) => {
                        if why == mailcraft_model::job::BrowserResult::SESSION_CLOSED {
                            self.forget_browser_sharing(script.run_id);
                        }
                        let operation = waits.input["action"].as_str().unwrap_or("request");
                        if operation == "navigate"
                            && let Some(url) = waits.input["url"].as_str()
                        {
                            self.remember_failed_navigation(&chat.id, script.run_id, url, script.owner.clone());
                        }
                        use mailcraft_model::job::BrowserTarget;
                        let provider = match &script.browser_endpoint {
                            Some(BrowserTarget::Cef) => "CEF",
                            Some(BrowserTarget::AgentBrowser) => "agent-browser",
                            Some(BrowserTarget::Endpoint(_)) => "local debugger",
                            Some(BrowserTarget::ChromeTab) => "Chrome",
                            Some(BrowserTarget::Mcp(_)) => "MCP",
                            None => "unconfigured",
                        };
                        Answer::Stopped(format!(
                            "{provider} browser {operation} failed: {why}. This operation returned no page content. Choose a browser for this chat before trying again."
                        ))
                    }
                    Came::Http(Ok(response)) => self.http_answer(&mut chat, &part, waits.input.get("url").and_then(Value::as_str), response),
                    Came::Http(Err(why)) => Answer::Stopped(why),
                    Came::Store(came) => store_calls::came(&mut chat, &part, came),
                    Came::Meaning => match self.script_call(&mut chat, &profile, &mut script, &waits) {
                        Ok(answer) => answer,
                        // Its question's vector came, and it waits for the messages likest
                        // it: a second wait, for something else. Never a third, nor for the
                        // same again: a search mustn't wait in a loop.
                        Err(next @ Wait::Meaning(_)) if waited < super::MEANING_WAITS_MOST && next != on => {
                            let paused = Paused { script, waits, on: next, waited: waited.saturating_add(1) };
                            self.ai.assistant.scripts.insert(at.clone(), paused);
                            self.put_chat(chat);
                            return;
                        }
                        // Waited its most, or would wait for the same again: by its words alone.
                        Err(_) => match self.by_words_alone(|s| s.script_call(&mut chat, &profile, &mut script, &waits)) {
                            Ok(answer) => answer,
                            Err(_) => Answer::Failed(super::MEANING_UNUSED.into()),
                        },
                    },
                };
                if let Answer::Failed(why) = &answer
                    && let Some(r) = chat.run_mut(&part)
                {
                    r.state = RunState::Failed;
                    r.result = why.clone();
                }
                script.log.push((waits, answer));
                self.script_go(&mut chat, &profile, script)
            }
        };
        if !matches!(outcome, Outcome::Scripting { .. }) {
            self.close_script_browser(browser);
        }
        if !matches!(outcome, Outcome::Scripting { .. })
            && let Some(made) = chat.open_calls().into_iter().find(|c| c.id == at.1)
            && let Some(r) = chat.run_mut(&at.1)
        {
            *r = run_of(&made, outcome);
        }
        let id = chat.id.clone();
        self.put_chat(chat);
        self.assistant_go_on(&id);
    }

    /// Chat `chat`'s calls were settled: its scripts waiting stop, and so do their reads and
    /// questions.
    pub(super) fn scripts_stopped(&mut self, chat: &mut Chat) {
        self.scripts_let_go(&chat.id);
        for r in chat.runs.iter_mut().filter(|r| r.part_of.is_some() && r.state == RunState::Waiting) {
            r.state = RunState::Failed;
            r.result = match r.tool.as_str() {
                ASK => "stopped before the answer came",
                MCP => "stopped before the server answered",
                AGENTS => "stopped before the agents' store answered",
                _ => "stopped before the message came",
            }
            .into();
        }
    }

    pub(in crate::session::ai) fn browser_was_closed(&mut self, run: u64) {
        for paused in self.ai.assistant.scripts.values_mut().filter(|p| p.script.run_id == run) {
            paused.script.browser_closed = true;
        }
    }
    /// Chat `chat`'s runs of script `name` can't browse again: the runs of them that used the
    /// browser. Another chat's runs of the same script go on.
    pub(in crate::session::ai) fn end_script_browsing(&mut self, chat: &str, name: &str) -> Vec<u64> {
        let mut runs = Vec::new();
        for (_, paused) in self.ai.assistant.scripts.iter_mut().filter(|((owner, _), p)| owner == chat && p.script.call.name == name) {
            paused.script.browser_closed = true;
            if paused.waits.name == "browser" || paused.script.log.iter().any(|(call, _)| call.name == "browser") {
                runs.push(paused.script.run_id);
            }
        }
        runs
    }

    pub(in crate::session::ai) fn extend_browser_pause(&mut self, run: u64, elapsed: i64) {
        for paused in self.ai.assistant.scripts.values_mut().filter(|p| p.script.run_id == run) {
            paused.script.budget_start = paused.script.budget_start.saturating_add(elapsed);
        }
    }

    fn script_browsers<'a>(&'a self, chat: &'a str) -> impl Iterator<Item = (u64, mailcraft_model::job::BrowserTarget, String, Option<u64>)> + 'a {
        self.ai
            .assistant
            .scripts
            .iter()
            .filter(move |((owner, _), p)| {
                owner == chat && (p.waits.name == "browser" || p.script.log.iter().any(|(call, _)| call.name == "browser"))
            })
            .filter(|(_, p)| !p.script.browser_closed)
            .filter_map(|(_, p)| {
                p.script.browser_endpoint.clone().map(|target| {
                    let waiting = if let Wait::Browser(id) = p.on { Some(id) } else { None };
                    (p.script.run_id, target, p.script.call.name.clone(), waiting)
                })
            })
    }

    pub(in crate::session::ai) fn browser_handoff_owner(&self, id: u64) -> Option<(String, u64, mailcraft_model::job::BrowserTarget, String)> {
        let ((chat, _), paused) = self.ai.assistant.scripts.iter().find(|(_, p)| p.on == Wait::Browser(id) && !p.script.browser_closed)?;
        Some((chat.clone(), paused.script.run_id, paused.script.browser_endpoint.clone()?, paused.script.call.name.clone()))
    }

    pub(crate) fn active_script_browser(&self, chat: &str) -> Option<(u64, mailcraft_model::job::BrowserTarget, String, Option<u64>)> {
        self.script_browsers(chat).min_by_key(|(run, ..)| *run)
    }

    /// Native phone shells can reveal only the pages owned by this transcript.
    pub fn chat_browser_runs(&self, chat: &str) -> Vec<(u64, String)> {
        let mut runs: Vec<_> = self.script_browsers(chat).map(|(run, _, name, _)| (run, name)).collect();
        runs.sort_by_key(|(run, _)| *run);
        runs
    }

    /// Chat `id`'s scripts waiting are let go, and the questions and calls to MCP servers they
    /// made with them, and the calls approved: their answers are dropped as they come. What the
    /// servers asked meanwhile is let go too.
    pub(super) fn scripts_let_go(&mut self, id: &str) {
        let mine = |at: &(String, String)| at.0 == id;
        let runs: Vec<_> = self
            .ai
            .assistant
            .scripts
            .iter()
            .filter(|(at, p)| mine(at) && (p.waits.name == "browser" || p.script.log.iter().any(|(c, _)| c.name == "browser")))
            .map(|(_, p)| p.script.run_id)
            .collect();
        for run in runs {
            self.close_script_browser(Some(run));
        }
        let waits: Vec<Wait> = self.ai.assistant.scripts.iter().filter(|(at, _)| mine(at)).map(|(_, p)| p.on.clone()).collect();
        self.ai.assistant.scripts.retain(|at, _| !mine(at));
        self.ai.assistant.mcp_approved.retain(|_, at| !mine(at));
        self.ai.assistant.mcp_reads.retain(|_, at| !mine(at));
        self.web_let_go(id);
        self.seeing_let_go(id);
        // What its calls' servers asked meanwhile, of a model or of the person.
        self.mcp_asks_let_go(id);
        for on in waits {
            match on {
                Wait::Answer(q) => {
                    self.ai.assistant.script_asks.remove(&q);
                    self.assistant_let_go(q);
                }
                Wait::Mcp(call) => {
                    self.ai.assistant.script_mcps.remove(&call);
                }
                Wait::Http(id) => self.jobs.push(mailcraft_model::Job::Ai { work: mailcraft_model::AiWork::Cancel { id } }),
                Wait::Store { id, .. } => self.store_call_let_go(id),
                Wait::Message(_) | Wait::Browser(_) | Wait::Meaning(_) | Wait::McpApproval { .. } => {}
            }
        }
    }
}

/// Script `call` failed: the changes it proposed are not to be made, as only a run that ends
/// is heard.
fn withdraw(chat: &mut Chat, call: &str) {
    for r in chat.runs.iter_mut().filter(|r| r.part_of.as_deref() == Some(call) && r.state == RunState::Proposed) {
        r.state = RunState::Failed;
        r.result = WITHDRAWN.into();
    }
}

/// What became of the changes script `call` proposed, for the model, after what it came to:
/// nothing when it proposed none.
pub(super) fn decided(chat: &Chat, call: &str) -> String {
    let lines: Vec<String> = chat
        .runs
        .iter()
        .filter(|r| r.part_of.as_deref() == Some(call) && !r.input.is_null())
        .map(|r| {
            let went = match r.state {
                RunState::Done => format!("approved. {}", r.result),
                RunState::Declined => format!("the person declined: nothing changed. {}", r.result),
                RunState::Proposed => "not decided".into(),
                // A call to an MCP server approved, whose answer didn't come.
                RunState::Waiting => "approved, but stopped before the server answered: it may have been done".into(),
                _ => format!("couldn't be done: {}", r.result),
            };
            format!("- {}: {}", r.what, went.trim_end())
        })
        .collect();
    if lines.is_empty() { String::new() } else { format!("\n\nWhat it proposed:\n{}", lines.join("\n")) }
}

/// The fuzzer's: `source` run as the assistant runs a script, its calls answered in turn by the
/// JSON values `answers` holds, one after another (past them, a call fails). What it came to,
/// as the model would be told.
#[doc(hidden)]
pub fn run_script_against(source: &str, answers: &[u8]) -> String {
    let answers: Vec<Value> =
        serde_json::Deserializer::from_slice(answers).into_iter::<Value>().map_while(Result::ok).take(CALLS_MOST.saturating_add(1)).collect();
    let names = script_tools();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut runner = match Runner::new(source, &names, 0) {
        Ok(r) => r,
        Err(why) => return why,
    };
    let (mut log, mut ops) = (Vec::new(), 0u64);
    // Each turn answers one more call, or ends: the replay stops past the calls a script makes.
    loop {
        let (ran, used) = runner.run(&log, OPS_ALL.saturating_sub(ops));
        ops = ops.saturating_add(used);
        match ran {
            Ran::Done { printed, value } => return came_to(&printed, &value),
            Ran::Failed(why) => return why,
            Ran::Needs(call) => {
                let answer = answers.get(log.len()).cloned().map_or_else(|| Answer::Failed("no answer".into()), Answer::Gave);
                log.push((call, answer));
            }
        }
    }
}
