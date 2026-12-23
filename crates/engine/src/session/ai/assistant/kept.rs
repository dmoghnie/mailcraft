//! The assistant's chats kept on this computer: a list of them (`assistant.json`), and each
//! chat in a file of its own (`assistant-<id>.json`), read when it's first wanted. A deleted
//! chat's file goes. Without a cache (the browser's), they last as long as the session. Where
//! the session has the system keychain, they're kept sealed ([`lock`]).

use super::*;
use crate::{CmdError, Session};

use mailcraft_store::{Store, StoreError};

mod agents;
mod lock;

pub use agents::{AgentBox, AgentInstance, AgentRun, AgentState, AgentTrigger, InstanceStanding, RunSaid};
pub(super) use agents::{AgentEdit, Agents};
pub(super) use agents::{agent_commands, mcp_ungranted};
pub(super) use lock::Lock;
pub(in crate::session::ai) use lock::{INSTRUCTIONS_DOC, Kept, MEMORY_DOC, MEMORY_VECTORS_DOC, write as write_sealed};

/// The list of chats kept.
const HEADS_DOC: &str = "assistant.json";

/// How each chat's file is named: this, its id, `.json`.
const CHAT_DOC: &str = "assistant-";

/// Why a locked chat can't be read.
const LOCKED: &str = "this chat is locked: its key isn't in this computer's keychain";

/// What a chat says, read again, when MailCraft closed before the answer it waited for came.
const CUT_SHORT: &str = "MailCraft closed before the answer came: send again to go on";

/// What a read says, read again, when MailCraft closed before its message was downloaded.
const NOT_READ: &str = "MailCraft closed before the message came";

/// What a script says, read again, when MailCraft closed while it waited.
const NOT_ENDED: &str = "MailCraft closed before the script ended";

/// What a call that started a helper says, read again, when MailCraft closed before it answered:
/// helpers aren't begun again, and what they proposed stays to be decided.
const NOT_HELPED: &str = "MailCraft closed before the helper finished";

/// What a call to an MCP server says, read again, when MailCraft closed before its answer came.
const NOT_SERVED: &str = "MailCraft closed before the server answered";
/// A call to Chrome waiting: MailCraft closed, and Chrome's connection with it.
const NOT_CHROME: &str = "MailCraft closed before Chrome answered, and Chrome disconnected";

/// What a script's question says, read again, when MailCraft closed before its answer came.
const NOT_ANSWERED: &str = "MailCraft closed before the answer came";

/// How often old chats are looked for, in seconds: a chat is a day old at the least.
const EXPIRE_EVERY: i64 = 3_600;

/// `chat` as the last run left it, read again: nothing is on its way now, so the answer or the
/// message it waited for says it never came, and the person sends again to go on.
fn left_off(chat: Chat) -> Chat {
    let waited = chat.runs.iter().any(|r| r.state == RunState::Waiting);
    let interrupted: HashSet<_> = chat
        .runs
        .iter()
        .filter(|r| r.state == RunState::Waiting && r.part_of.is_none() && r.tool != script::RUN_SCRIPT)
        .map(|r| r.call.clone())
        .collect();
    // A script, kept or not, made calls of its own.
    let scripts: HashSet<String> = chat.runs.iter().filter_map(|r| r.part_of.clone()).collect();
    let runs: Vec<_> = chat
        .runs
        .into_iter()
        .map(|r| match r.state {
            RunState::Proposed if r.tool == script::MCP && r.part_of.as_ref().is_some_and(|parent| interrupted.contains(parent)) => {
                ToolRun { state: RunState::Failed, result: NOT_ENDED.into(), ..r }
            }
            RunState::Waiting => {
                let result = match r.tool.as_str() {
                    script::RUN_SCRIPT => NOT_ENDED,
                    script::ASK => NOT_ANSWERED,
                    script::MCP | script::CALL_MCP_TOOL => NOT_SERVED,
                    t if tools::is_chrome_tool(t) => NOT_CHROME,
                    exchange::DELEGATE => NOT_HELPED,
                    _ if scripts.contains(&r.call) => NOT_ENDED,
                    _ => NOT_READ,
                };
                ToolRun { state: RunState::Failed, result: result.into(), ..r }
            }
            _ => r,
        })
        .collect();
    let cut = chat.answer_due || (waited && !runs.iter().any(|r| r.state == RunState::Proposed));
    let error = chat.error.or_else(|| cut.then(|| CUT_SHORT.to_string()));
    Chat { runs, error, answer_due: false, ..chat }
}

