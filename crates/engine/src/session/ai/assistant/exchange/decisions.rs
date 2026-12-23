//! What the person does to a reply under way: approves or declines what it proposed, stops it,
//! or asks its model again (Try again).

use super::*;
use crate::session::ai::assistant::changes::MadeBy;

impl Session {
    /// Approve or decline what chat `id` proposed: `call`'s, on its card, or, with none named,
    /// all of it that may be taken together (`together.rs`: the same set approving and
    /// declining, but that a loop's message and a proposed loop are declined with the rest).
    /// How many were decided. With `always`, approving one call also lets MailCraft's AI make
    /// that kind of change in those accounts, from there, without asking from now on (an Always
    /// allow rule): refused, and nothing decided, when Undo couldn't put it back.
    pub(crate) fn assistant_decide(&mut self, id: &str, call: Option<&str>, approve: bool, always: bool) -> Result<usize, CmdError> {
        let one = call.map(|c| [c.to_string()]);
        self.assistant_decide_calls(id, one.as_ref().map(<[String; 1]>::as_slice), approve, always)
    }

    /// [`Session::assistant_decide`], of the set `calls`, shown to be decided together (none:
    /// all that may be).
    pub(super) fn assistant_decide_calls(&mut self, id: &str, calls: Option<&[String]>, approve: bool, always: bool) -> Result<usize, CmdError> {
        if always {
            let one = match calls {
                Some([one]) => Some(one.as_str()),
                _ => None,
            };
            self.always_from_decision(id, one, approve)?;
        }
        // All of it: what may go together, as it stands now. A delete and the rest decided
        // alone stay on their own cards; a loop's message, and a proposed loop's first one, is
        // approved on its own card and declined with the rest (owner decision 1, fork issue 184).
        let all = match calls {
            Some(_) => None,
            None => Some(self.together_in(id, approve)),
        };
        let named = |c: &AiToolCall| calls.or(all.as_deref()).is_some_and(|set| set.contains(&c.id));
        let mut chat = self.take_chat(id)?;
        if approve && chat.plugin_scope.is_some() && chat.skill.is_some() {
            self.skills_load();
        }
        self.ai.assistant.traces.decided(id, self.clock.now);
        let mut open: Vec<AiToolCall> = chat.proposals().into_iter().filter(named).collect();
        // New folders first, moves and deletes last: `changes::made_order`.
        open.sort_by_key(|c| super::changes::made_order(&c.name));
        // Before any is made: what folder a move names by its name is the one proposed with it.
        let planned = self.folders_proposed(&chat);
        // What each is, for memory to learn from what the person decides: before any is made.
        let shaped = self.shapes_of(&chat, &open);
        let mut refused = Vec::new();
        for c in &open {
            let (state, result, found) = if approve && !self.proposal_permitted(&chat, c) {
                (RunState::Failed, "The plugin no longer permits this action.".into(), Vec::new())
            } else if approve && (c.name == script::MCP || c.name == script::CALL_MCP_TOOL) {
                let (state, result) = self.mcp_approve(&chat, c);
                (state, result, Vec::new())
            } else if approve && tools::is_chrome_tool(&c.name) {
                let (state, result) = self.chrome_approve(&chat, c);
                (state, result, Vec::new())
            } else if approve && c.name == tools::SAVE_TO_FOLDER {
                let (state, result) = self.save_approved(&chat, c);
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
                let what = chat.run(&c.id).map(|r| r.what.clone()).unwrap_or_default();
                let made = self.change_to_make(&chat, &c.name, &c.input, &planned).and_then(|ch| {
                    let messages = ch.ids().len();
                    self.make_recorded(&mut chat, &c.id, &what, messages, MadeBy::Approved, ch)
                });
                match made {
                    Ok((done, found)) => (RunState::Done, done, found),
                    Err(why) => (RunState::Failed, why, Vec::new()),
                }
            } else {
                (RunState::Declined, String::new(), Vec::new())
            };
            if !approve && tools::is_chrome_tool(&c.name) {
                self.chrome_declined(&chat.id, &c.id);
            }
            if c.name == script::MCP && matches!(state, RunState::Declined | RunState::Failed) {
                refused.push((c.id.clone(), if state == RunState::Declined { "The person declined the MCP call.".into() } else { result.clone() }));
            }
            if let Some(r) = chat.run_mut(&c.id) {
                r.state = state;
                r.result = result;
                r.found = found;
            }
        }
        self.decisions_learned(&chat, shaped);
        self.put_chat(chat);
        for (child, why) in refused {
            self.refused_mcp_approval(id, &child, why);
        }
        // A loop that waited on a message declined drafts again.
        for c in open.iter().filter(|c| !approve && c.name == mailcraft_model::loops::SEND_IN_LOOP) {
            self.loop_send_declined(id, &c.id);
        }
        if open.is_empty() {
            let alone = calls.is_none() && self.ai.assistant.chat(id).is_some_and(Chat::waits_on_person);
            let why = if alone { "what waits there is decided one at a time: name its `call`" } else { "nothing proposed waits for that" };
            return Err(CmdError::Disabled(why.into()));
        }
        self.assistant_go_on(id);
        Ok(open.len())
    }

