//! What a chat is about, and the chat fitted into what its model can take in.
//!
//! The person points at messages, a part of one they selected, or a folder: each is written into
//! the turn as it's sent, once (sent again unchanged later, a server's cache of what it read
//! keeps working). A chat that fills a set share of the room its model's context leaves it is
//! compacted (`context/compaction.rs`): it loses, first, what tools read early on (what they
//! found still named), then its oldest turns, what those held said in a ledger (`ledger.rs`),
//! and keeps them out until it fills that share again. How many tokens it is is estimated, and
//! corrected by what the model's server counted of the chat's last question when the estimate
//! was low.

use std::fmt;

use mailcraft_model::{AiChat, AiTool, AiToolResult, AiTurn, MessageKey};

use super::exchange::cut_keeping_note;
use super::ledger::found_names;
use super::links::message_name;
use super::*;
use crate::{CmdError, Session};

mod compaction;
mod summary;
use compaction::Shares;
pub use compaction::{COMPACT_AT_FIRST, COMPACT_AT_LEAST, COMPACT_AT_MOST, COMPACT_FALL, LeftOut};
pub use summary::ChatSummary;

/// The most items pointed at in a turn.
pub const ITEMS_MOST: usize = 20;
/// The most of a message's text written in for it, in characters.
pub(in crate::session::ai) const MESSAGE_CHARS: usize = 12_000;
/// The most of a selected part written in, in characters.
const QUOTE_CHARS: usize = 8000;
/// What a model takes in when its profile doesn't say, in tokens (Ollama's own, for one).
pub const CONTEXT_AT_FIRST: u32 = 32_768;
/// The most a model is given when the person sets nothing and its server names no setting of
/// its own, in tokens: what it was made for may be far more than the memory holds.
pub const CONTEXT_AUTO_MOST: u32 = 131_072;
/// Room kept for the tools' descriptions and what a server adds, in tokens.
const ROOM_KEPT: usize = 1024;
/// What a read's result early in a chat becomes when there's no room for it (and it found
/// nothing to name).
const LEFT_OUT: &str = "[Left out for room: call the tool again if it's needed.]";
/// What a server adds around each message, call and result (its role, a tool's name and id),
/// in tokens.
const PART_TOKENS: usize = 8;
/// The most the estimate is raised by the server's count, in thousandths: three times.
const SCALE_MOST: usize = 3000;
/// The least a tool's result is cut to for room, in tokens: shorter, it would say too little.
const RESULT_LEAST: usize = 200;

/// Something the person points at.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ContextItem {
    /// A message, whole.
    Message { id: String },
    /// Part of a message, as the person selected it.
    Quote { id: String, text: String },
    /// A folder.
    Folder { account: String, folder: String },
}

impl fmt::Debug for ContextItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContextItem::Message { id } => write!(f, "Message({id})"),
            ContextItem::Quote { id, text } => write!(f, "Quote({id}, <{} bytes>)", text.len()),
            ContextItem::Folder { .. } => write!(f, "Folder"),
        }
    }
}

impl ContextItem {
    /// The account whose mail it is.
    pub(super) fn account(&self) -> Option<String> {
        match self {
            ContextItem::Message { id } | ContextItem::Quote { id, .. } => MessageKey::from_id(id).map(|k| k.account),
            ContextItem::Folder { account, .. } => Some(account.clone()),
        }
    }
}