/// Chat `id`'s row in the list, from what it holds; none for one with nothing said (a file
/// lost, or set aside as damaged).
fn head_of(id: &str, chat: &Chat) -> Option<ChatHead> {
    (!chat.turns.is_empty()).then(|| ChatHead {
        unread: false,
        automation_origin: origin_of(chat),
        parent: chat.helper.as_ref().map(|h| h.parent.clone()),
        agent: chat.agent.clone(),
        waits_on_you: Some(chat.waits_on_person()),
        id: id.to_string(),
        title: chat.title.clone(),
        created: chat.created,
        updated: chat.updated,
        locked: false,
        blank: false,
    })
}

/// What began `chat`, where it's an automation.
fn origin_of(chat: &Chat) -> Option<super::AutomationOrigin> {
    chat.automation_origin.or(chat.started_by_mail.then_some(super::AutomationOrigin::MailArrival))
}

/// A chat's file.
fn chat_doc(id: &str) -> String {
    format!("{CHAT_DOC}{id}.json")
}

/// The ids of the chats whose files are kept, listed or not.
fn kept_ids(store: &Store) -> Vec<String> {
    store.doc_names(CHAT_DOC).iter().filter_map(|n| n.strip_prefix(CHAT_DOC)?.strip_suffix(".json").map(str::to_string)).collect()
}

impl Session {
    /// The list of chats, read once. A chat whose file is kept but isn't listed (the list
    /// damaged and set aside, or not read) is listed again from its file: left out, Delete all
    /// would miss it.
    pub(super) fn assistant_load(&mut self) {
        if std::mem::replace(&mut self.ai.assistant.loaded, true) {
            return;
        }
        let Some(store) = self.store.clone() else { return };
        let mut listed = match self.chat_file::<Vec<ChatHead>>(HEADS_DOC) {
            Ok(Kept::Read(heads)) => heads,
            // Made again from the chats' files, each listed as locked if it is.
            Ok(Kept::Locked) => {
                log::warn!("the list of MailCraft's AI chats is locked: its key isn't in this computer's keychain");
                Vec::new()
            }
            Err(e) => {
                log::warn!("the list of MailCraft's AI chats couldn't be read: {e}");
                Vec::new()
            }
        };
        let locked = self.locked_ids();
        for head in &mut listed {
            head.locked = locked.contains(&head.id);
        }
        // A blank one (listed while it was locked) has its name and dates read from it now.
        let mut filled = false;
        for head in listed.iter_mut().filter(|h| (h.waits_on_you.is_none() || h.blank) && !h.locked) {
            match self.chat_file::<Chat>(&chat_doc(&head.id)) {
                Ok(Kept::Read(chat)) if head.blank => {
                    if let Some(read) = head_of(&head.id, &chat) {
                        *head = ChatHead { unread: head.unread, ..read };
                        filled = true;
                        self.ai.assistant.heads_changed = true;
                    }
                }
                Ok(Kept::Read(chat)) => {
                    head.waits_on_you = Some(chat.waits_on_person());
                    head.automation_origin = origin_of(&chat);
                    self.ai.assistant.heads_changed = true;
                }
                Ok(Kept::Locked) => head.locked = true,
                Err(_) => {}
            }
        }
        if filled {
            listed.sort_by_key(|h| h.created);
        }
        let mut unlisted = Vec::new();
        for id in kept_ids(&store).into_iter().filter(|id| !listed.iter().any(|h| h.id == *id)) {
            match self.chat_file::<Chat>(&chat_doc(&id)) {
                Ok(Kept::Read(c)) => unlisted.extend(head_of(&id, &c)),
                // Listed, to be deleted: its name and dates are sealed in it, blanks here.
                Ok(Kept::Locked) => unlisted.push(ChatHead { id, locked: true, blank: true, waits_on_you: Some(false), ..ChatHead::default() }),
                Err(_) => {}
            }
        }
        if unlisted.is_empty() {
            self.ai.assistant.heads = listed;
            return;
        }
        let mut heads: Vec<ChatHead> = listed.into_iter().chain(unlisted).collect();
        heads.sort_by_key(|h| h.created);
        self.ai.assistant.heads = heads;
        self.ai.assistant.heads_changed = true;
    }

