//! The assistant's side of an open loop's message (the loops' sending is `crate::loops`'s): what
//! `send_in_loop` asks for, checked as the message it is, as it's proposed and again as it's made
//! once the person approves it; the proposal a loop waits on, for the person to approve with what
//! more the loop may send; and what a run read, for the gate to weigh (owner decision 5).

use mailcraft_model::loops::{LOOP_BODY_MOST, LOOP_SUBJECT_MOST, LoopFile, LoopItem, LoopOutgoing, PEOPLE_MOST, Run, SEND_IN_LOOP, read_outside};

use super::*;
use crate::CmdError;

/// A loop's message as the person revised it before approving it: whom it goes to and who's
/// copied, its subject and its text, each as they gave it (`None`: as it was).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Revised {
    pub(crate) to: Option<Vec<String>>,
    pub(crate) cc: Option<Vec<String>>,
    pub(crate) subject: Option<String>,
    pub(crate) body: Option<String>,
}

impl Revised {
    /// Whether the person changed anything of it.
    pub(crate) fn any(&self) -> bool {
        self.to.is_some() || self.cc.is_some() || self.subject.is_some() || self.body.is_some()
    }

    /// What `v` gives of a revision, each part checked as a loop's message is: addresses that
    /// are addresses, at least one in To when it's given, a subject and a text within their caps
    /// and not empty.
    fn of(v: &Value) -> Result<Revised, CmdError> {
        let given = |k: &str| v.get(k).is_some_and(|x| !x.is_null());
        let to = given("to").then(|| addresses_in(v, "to")).transpose().map_err(CmdError::Params)?;
        let cc = given("cc").then(|| addresses_in(v, "cc")).transpose().map_err(CmdError::Params)?;
        if to.as_ref().is_some_and(Vec::is_empty) {
            return Err(CmdError::Params("`to`: at least one address".into()));
        }
        let text = |k: &str| -> Result<Option<String>, CmdError> {
            if !given(k) {
                return Ok(None);
            }
            let text = v.get(k).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
            text.map(|t| Some(t.to_string())).ok_or_else(|| CmdError::Params(format!("`{k}`: text, not empty")))
        };
        let (subject, body) = (text("subject")?, text("body")?);
        if subject.as_ref().is_some_and(|t| t.chars().count() > LOOP_SUBJECT_MOST) {
            return Err(CmdError::Params(format!("`subject`: at most {LOOP_SUBJECT_MOST} characters")));
        }
        if body.as_ref().is_some_and(|b| b.len() > LOOP_BODY_MOST) {
            return Err(CmdError::Params("`body` is too long for a message".into()));
        }
        Ok(Revised { to, cc, subject, body })
    }
}

/// Addresses given as a list, or written in one string (`,` or `;` between them).
pub(super) fn addresses_in(input: &Value, name: &str) -> Result<Vec<String>, String> {
    let list: Vec<String> = match input.get(name) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) => s.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect(),
        Some(Value::Array(a)) if a.len() <= PEOPLE_MOST => a
            .iter()
            .map(|v| v.as_str().map(|s| s.trim().to_string()).ok_or(format!("`{name}`: each address is a string")))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(format!("`{name}`: at most {PEOPLE_MOST} addresses")),
    };
    if list.len() > PEOPLE_MOST {
        return Err(format!("`{name}`: at most {PEOPLE_MOST} addresses"));
    }
    for a in &list {
        addr::parse_list(a).map_err(|bad| format!("`{name}`: not an email address: {bad}"))?;
    }
    Ok(list)
}

/// A loop's message's text and its subject (`body`, `subject`), checked.
pub(super) fn loop_message_of(input: &Value) -> Result<(String, Option<String>), String> {
    let body = input.get("body").and_then(Value::as_str).unwrap_or_default();
    if body.trim().is_empty() {
        return Err("`body` is required".into());
    }
    if body.len() > LOOP_BODY_MOST {
        return Err("that's too long for a message".into());
    }
    let subject = input.get("subject").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    if subject.as_ref().is_some_and(|t| t.chars().count() > LOOP_SUBJECT_MOST) {
        return Err(format!("`subject`: at most {LOOP_SUBJECT_MOST} characters"));
    }
    Ok((body.to_string(), subject))
}

/// The line on the card of a loop's message.
pub(in crate::session::ai::assistant) fn card_line(out: &LoopOutgoing) -> Phrase {
    let to = out.to.iter().chain(&out.cc).map(String::as_str).collect::<Vec<_>>().join(", ");
    let about = out.subject.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let with = match out.files.as_slice() {
        [] => Part::Text(String::new()),
        [one] => Part::Phrase(phrase!(" with {file}", file = one.name.as_str())),
        many => Part::Phrase(phrase!(" with {n} files", n = many.len())),
    };
    match (to.is_empty(), about) {
        (true, None) => phrase!("Send the open loop's message{with}", with = with),
        (false, None) => phrase!("Send the open loop's message to {to}{with}", to = to, with = with),
        (true, Some(about)) => phrase!("Send the open loop's message{with}: {subject}", with = with, subject = about),
        (false, Some(about)) => phrase!("Send the open loop's message to {to}{with}: {subject}", to = to, with = with, subject = about),
    }
}