impl Session {
    /// What `items` say, written for the model, each message fenced off with `fence`'s marks;
    /// the accounts whose mail they are. Each is checked: there, and its account's mail allowed
    /// to go to `profile`.
    pub(super) fn context_text(&mut self, items: &[ContextItem], profile: &AiProfile, fence: &str) -> Result<(String, Vec<String>), CmdError> {
        if items.len() > ITEMS_MOST {
            return Err(CmdError::Params(format!("at most {ITEMS_MOST} things can be pointed at")));
        }
        let mut parts = Vec::new();
        let mut accounts: Vec<String> = Vec::new();
        for item in items {
            let account = item.account().ok_or_else(|| CmdError::Params("not a message".into()))?;
            if !self.prefs.ai.allows(profile, Some(&account)) {
                return Err(CmdError::Disabled(format!(
                    "this account's mail doesn't go to {}: choose which models may see its mail in AI settings › Accounts",
                    profile.name
                )));
            }
            let part = self.context_part(item)?;
            // A message, or part of one, is fenced off as data; a folder's name and counts aren't mail.
            parts.push(if matches!(item, ContextItem::Folder { .. }) { part } else { super::looking::fence::fenced(fence, &part) });
            if !accounts.contains(&account) {
                accounts.push(account);
            }
        }
        if parts.is_empty() {
            return Ok((String::new(), accounts));
        }
        Ok((format!("The person points at:\n\n{}", parts.join("\n\n")), accounts))
    }

    /// `text`, what `items` say for `chat`'s model `profile`, with what memory keeps of the
    /// people they're about after it: the facts the model may be given that the chat wasn't
    /// given before (`memory/people.rs`). The chat holds the mail those facts came from.
    pub(super) fn people_noted(&mut self, chat: &mut Chat, items: &[ContextItem], profile: &AiProfile, text: String) -> String {
        // Nothing remembered goes into a chat the person left memory out of.
        if text.is_empty() || chat.memory_out {
            return text;
        }
        let people = self.people_about(items);
        let turns = &chat.turns;
        let (said, sources) = self.memory_people(&chat.id, profile, &people, |id| turns.iter().any(|t| t.context_text.contains(id)));
        for source in &sources {
            chat.holds(source);
        }
        if said.is_empty() { text } else { format!("{text}\n\n{said}") }
    }

    /// The people the messages `items` point at are about: who sent each, then who each went
    /// to, lower case, once each, at most [`PEOPLE_MOST`](crate::session::ai::memory::PEOPLE_MOST).
    fn people_about(&mut self, items: &[ContextItem]) -> Vec<String> {
        let keys: Vec<MessageKey> = items
            .iter()
            .filter_map(|c| match c {
                ContextItem::Message { id } | ContextItem::Quote { id, .. } => MessageKey::from_id(id),
                ContextItem::Folder { .. } => None,
            })
            .collect();
        let messages: Vec<SharedSummary> = keys.iter().filter_map(|k| self.shared_of(k)).collect();
        let senders = messages.iter().map(|m| &m.from);
        let others = messages.iter().flat_map(|m| m.to.iter().chain(&m.cc));
        let mut people: Vec<String> = Vec::new();
        for a in senders.chain(others) {
            let a = a.email.trim().to_lowercase();
            if people.len() >= crate::session::ai::memory::PEOPLE_MOST {
                break;
            }
            if a.contains('@') && !people.contains(&a) {
                people.push(a);
            }
        }
        people
    }

    fn context_part(&mut self, item: &ContextItem) -> Result<String, CmdError> {
        match item {
            ContextItem::Message { id } => {
                let key = MessageKey::from_id(id).ok_or_else(|| CmdError::Params("not a message".into()))?;
                let m = self.shared_of(&key).ok_or_else(|| CmdError::Params("that message isn't there any more".into()))?;
                let text = match self.message_text(&key) {
                    Some(t) => cut(&t, MESSAGE_CHARS),
                    None => "(Its text isn't downloaded yet: read_message gets it.)".into(),
                };
                Ok(format!("<message id=\"{}\">\n{}\n\n{text}\n</message>", message_name(id), self.message_head(&m)))
            }
            ContextItem::Quote { id, text } => {
                let key = MessageKey::from_id(id).ok_or_else(|| CmdError::Params("not a message".into()))?;
                let m = self.shared_of(&key).ok_or_else(|| CmdError::Params("that message isn't there any more".into()))?;
                Ok(format!("<selected part of=\"{}\">\n{}\n\n{}\n</selected>", message_name(id), self.message_head(&m), cut(text, QUOTE_CHARS)))
            }
            ContextItem::Folder { account, folder } => {
                let f = self.folder(account, folder).ok_or_else(|| CmdError::Params(format!("no folder `{folder}`")))?;
                Ok(format!(
                    "<folder account=\"{account}\" path=\"{}\">{}: {} messages, {} unread</folder>",
                    f.path,
                    f.display_name(),
                    f.total,
                    f.unread
                ))
            }
        }
    }