    /// Chat `id`, read if it isn't yet; an error when there's none.
    pub(super) fn assistant_chat(&mut self, id: &str) -> Result<&mut Chat, CmdError> {
        self.assistant_load();
        // Its agent is known before anything is done in it: what it may use is the agent's say.
        self.agents_load();
        let a = &self.ai.assistant;
        if !a.chats.contains_key(id) {
            if !a.heads.iter().any(|h| h.id == id) {
                return Err(CmdError::Params(format!("no chat {id}")));
            }
            // A locked chat is never read as empty: written, it would replace what's sealed.
            let chat = match self.chat_file::<Chat>(&chat_doc(id)) {
                Ok(Kept::Read(chat)) => chat,
                Ok(Kept::Locked) => {
                    if let Some(head) = self.ai.assistant.heads.iter_mut().find(|h| h.id == id) {
                        head.locked = true;
                    }
                    return Err(CmdError::Failed(LOCKED.into()));
                }
                Err(e) => return Err(CmdError::Failed(format!("the chat couldn't be read: {e}"))),
            };
            let head = self.ai.assistant.heads.iter().find(|h| h.id == id).cloned().unwrap_or_default();
            // One whose file was lost is begun again, empty. A blank one (listed while it was
            // locked, its key come since) keeps its own name, and lists it.
            let chat = if head.blank {
                left_off(Chat { id: head.id, ..chat })
            } else {
                left_off(Chat { id: head.id, title: head.title, created: head.created, ..chat })
            };
            let read = head_of(id, &chat);
            if let Some(h) = self.ai.assistant.heads.iter_mut().find(|h| h.id == id) {
                h.locked = false;
                if let Some(read) = read.filter(|_| h.blank) {
                    *h = ChatHead { unread: h.unread, ..read };
                    self.ai.assistant.heads_changed = true;
                }
            }
            self.ai.assistant.chats.insert(id.to_string(), chat);
            self.agent_head_filled(id);
        }
        self.ai.assistant.chats.get_mut(id).ok_or_else(|| CmdError::Params(format!("no chat {id}")))
    }

    /// A new chat, named after what it begins with.
    pub(super) fn assistant_new(&mut self, title: &str, profile: Option<String>) -> String {
        self.assistant_load();
        // Not the id of a chat whose file is kept, listed or not (one that couldn't be read):
        // its file would be written over.
        let kept = self.store.as_ref().map(kept_ids).unwrap_or_default();
        let ids = self.ai.assistant.heads.iter().map(|h| h.id.as_str()).chain(kept.iter().map(String::as_str));
        let n = ids.filter_map(|id| id.strip_prefix('c').and_then(|n| n.parse::<u64>().ok())).max().unwrap_or(0);
        let id = format!("c{}", n.saturating_add(1));
        let now = self.clock.now;
        let title = title_of(title);
        self.ai.assistant.heads.push(ChatHead {
            unread: false,
            automation_origin: None,
            parent: None,
            agent: None,
            id: id.clone(),
            title: title.clone(),
            created: now,
            updated: now,
            waits_on_you: Some(false),
            locked: false,
            blank: false,
        });
        let chat = Chat { id: id.clone(), title, created: now, updated: now, profile, ..Chat::default() };
        self.ai.assistant.chats.insert(id.clone(), chat);
        self.assistant_changed(&id);
        id
    }

    /// A chat of its own begun for open loop `loop_id` of `account` (`loops/waking.rs`), saying
    /// `text` and pointing at `context`: its id. Its model must be allowed `account`'s mail, as
    /// for any chat holding it; `started_by_mail`, incoming mail woke it. One that couldn't be
    /// begun isn't kept: it would be empty.
    pub(crate) fn assistant_begin(
        &mut self,
        text: &str,
        context: &[ContextItem],
        loop_id: &str,
        account: &str,
        started_by_mail: bool,
    ) -> Result<String, CmdError> {
        let chat = self.assistant_new(&format!("Open loop {loop_id}"), None);
        // The loop's agent is woken: the chat is one of its conversations, held to what that
        // agent reads and is granted (`kept/agents/applying.rs`). The Assistant's names none.
        self.agents_load();
        let agent = self.loops.items.iter().find(|l| l.id == loop_id).and_then(|l| self.agent_of_loop(l));
        let agent = agent.filter(|id| id != crate::blueprints::ASSISTANT_ID);
        let c = self.assistant_chat(&chat)?;
        c.agent = agent;
        c.loop_id = Some(loop_id.to_string());
        c.automation_origin = Some(super::AutomationOrigin::Loop);
        c.started_by_mail = started_by_mail;
        c.accounts = vec![account.to_string()];
        let sent = self.assistant_send(Some(&chat), text, context, None, None, Default::default());
        let begun = self.ai.assistant.chats.get(&chat).is_some_and(|c| !c.turns.is_empty());
        if !begun && let Err(e) = self.assistant_delete(&chat) {
            log::warn!("an open loop's empty chat couldn't be deleted: {e}");
        }
        sent.map(|_| chat)
    }

