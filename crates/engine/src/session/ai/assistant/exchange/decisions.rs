//! What the person does to a reply under way: approves or declines what it proposed, stops it,
//! or asks its model again (Try again).

use super::*;

impl Session {
    /// Approve or decline what chat `id` proposed: `call`'s, or all of it. What was decided.
    pub(crate) fn assistant_decide(&mut self, id: &str, call: Option<&str>, approve: bool) -> Result<usize, CmdError> {
        let mut chat = self.take_chat(id)?;
        if approve && chat.plugin_scope.is_some() && chat.skill.is_some() {
            self.skills_load();
        }
        self.ai.assistant.traces.decided(id, self.clock.now);
        let mut open: Vec<AiToolCall> = chat.proposals().into_iter().filter(|c| call.is_none_or(|x| x == c.id)).collect();
        // New folders first, moves and deletes last: `changes::made_order`.
        open.sort_by_key(|c| super::changes::made_order(&c.name));
        // Before any is made: what folder a move names by its name is the one proposed with it.
        let planned = self.folders_proposed(&chat);
        let mut refused = Vec::new();
        for c in &open {
            let (state, result, found) = if approve && !self.proposal_permitted(&chat, c) {
                (RunState::Failed, "The plugin no longer permits this action.".into(), Vec::new())
            } else if approve && (c.name == script::MCP || c.name == script::CALL_MCP_TOOL) {
                let (state, result) = self.mcp_approve(&chat, c);
                (state, result, Vec::new())
            } else if approve && c.name == skills::USE_SKILL {
                let (state, result) = self.skill_switch_approved(&mut chat, c);
                (state, result, Vec::new())
            } else if approve
                && c.name == script::KEEP_SCRIPT
                && c.input["replace"] == true
                && chat.run(&c.id).and_then(|r| r.script_base.as_ref()).is_none_or(|base| self.script_base(&c.input).as_ref() != Some(base))
            {
                (RunState::Failed, "The script has changed or its original definition is unavailable. Propose the edit again.".into(), Vec::new())
            } else if approve {
                match self.change_to_make(&chat, &c.name, &c.input, &planned).and_then(|ch| self.apply_change(ch)) {
                    Ok((done, found)) => (RunState::Done, done, found),
                    Err(why) => (RunState::Failed, why, Vec::new()),
                }
            } else {
                (RunState::Declined, String::new(), Vec::new())
            };
            if c.name == script::MCP && matches!(state, RunState::Declined | RunState::Failed) {
                refused.push((c.id.clone(), if state == RunState::Declined { "The person declined the MCP call.".into() } else { result.clone() }));
            }
            if let Some(r) = chat.run_mut(&c.id) {
                r.state = state;
                r.result = result;
                r.found = found;
            }
        }
        self.put_chat(chat);
        for (child, why) in refused {
            self.refused_mcp_approval(id, &child, why);
        }
        // A loop that waited on a message declined drafts again.
        for c in open.iter().filter(|c| !approve && c.name == mailcraft_model::loops::SEND_IN_LOOP) {
            self.loop_send_declined(id, &c.id);
        }
        if open.is_empty() {
            return Err(CmdError::Disabled("nothing proposed waits for that".into()));
        }
        self.assistant_go_on(id);
        Ok(open.len())
    }

    /// Chat `id` stops: the answer it waits for is let go as it comes, and what it proposed is
    /// declined.
    pub(crate) fn assistant_stop(&mut self, id: &str) -> Result<bool, CmdError> {
        let mut chat = self.take_chat(id)?;
        chat.answer_due = false;
        // Summing up its start: that question let go too.
        let summarising = self.ai.assistant.summarising(id);
        if let Some(q) = summarising {
            self.ai.assistant.summarising.remove(&q);
            self.assistant_let_go(q);
        }
        let asked = self.ai.assistant.asking(id);
        if let Some(q) = asked {
            // What came of the answer stays, to read; the next answer takes its place.
            let came = self
                .ai
                .part(q)
                .filter(|(text, _)| !text.trim().is_empty())
                .map(|(text, thinking)| (text.trim_end().to_string(), thinking.to_string()));
            self.assistant_let_go(q);
            if let Some((text, thinking)) = came {
                let at = self.clock.now;
                let sources = chat.sources_of(&text);
                let turn = AiTurn::assistant(&text);
                chat.turns.push(ChatTurn {
                    turn,
                    thinking,
                    context: Vec::new(),
                    context_text: String::new(),
                    cut: false,
                    stopped: true,
                    at,
                    sources,
                });
            }
        }
        let open = !chat.open_calls().is_empty();
        if open {
            let results = self.settle_open(&mut chat, "Stopped: nothing changed.");
            let turn = AiTurn { role: AiRole::User, text: String::new(), calls: Vec::new(), results, images: Vec::new(), thoughts: Vec::new() };
            let at = self.clock.now;
            chat.turns.push(ChatTurn {
                turn,
                thinking: String::new(),
                context: Vec::new(),
                context_text: String::new(),
                cut: false,
                stopped: false,
                at,
                sources: Vec::new(),
            });
        }
        self.close_browser_pane(id);
        self.ai.assistant.traces.end(&chat, TraceEnd::Stopped, None, self.clock.now);
        self.put_chat(chat);
        Ok(asked.is_some() || open || summarising.is_some())
    }

    /// Ask chat `id`'s model again, as the chat is, without the person writing (Try again): after
    /// its question failed, it was stopped, or its steps ran out. An answer stopped as it came
    /// gives way to the new one.
    pub(crate) fn assistant_retry(&mut self, id: &str) -> Result<(), CmdError> {
        if self.ai.assistant.asking(id).is_some() || self.ai.assistant.summarising(id).is_some() {
            return Err(CmdError::Disabled("MailCraft's AI is still answering in this chat: wait for it, or stop it".into()));
        }
        let chat = self.assistant_chat(id)?;
        if !chat.can_ask_again() {
            return Err(CmdError::Disabled("there's nothing to ask again here: decide what it proposed, or write what you want next".into()));
        }
        if chat.turns.last().is_some_and(|t| t.stopped) {
            chat.turns.pop();
        }
        chat.error = None;
        self.assistant_changed(id);
        self.ai.assistant.steps_anew(id);
        let now = self.clock.now;
        let a = &mut self.ai.assistant;
        if let Some(c) = a.chats.get(id) {
            a.traces.begin(c, now);
        }
        self.assistant_ask(id)
    }
}