    /// Chat `id`'s proposal `call` settled as `state`, with `result` for its model, by what the
    /// person did elsewhere than on its card (an agent proposed, made in its editor); then the
    /// chat goes on, as after a decision. An error where no such proposal waits.
    pub(in crate::session::ai::assistant) fn assistant_settle(
        &mut self,
        id: &str,
        call: &str,
        state: RunState,
        result: String,
    ) -> Result<(), CmdError> {
        let mut chat = self.take_chat(id)?;
        let waits = chat.proposals().iter().any(|c| c.id == call);
        if waits && let Some(r) = chat.run_mut(call) {
            r.state = state;
            r.result = result;
        }
        self.put_chat(chat);
        if !waits {
            return Err(CmdError::Disabled("nothing proposed waits for that".into()));
        }
        self.ai.assistant.traces.decided(id, self.clock.now);
        self.assistant_go_on(id);
        Ok(())
    }

    /// The Always allow rule approving chat `id`'s `call` with `always` adds, added: refused
    /// unless it's one call, approved, that Undo could put back.
    fn always_from_decision(&mut self, id: &str, call: Option<&str>, approve: bool) -> Result<(), CmdError> {
        let (Some(call), true) = (call, approve) else {
            return Err(CmdError::Params("`always` goes with approving one `call`".into()));
        };
        let chat = self.assistant_chat(id)?.clone();
        let proposed =
            chat.proposals().into_iter().find(|c| c.id == call).ok_or_else(|| CmdError::Disabled("nothing proposed waits for that".into()))?;
        let offer = self.always_offer(&chat, &proposed).map_err(|why| CmdError::Disabled(format!("it can't be always allowed: {}", why.said())))?;
        // A tool approved again as it stands now takes the place of the rule for it as it stood.
        let rules = match &offer.action {
            crate::allowing::Allowable::McpTool { server, tool, shape } => {
                crate::allowing::without_stale_tool(&self.prefs.ai.always, (server, tool, shape), &offer.source)
            }
            _ => self.prefs.ai.always.clone(),
        };
        self.prefs.ai.always =
            crate::allowing::with_allowed(&rules, &offer.action, &offer.accounts, &offer.source, self.clock.now).map_err(CmdError::Params)?;
        Ok(())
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
                    agent_changed: None,
                    memory: Vec::new(),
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
                agent_changed: None,
                memory: Vec::new(),
            });
        }
        self.close_browser_pane(id);
        // Its calls to Chrome stop; Chrome stays connected, with the sites approved in it.
        self.chrome_forget(id);
        self.ai.assistant.traces.end(&chat, TraceEnd::Stopped, None, self.clock.now);
        self.put_chat(chat);
        Ok(asked.is_some() || open || summarising.is_some())
    }

    /// Ask chat `id`'s model again, as the chat is, without the person writing (Retry answer):
    /// after its question failed, it was stopped, or its steps ran out. An answer stopped as it
    /// came gives way to the new one, and is kept as a version of the chat to go back to (fork
    /// issue 191: it was dropped); what the reply already changed stays as it is. Not while the
    /// outcome of a send the chat belongs to isn't known: asked again, it could send it twice.
    pub(crate) fn assistant_retry(&mut self, id: &str) -> Result<(), CmdError> {
        if self.ai.assistant.asking(id).is_some() || self.ai.assistant.summarising(id).is_some() {
            return Err(CmdError::Disabled("MailCraft's AI is still answering in this chat: wait for it, or stop it".into()));
        }
        if self.ai.assistant.chats.get(id).is_some_and(|c| self.send_unsettled_for(c)) {
            return Err(CmdError::Disabled(mailcraft_model::loops::CHECK_SEND_FIRST.into()));
        }
        let chat = self.assistant_chat(id)?;
        if !chat.can_ask_again() {
            return Err(CmdError::Disabled("there's nothing to ask again here: decide what it proposed, or write what you want next".into()));
        }
        let kept = branches::keep_stopped(chat);
        chat.error = None;
        self.assistant_changed(id);
        self.ai.assistant.steps_anew(id);
        let now = self.clock.now;
        let a = &mut self.ai.assistant;
        if let Some(c) = a.chats.get(id) {
            a.traces.begin(c, now);
        }
        self.agent_rev_noted(id);
        let asked = self.assistant_ask(id);
        // It couldn't be asked: the stopped answer is the chat's last turn again.
        if asked.is_err()
            && let (Some(kept), Ok(chat)) = (kept, self.assistant_chat(id))
        {
            branches::put_stopped_back(chat, kept);
            self.assistant_changed(id);
        }
        asked
    }
}