    /// How chat `id`'s run ended: `None` while it's still at work; else its error, if it
    /// stopped on one. A chat deleted meanwhile ended with none.
    pub(crate) fn assistant_run_over(&mut self, id: &str) -> Option<Result<(), String>> {
        if self.assistant_busy(id) {
            return None;
        }
        self.assistant_load();
        if !self.ai.assistant.heads.iter().any(|h| h.id == id) {
            return Some(Ok(()));
        }
        match self.assistant_chat(id) {
            Ok(c) if c.runs.iter().any(|r| r.state == RunState::Waiting) => None,
            Ok(c) => Some(c.error.clone().map_or(Ok(()), Err)),
            Err(e) => Some(Err(e.to_string())),
        }
    }

    /// Whether chat `id` was started by arriving mail (one that can't be read: taken as so, the
    /// safer).
    pub(crate) fn assistant_by_mail(&mut self, id: &str) -> bool {
        self.assistant_chat(id).map_or(true, |c| c.started_by_mail)
    }

    /// When chat `id` was begun: none for one not listed.
    pub(crate) fn assistant_begun_at(&mut self, id: &str) -> Option<i64> {
        self.assistant_load();
        self.ai.assistant.heads.iter().find(|h| h.id == id).map(|h| h.created)
    }

    /// Whether chat `id` waited for an answer when MailCraft last closed.
    pub(crate) fn assistant_cut_short(&mut self, id: &str) -> bool {
        self.assistant_chat(id).is_ok_and(|c| c.answer_due || c.error.as_deref() == Some(CUT_SHORT))
    }

    /// Chat `id` changed: kept as the jobs are next taken.
    pub(super) fn assistant_changed(&mut self, id: &str) {
        let now = self.clock.now;
        let a = &mut self.ai.assistant;
        if let Some(c) = a.chats.get_mut(id) {
            c.updated = now;
            if let Some(h) = a.heads.iter_mut().find(|h| h.id == id) {
                h.unread = true;
                h.updated = now;
                h.title.clone_from(&c.title);
                h.waits_on_you = Some(c.waits_on_person());
                h.automation_origin = origin_of(c);
                h.parent = c.helper.as_ref().map(|x| x.parent.clone());
                // One found for it from the automation it ran stays where its chat names none.
                if c.agent.is_some() {
                    h.agent.clone_from(&c.agent);
                }
                if std::mem::take(&mut h.blank) {
                    h.created = c.created;
                }
            }
        }
        a.changed.insert(id.to_string());
        a.heads_changed = true;
    }

    /// The chats changed since they were last kept, kept.
    pub(crate) fn save_chats(&mut self) {
        let a = &mut self.ai.assistant;
        if a.changed.is_empty() && !a.heads_changed {
            return;
        }
        let changed = std::mem::take(&mut a.changed);
        let heads = std::mem::take(&mut a.heads_changed);
        let Some(store) = self.store.clone() else { return };
        let key = self.chat_key_to_write();
        // On the store's thread: written whole and flushed to the disk, a long chat held the
        // window's frame at every step.
        for id in changed {
            if let Some(chat) = self.ai.assistant.chats.get(&id)
                && let Err(e) = lock::write(&store, &chat_doc(&id), chat, key.as_ref())
            {
                log::warn!("a chat with MailCraft's AI couldn't be kept: {e}");
            }
        }
        if heads && let Err(e) = lock::write(&store, HEADS_DOC, &self.ai.assistant.heads, key.as_ref()) {
            log::warn!("the list of MailCraft's AI chats couldn't be kept: {e}");
        }
    }