    /// Chat `chat` as `profile` is asked it: its turns as sent, fitted into the profile's
    /// context. What its last compaction left out stays out while the chat stays under the
    /// share it's compacted at ([`AiProfile::compacts_at`]), so the start sent stays the same;
    /// past that share it's compacted again (`compaction.rs`), and one that fits again is sent
    /// whole. What tools gave since is cut only when even that doesn't fit.
    pub(super) fn fitted(&self, chat: &Chat, profile: &AiProfile, system: String, tools: Vec<mailcraft_model::AiTool>) -> Result<Fitted, CmdError> {
        let context = usize::try_from(profile.takes_in()).unwrap_or(usize::MAX);
        let answer = usize::try_from(profile.max_tokens.max(1)).unwrap_or(usize::MAX);
        let scale = scale(chat);
        let est = |n: usize| n.saturating_mul(scale) / 1000;
        let fixed = est(tools_tokens(&tools).saturating_add(tokens(system.len())));
        let room = context.saturating_sub(answer).saturating_sub(ROOM_KEPT).saturating_sub(fixed);
        let shares = Shares::of(room, profile.compacts_at());
        let when = |at| mailcraft_model::dates::full_time(at, &self.clock);
        let sent: Vec<AiTurn> = chat.turns.iter().map(|t| t.sent(&when)).collect();
        let size = |turns: &[AiTurn], ledger: &str| {
            let told = if ledger.is_empty() { 0 } else { tokens(ledger.len().saturating_add(2)) };
            est(turns.iter().map(turn_tokens).fold(told, usize::saturating_add))
        };
        // Whole, when it fits below what a compaction brings it to (more room, an edit).
        let kept =
            chat.compacted.get(&profile.id).filter(|_| size(&sent, "") > shares.to).map_or_else(LeftOut::default, |l| compaction::clamped(&sent, *l));
        let (mut turns, mut told) = compaction::apply(chat, &sent, kept);
        let mut left = kept;
        if size(&turns, &told) > shares.at {
            left = compaction::compact(chat, &sent, shares.to, &est);
            (turns, told) = compaction::apply(chat, &sent, left);
        }
        // What the tools gave since (several messages read at once) is cut, each to a share of
        // the room the rest leaves, rather than the chat stopping.
        let mut cut = false;
        if size(&turns, &told) > room {
            let rest = room.saturating_sub(size(&[], &told));
            turns = shortened(turns, rest.saturating_mul(1000) / scale);
            cut = true;
        }
        // A model's thinking is bound to the start it was sent when it thought (Claude's newer
        // models refuse it, a 400 every step, sent after that start changed): a start compacted
        // otherwise than the last question's, or cut, goes without it ([`forget_thoughts`]).
        let before = chat.compacted.get(&profile.id).map_or_else(LeftOut::default, |l| compaction::clamped(&sent, *l));
        if cut || left != before {
            forget_thoughts(turns.iter_mut());
        }
        if size(&turns, &told) > room {
            return Err(CmdError::Failed(format!(
                "this is more than {} takes in at once ({context} tokens): point at less, or set its context higher in AI settings",
                profile.name
            )));
        }
        let system = if told.is_empty() { system } else { format!("{system}\n\n{told}") };
        let request = AiChat { system, turns, max_tokens: profile.max_tokens.max(1), tools, ..AiChat::default() };
        Ok(Fitted { request, left: (left != LeftOut::default()).then_some(left) })
    }
}

/// The model's thinking taken off `turns`: once what came before it is sent otherwise (a
/// compaction left out other turns or noted other results, a ledger changed the instructions),
/// its server can't take it back. The thinking shown in the chat is kept apart and stays.
pub(super) fn forget_thoughts<'a>(turns: impl Iterator<Item = &'a mut AiTurn>) {
    for t in turns {
        t.thoughts.clear();
    }
}