/// Whether tool `tool`, having run, gave a run something from outside a loop's conversation,
/// whatever it found. Mail's tools are weighed by the messages they found instead (folders give
/// only names and counts); the plan, proposals, writes to memory and what moves the loop on read
/// nothing. Every other read does: the person's events, people, tasks, notes, rules, deals and
/// memories (`everything_with` among them), and what an MCP server or a script gave, which can't
/// be told apart from other mail, or from elsewhere.
fn gave_outside(s: &Session, tool: &str) -> bool {
    match tool {
        "find_messages" | "grep_messages" | "read_message" | "read_thread" | "selected_messages" | "list_folders" => false,
        super::super::tools::READ_FILE | super::super::tools::LOOK_AT_FILES => false,
        super::super::exchange::PLAN_TOOL | super::super::tools::MAKE_FILE => false,
        // A helper's answer may hold anything it read (owner decision 5).
        script::MCP | script::CALL_MCP_TOOL | script::RUN_SCRIPT | script::FIND_TOOLS | super::super::exchange::DELEGATE => true,
        // A page in the person's Chrome is someone else's words too.
        t if super::super::tools::is_chrome_tool(t) => true,
        t if super::super::tools::reads(t) => true,
        t => s.kept_on(t).is_some(),
    }
}

impl Session {
    /// `send_in_loop`'s `input`, in chat `chat`, checked as the message it asks for: its loop
    /// (the chat's own when not said) one whose account the chat's model may read, the message
    /// it answers one the chat saw.
    pub(super) fn loop_send_of(&mut self, chat: &Chat, input: &Value) -> Result<Change, String> {
        let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let loop_id = s("loop").map(str::to_string).or_else(|| chat.loop_id.clone()).ok_or("`loop` (the loop's id) is required")?;
        let account = self.loop_item(&loop_id).map_err(|e| said(&e))?.account;
        self.readable_by(chat, &account)?;
        let (body, subject) = loop_message_of(input)?;
        let reply_to = match s("reply_to") {
            Some(id) => {
                let k = chat.message_named(id).ok_or("`reply_to` must be a message's id, as the tools give it")?;
                self.readable_by(chat, &k.account)?;
                Some(k.to_id())
            }
            None => None,
        };
        let (to, cc) = (addresses_in(input, "to")?, addresses_in(input, "cc")?);
        // With files, the gate always asks (owner decision 1: anything new is asked).
        let files = self.files_given(chat, input)?.into_iter().map(|a| LoopFile { name: a.name, mime: a.mime, data: a.data }).collect();
        Ok(Change::LoopSend(Box::new(LoopOutgoing { loop_id, body, to, cc, subject, reply_to, files })))
    }

    /// The loop's message proposed as call `call` of chat `chat`, still waiting for the person,
    /// checked as it would be made.
    pub(crate) fn loop_send_proposed(&mut self, chat: &str, call: &str) -> Result<LoopOutgoing, CmdError> {
        let c = self.assistant_chat(chat)?.clone();
        let proposed = c.proposals().into_iter().find(|p| p.id == call && p.name == SEND_IN_LOOP);
        let proposed = proposed.ok_or_else(|| CmdError::Disabled("that message doesn't wait for approval any more".into()))?;
        match self.change_to_make(&c, SEND_IN_LOOP, &proposed.input, &[]) {
            Ok(Change::LoopSend(out)) => Ok(*out),
            Ok(_) => Err(CmdError::Failed("that isn't a loop's message".into())),
            Err(why) => Err(CmdError::Failed(why)),
        }
    }