    /// Chat `id` gone, from this computer too; its question's answer (or its summary's) is let go
    /// as it comes.
    pub(super) fn assistant_delete(&mut self, id: &str) -> Result<(), CmdError> {
        self.assistant_load();
        if !self.ai.assistant.heads.iter().any(|h| h.id == id) {
            return Err(CmdError::Params(format!("no chat {id}")));
        }
        // Its helpers go with it: what they read is the chat's. Let go first, so none is given
        // back to it as it goes.
        self.ai.assistant.helpers.forget(id);
        for helper in self.helpers_of(id) {
            self.assistant_delete(&helper)?;
        }
        let a = &mut self.ai.assistant;
        a.heads.retain(|h| h.id != id);
        a.chats.remove(id);
        a.changed.remove(id);
        a.steps_anew(id);
        self.agent_forgets_chat(id);
        let a = &mut self.ai.assistant;
        let mut asked: Vec<u64> = a.asking.iter().filter(|(_, c)| *c == id).map(|(q, _)| *q).collect();
        // Summing up its start, too: its mail goes no further.
        asked.extend(a.summarising.iter().filter(|(_, (c, _))| c == id).map(|(q, _)| *q));
        a.summarising.retain(|_, (c, _)| c != id);
        a.heads_changed = true;
        for q in asked {
            self.assistant_let_go(q);
        }
        self.scripts_let_go(id);
        self.web_forget(id);
        self.close_browser_pane(id);
        self.disconnect_chrome(id);
        if let Some(store) = &self.store {
            // After any copy of it still to be written; and its copy set aside as damaged too
            // (never written later): it holds mail as well.
            let failed = |e: StoreError| CmdError::Failed(format!("the chat couldn't be deleted: {e}"));
            store.remove_doc_later(&chat_doc(id)).map_err(failed)?;
            store.remove_doc(&format!("{}.bad", chat_doc(id))).map_err(failed)?;
        }
        // A helper at work deleted: the call that started it fails, and its chat goes on.
        self.helper_check(id);
        Ok(())
    }

    /// The chats older than the person keeps them (AI settings), deleted, but one its
    /// model is answering: looked for once an hour at most, or at once when `now`. How many went.
    pub(crate) fn assistant_expire(&mut self, now: bool) -> usize {
        let days = self.prefs.ai.chats_days;
        let at = self.clock.now;
        if days == 0 || (!now && at.saturating_sub(self.ai.assistant.expired_at) < EXPIRE_EVERY) {
            return 0;
        }
        self.ai.assistant.expired_at = at;
        self.assistant_load();
        let before = at.saturating_sub(i64::from(days).saturating_mul(86_400));
        let a = &self.ai.assistant;
        // Not a locked one, nor one listed blank while it was: its dates are sealed in it, and
        // its key may come back. Nor a helper whose parent is kept: it goes with its parent.
        let orphan = |h: &ChatHead| h.parent.as_ref().is_none_or(|p| !a.heads.iter().any(|x| &x.id == p));
        let old: Vec<String> = a
            .heads()
            .filter(|h| !h.locked && !h.blank && h.updated < before && a.asking(&h.id).is_none() && orphan(h))
            .map(|h| h.id.clone())
            .collect();
        old.iter().filter(|id| self.assistant_delete(id).inspect_err(|e| log::warn!("an old chat couldn't be deleted: {e}")).is_ok()).count()
    }

    /// The chats holding mail of `account` deleted: the person removed it, and what its mail
    /// said goes with it.
    pub(crate) fn assistant_forget_account(&mut self, account: &str) {
        self.assistant_load();
        let ids: Vec<String> = self.ai.assistant.heads().map(|h| h.id.clone()).collect();
        for id in ids {
            let holds = self.assistant_chat(&id).is_ok_and(|c| c.accounts.iter().any(|a| a == account));
            if holds && let Err(e) = self.assistant_delete(&id) {
                log::warn!("a chat holding a removed account's mail couldn't be deleted: {e}");
            }
        }
    }

    /// Every chat deleted, and every chat file left with them: one never listed, a copy set
    /// aside as damaged, the list's own (each holds mail, or what was asked). How many listed
    /// chats went.
    pub(super) fn assistant_delete_all(&mut self) -> Result<usize, CmdError> {
        self.assistant_load();
        let ids: Vec<String> = self.ai.assistant.heads().map(|h| h.id.clone()).collect();
        for id in &ids {
            self.assistant_delete(id)?;
        }
        if let Some(store) = &self.store {
            let left = store.doc_names(CHAT_DOC).into_iter().chain(store.doc_names(&format!("{HEADS_DOC}.bad")));
            for doc in left {
                store.remove_doc_later(&doc).map_err(|e| CmdError::Failed(format!("a chat couldn't be deleted: {e}")))?;
            }
        }
        Ok(ids.len())
    }
}

/// A chat's name, from what it begins with: its first line, at most 60 characters.
fn title_of(said: &str) -> String {
    let line = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let mut title: String = line.chars().take(60).collect();
    if line.chars().count() > 60 {
        title.push('…');
    }
    if title.is_empty() { "New chat".into() } else { title }
}