/// A chat fitted for its model: the request, and what its compaction left out, to keep with it.
pub(crate) struct Fitted {
    pub(crate) request: AiChat,
    pub(crate) left: Option<LeftOut>,
}

/// `turns` with what the tools gave cut, each to an even share of the room the rest leaves
/// (unless that's less than [`RESULT_LEAST`]: they stay as they are).
fn shortened(turns: Vec<AiTurn>, room: usize) -> Vec<AiTurn> {
    let results: usize = turns.iter().map(|t| t.results.len()).sum();
    let given = |t: &AiTurn| t.results.iter().map(|r| r.content.len()).sum::<usize>();
    let rest: usize = turns.iter().map(|t| turn_tokens(t).saturating_sub(given(t) / 3)).sum();
    let share = room.saturating_sub(rest).checked_div(results).unwrap_or(0);
    if share < RESULT_LEAST {
        return turns;
    }
    // A character is a token at most (three bytes), a few take four; the note a cut adds is room
    // too.
    let chars = share.saturating_sub(24).saturating_mul(3) / 4;
    turns
        .into_iter()
        // A note on the reply's limits after what a tool gave stays (`exchange/limits.rs`).
        .map(|t| AiTurn { results: t.results.into_iter().map(|r| AiToolResult { content: cut_keeping_note(&r.content, chars), ..r }).collect(), ..t })
        .collect()
}

/// What a result of `chat`'s says when it's left out for room: what its read found, by name (the
/// model can still link it, and needn't look again); none for a change's, whose outcome stays.
fn left_out(chat: &Chat, r: &AiToolResult) -> Option<String> {
    let run = chat.run(&r.id);
    if run.is_some_and(|run| run.state != RunState::Ran) {
        return None;
    }
    let names = run.map(found_names).unwrap_or_default();
    Some(if names.is_empty() { LEFT_OUT.into() } else { format!("[Left out for room: it found {names}. Call the tool again for the rest.]") })
}

/// About how many tokens a turn is: its text, calls and results, and what a server adds around
/// each.
fn turn_tokens(t: &AiTurn) -> usize {
    let parts = t.calls.len().saturating_add(t.results.len()).saturating_add(1);
    tokens(t.size()).saturating_add(parts.saturating_mul(PART_TOKENS))
}

/// About how many tokens the tools' descriptions are.
fn tools_tokens(tools: &[AiTool]) -> usize {
    tools
        .iter()
        .map(|t| tokens(t.name.len().saturating_add(t.description.len()).saturating_add(t.schema.to_string().len())))
        .fold(0, usize::saturating_add)
}

/// About how many tokens `chat` is, as it's sent: what its server's count is set beside.
pub(super) fn estimate(chat: &AiChat) -> u64 {
    let turns = chat.turns.iter().map(turn_tokens).fold(0, usize::saturating_add);
    let all = tokens(chat.system.len()).saturating_add(tools_tokens(&chat.tools)).saturating_add(turns);
    u64::try_from(all).unwrap_or(u64::MAX)
}

/// How much more of `chat` its model reads than estimated, in thousandths: what its server
/// counted of the last question, against the estimate of it. Never less than the estimate (a
/// server that reuses what it read before, as Ollama does, counts only what's new), at most
/// [`SCALE_MOST`].
fn scale(chat: &Chat) -> usize {
    let Some(c) = chat.counted.filter(|c| c.estimated > 0) else { return 1000 };
    usize::try_from(c.read.saturating_mul(1000) / c.estimated).unwrap_or(usize::MAX).clamp(1000, SCALE_MOST)
}

/// About how many tokens `bytes` of text are: a token for every three bytes (a little more than
/// English takes, and about what other languages do).
pub(super) fn tokens(bytes: usize) -> usize {
    bytes / 3 + 1
}

/// `text` cut at `chars` characters, saying so.
pub(in crate::session::ai) fn cut(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((at, _)) => format!("{}\n[… cut here: {} more characters]", text.get(..at).unwrap_or(text), text.chars().count().saturating_sub(chars)),
        None => text.to_string(),
    }
}
