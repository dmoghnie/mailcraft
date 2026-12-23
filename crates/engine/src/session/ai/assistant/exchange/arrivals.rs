//! What comes back to a chat's open calls: what they came to, settled for its model; a message
//! downloaded for a read waiting on it; search by meaning's answer for a search waiting on it.

use super::*;

impl Session {
    /// What `chat`'s open calls came to, for the model: one not decided is declined (`declined`
    /// says why), one waiting is stopped.
    pub(super) fn settle_open(&mut self, chat: &mut Chat, declined: &str) -> Vec<AiToolResult> {
        let calls = chat.open_calls();
        let not_decided = if declined.is_empty() { "Not decided: nothing changed." } else { declined };
        let ids: HashSet<&str> = calls.iter().map(|c| c.id.as_str()).collect();
        let scripts = |r: &ToolRun| r.part_of.as_deref().is_some_and(|p| ids.contains(p));
        for r in chat.runs.iter_mut().filter(|r| r.state == RunState::Proposed && scripts(r)) {
            r.state = RunState::Declined;
            r.result = not_decided.into();
        }
        let mut results = Vec::new();
        let mut loops_declined = Vec::new();
        let mut helpers_stopped = Vec::new();
        let fence = chat.fence_nonce();
        for c in &calls {
            // What became of the changes a script proposed comes after what it came to.
            let proposed = script::decided(chat, &c.id);
            let scripting = self.ai.assistant.scripts.contains_key(&(chat.id.clone(), c.id.clone()));
            // It read mail, or a script it ran did (what it printed or came to may quote it).
            // Or it read the web, or a document in a folder granted, which others wrote too.
            let carries = chat.runs.iter().any(|r| {
                (r.call == c.id || r.part_of.as_deref() == Some(c.id.as_str()))
                    && (!r.messages.is_empty()
                        || super::super::tools::is_web_tool(&r.tool)
                        || super::super::tools::is_chrome_tool(&r.tool)
                        || r.found.iter().any(|f| matches!(f, super::super::Found::Document { .. })))
            });
            let Some(run) = chat.run_mut(&c.id) else {
                results.push(AiToolResult { id: c.id.clone(), content: "not run".into(), error: true });
                continue;
            };
            match run.state {
                RunState::Proposed => {
                    run.state = RunState::Declined;
                    run.result = not_decided.into();
                    if run.tool == mailcraft_model::loops::SEND_IN_LOOP {
                        loops_declined.push(c.id.clone());
                    }
                }
                RunState::Waiting if run.tool == DELEGATE => {
                    run.state = RunState::Failed;
                    run.result = "stopped before the helper finished".into();
                    helpers_stopped.push(c.id.clone());
                }
                RunState::Waiting if scripting => {
                    run.state = RunState::Failed;
                    run.result = "stopped before the script ended".into();
                }
                RunState::Waiting => {
                    run.state = RunState::Failed;
                    let server = run.tool == script::CALL_MCP_TOOL || super::super::tools::is_web_tool(&run.tool);
                    let seeing = run.tool == super::super::tools::LOOK_AT_FILES && run.messages.is_empty();
                    run.result = if super::super::tools::is_chrome_tool(&run.tool) {
                        "stopped before Chrome answered"
                    } else if server {
                        "stopped before the server answered"
                    } else if seeing {
                        "stopped before the model for pictures answered"
                    } else {
                        "stopped before the message came"
                    }
                    .into();
                }
                RunState::Ran | RunState::Failed | RunState::Done | RunState::Declined | RunState::PutOff => {}
            }
            let content = match run.state {
                RunState::Done if run.by_always => format!("{} {}", super::changes::MADE_BY_ALWAYS, run.result),
                RunState::Done => format!("Approved. {}", run.result),
                RunState::Declined => format!("The person declined: nothing changed. {}", run.result),
                // What carries messages is mail: fenced off as data.
                RunState::Ran if carries => format!("{}{proposed}", super::looking::fence::fenced(&fence, &run.result)),
                _ => format!("{}{proposed}", run.result),
            };
            results.push(AiToolResult { id: c.id.clone(), content, error: run.state == RunState::Failed });
            // The model's copy, whole, is the turn's now; the card shows the start of it.
            if run.state == RunState::Ran {
                run.result = cut(&run.result, RUN_RESULT_KEPT);
            }
        }
        self.scripts_stopped(chat);
        // Its helpers at work, or waiting to start, stop with it.
        for call in helpers_stopped {
            self.helper_stopped(&chat.id, &call);
        }
        // A loop that waited on a message left undecided drafts again.
        for call in loops_declined {
            self.loop_send_declined(&chat.id, &call);
        }
        results
    }