    /// The loop's message proposed as call `call` of chat `chat`, revised by the person before
    /// they approve it: to `to` and copied to `cc`, called `subject` and saying `body`, as `v`
    /// gives them (addresses as a list, or one string; what isn't given stays as it is), its
    /// card saying so. Every part is checked before any changes ([`Revised::of`]). What they
    /// changed, as given.
    pub(crate) fn loop_proposal_revised(&mut self, chat: &str, call: &str, v: &Value) -> Result<Revised, CmdError> {
        let revised = Revised::of(v)?;
        if !revised.any() {
            return Ok(revised);
        }
        let mut c = self.take_chat(chat)?;
        let revise = |input: &mut Value| {
            let Some(o) = input.as_object_mut() else { return false };
            if let Some(to) = &revised.to {
                o.insert("to".into(), json!(to));
            }
            if let Some(cc) = &revised.cc {
                o.insert("cc".into(), json!(cc));
            }
            if let Some(subject) = &revised.subject {
                o.insert("subject".into(), json!(subject));
            }
            if let Some(body) = &revised.body {
                o.insert("body".into(), json!(body));
            }
            true
        };
        let mut found = false;
        // The model's own call: what it's made from once approved.
        if let Some(t) = c.turns.last_mut() {
            for k in t.turn.calls.iter_mut().filter(|k| k.id == call && k.name == SEND_IN_LOOP) {
                found |= revise(&mut k.input);
            }
        }
        let card = |input: &Value| -> Option<Phrase> {
            let list = |k: &str| addresses_in(input, k).ok().unwrap_or_default();
            let subject = input.get("subject").and_then(Value::as_str).map(str::to_string);
            Some(card_line(&LoopOutgoing { to: list("to"), cc: list("cc"), subject, ..LoopOutgoing::default() }))
        };
        let model_input = c.turns.last().and_then(|t| t.turn.calls.iter().find(|k| k.id == call)).map(|k| k.input.clone());
        for r in c.runs.iter_mut().filter(|r| r.call == call && r.tool == SEND_IN_LOOP && r.state == RunState::Proposed) {
            // A script's: what it's made from is the run's own.
            if !r.input.is_null() {
                found |= revise(&mut r.input);
            }
            let input = if r.input.is_null() { model_input.clone() } else { Some(r.input.clone()) };
            if let Some(what) = input.as_ref().and_then(card) {
                r.say(what);
            }
        }
        self.put_chat(c);
        if found { Ok(revised) } else { Err(CmdError::Disabled("that message doesn't wait for approval any more".into())) }
    }

    /// What call `call` of chat `chat` came to, as its card says it.
    pub(crate) fn assistant_call_said(&self, chat: &str, call: &str) -> Option<String> {
        self.ai.assistant.chat(chat).and_then(|c| c.run(call)).map(|r| r.result.clone()).filter(|r| !r.is_empty())
    }

    /// What chat `chat`'s run did, for the gate to weigh a message of loop `item` by: whether
    /// incoming mail began it, and whether it read anything outside the loop's approved
    /// conversation (owner decision 5). What it found counts as read, as what the person pointed
    /// at does; a message no longer here counts as outside. So does whatever else it read
    /// ([`gave_outside`]): the person's events, people, tasks, notes, rules, deals and memories, an
    /// MCP server's or a script's answer, none of them the conversation; and anything read that
    /// isn't mail ([`read_beside_mail`]): a reply that asks for the person's notes, or their
    /// calendar, mustn't have them sent without asking.
    pub fn loop_run_of(&mut self, chat: &Chat, item: &LoopItem) -> Run {
        let seen: Vec<String> = chat.seen().map(str::to_string).collect();
        let read: Vec<String> =
            seen.iter().map(|k| MessageKey::from_id(k).and_then(|k| self.shared_of(&k)).map(|m| m.message_id.clone()).unwrap_or_default()).collect();
        let outside = item.approval.as_ref().is_some_and(|a| read_outside(read.iter().map(String::as_str), a)) || read_beside_mail(chat);
        let given: Vec<String> = chat.runs.iter().filter(|r| matches!(r.state, RunState::Ran | RunState::Done)).map(|r| r.tool.clone()).collect();
        let elsewhere = given.iter().any(|t| gave_outside(self, t));
        Run { started_by_mail: chat.started_by_mail, read_outside_thread: outside || elsewhere }
    }
}

/// The tools whose reads are all of mail, each message counted by its id ([`Chat::seen`]), or
/// that read nothing of the person's: a folder's name and counts, the model's own plan, a script
/// (each of its calls is counted apart) and a script's question to a model.
const MAIL_READS: [&str; 11] = [
    "find_messages",
    "grep_messages",
    "read_message",
    "read_thread",
    super::super::tools::READ_FILE,
    super::super::tools::LOOK_AT_FILES,
    "selected_messages",
    "list_folders",
    exchange::PLAN_TOOL,
    script::RUN_SCRIPT,
    script::ASK,
];

/// Whether `chat` read anything but mail: the calendar, contacts, tasks, notes, deals, rules,
/// memory, an MCP server, a kept script's own tool, the web. What reads nothing doesn't count:
/// writing to memory, loading tools, and what moves the loop on.
fn read_beside_mail(chat: &Chat) -> bool {
    let reads_nothing = |t: &str| {
        crate::session::ai::memory::writes_memory(t)
            || [super::super::tools::LOAD_TOOLS, super::super::tools::MAKE_FILE].contains(&t)
            || mailcraft_model::loops::acts_at_once(t)
    };
    chat.runs.iter().any(|r| r.state == RunState::Ran && !MAIL_READS.contains(&r.tool.as_str()) && !reads_nothing(&r.tool))
}

#[cfg(test)]
impl Session {
    /// `chat` kept as the assistant's, for a loop's tests to propose in.
    pub(crate) fn chat_put_for_tests(&mut self, chat: Chat) {
        self.put_chat(chat);
    }
}