    /// A message came, or couldn't: the reads and scripts waiting for it go on.
    pub(crate) fn assistant_body(&mut self, key: &MessageKey, failed: Option<&str>) {
        self.script_body(key, failed);
        let id = key.to_id();
        let waiting = |c: &Chat| c.runs.iter().any(|r| r.state == RunState::Waiting && r.messages.first() == Some(&id));
        let chats: Vec<String> = self.ai.assistant.chats.values().filter(|c| waiting(c)).map(|c| c.id.clone()).collect();
        for chat_id in chats {
            let Ok(mut chat) = self.take_chat(&chat_id) else { continue };
            let profile = self.assistant_profile(&chat);
            for call in chat.open_calls() {
                if !chat.run(&call.id).is_some_and(|r| r.state == RunState::Waiting && r.messages.first() == Some(&id)) {
                    continue;
                }
                let outcome = match (&profile, failed) {
                    (_, Some(e)) => Outcome::failed(Phrase::plain(&call.name), format!("the message couldn't be downloaded: {e}")),
                    (Err(e), None) => Outcome::failed(Phrase::plain(&call.name), said(e)),
                    (Ok(p), None) if call.name == super::super::tools::READ_FILE => match self.tool_read_file(&mut chat, p, &call.input) {
                        Outcome::Waiting { what, .. } => Outcome::failed(&what, "the message came, but couldn't be read".into()),
                        o => o,
                    },
                    // It asks the model for pictures now: it waits for that answer instead.
                    (Ok(p), None) if call.name == super::super::tools::LOOK_AT_FILES => match self.tool_look_at_files(&mut chat, p, &call) {
                        Outcome::Waiting { what, .. } => Outcome::failed(&what, "the message came, but couldn't be read".into()),
                        o => o,
                    },
                    (Ok(p), None) => match self.tool_read_message(&mut chat, p, &call.input) {
                        Outcome::Waiting { what, .. } => Outcome::failed(&what, "the message came, but couldn't be read".into()),
                        o => o,
                    },
                };
                if let Some(r) = chat.run_mut(&call.id) {
                    *r = run_of(&call, outcome);
                }
            }
            self.put_chat(chat);
            self.assistant_go_on(&chat_id);
        }
    }

    /// What search by meaning's `id` asked for came (a question's vector, or the messages likest
    /// it), or couldn't: the searches waiting for it are made again (it's kept now, or why it
    /// isn't), and the scripts.
    pub(crate) fn assistant_meaning_came(&mut self, id: u64) {
        self.script_meaning(id);
        for (chat_id, call_id, waited) in self.ai.assistant.meaning_waits.remove(&id).unwrap_or_default() {
            let Ok(mut chat) = self.take_chat(&chat_id) else { continue };
            // Stopped meanwhile: let go.
            let Some(call) = chat.open_calls().into_iter().find(|c| c.id == call_id && chat.run(&c.id).is_some_and(|r| r.state == RunState::Waiting))
            else {
                self.put_chat(chat);
                continue;
            };
            let outcome = match self.assistant_profile(&chat) {
                Err(e) => Outcome::failed(Phrase::plain(&call.name), said(&e)),
                Ok(p) => match self.tool_call(&mut chat, &p, &call) {
                    // Its question's vector came, and it waits for the messages likest it: a
                    // second wait, for something else. Never a third, nor for the same again:
                    // a search mustn't wait in a loop.
                    Outcome::Meaning { what, id: next } if waited < MEANING_WAITS_MOST && next != id => {
                        self.ai.assistant.meaning_waits.entry(next).or_default().push((chat_id.clone(), call.id.clone(), waited.saturating_add(1)));
                        Outcome::Meaning { what, id: next }
                    }
                    // Waited its most, or would wait for the same again: by its words alone.
                    Outcome::Meaning { .. } => match self.by_words_alone(|s| s.tool_call(&mut chat, &p, &call)) {
                        Outcome::Meaning { what, .. } => Outcome::failed(&what, MEANING_UNUSED.into()),
                        o => o,
                    },
                    o => o,
                },
            };
            if let Some(r) = chat.run_mut(&call.id) {
                *r = run_of(&call, outcome);
            }
            self.put_chat(chat);
            self.assistant_go_on(&chat_id);
        }
    }
}
