//! The review inbox's engine (design C, section 8): one list of everything MailCraft's AI
//! proposed that waits for the person, across chats, automations and open loops
//! (`review.list`), and the person's decision on any of them (`review.decide`), made chat by chat
//! as each card's own Approve and Decline make it. Only what Undo puts back may be approved
//! together with others ("bulk"): a message sent, something deleted for good, and anything Undo
//! can't put back from a run arriving mail started are approved one at a time, on their own; so
//! is a loop's message, its first (starting the loop) too, and an agent proposed to be made
//! (`changes::approved_alone`). Deciding is the person's alone
//! (`review.decide` is in `crate::agents::PERSON_ONLY`).

use serde::Serialize;
use serde_json::{Value, json};

use super::*;
use crate::{CmdResult, CommandSpec, p};

const WHERE: &str = "AI assistant";
/// The most items listed, and decided at once.
const LISTED_MOST: usize = 500;
/// Tools whose change is gone for good once made: never approved with others.
const GONE_FOR_GOOD: [&str; 1] = ["delete_items"];
/// What a proposal's chat was started by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewOrigin {
    /// The person's own chat.
    Chat,
    /// An automation, at its time, as mail arrived, or run now.
    Schedule,
    MailArrival,
    RunNow,
    /// An open loop.
    Loop,
}

/// A proposal waiting for the person, as the review inbox lists it (`review.list`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewItem {
    pub chat: String,
    /// The agent its chat is an instance of, by id, so the inbox can group and its box count.
    pub agent: String,
    pub title: String,
    pub origin: ReviewOrigin,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automation: Option<String>,
    #[serde(rename = "loop", skip_serializing_if = "Option::is_none")]
    pub loop_id: Option<String>,
    pub call: String,
    pub tool: String,
    /// Its card's line, in English.
    pub what: String,
    /// The same, for the window to say in its language.
    #[serde(skip)]
    pub line: Option<Phrase>,
    pub accounts: Vec<String>,
    /// When its chat last changed (Unix seconds).
    pub at: i64,
    /// Undo puts it back.
    pub reversible: bool,
    /// It may be approved with others.
    pub bulk: bool,
    /// Who sent the mail that started its run, when arriving mail did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_mail: Option<String>,
    /// From such a run: a message to people not on that mail.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_outsiders: Option<bool>,
    /// The rule approving it with "Always allow this" would add; none where it can't be offered
    /// (a send, a loop's message, a delete, Junk Email, rules, settings, a run mail started).
    #[serde(skip)]
    pub offer: Option<crate::allowing::Offer>,
    /// It deletes (mail to Deleted Items, a rule, a contact group, a sender's pile swept, a
    /// notification's messages) or moves to Junk Email: the window decides it on its own, never
    /// ticked with others.
    #[serde(skip)]
    pub deletes: bool,
}

/// What a proposal's chat was started by, as the list says it.
fn origin(chat: &Chat) -> ReviewOrigin {
    if chat.loop_id.is_some() {
        return ReviewOrigin::Loop;
    }
    match chat.automation_origin {
        Some(AutomationOrigin::Schedule) => ReviewOrigin::Schedule,
        Some(AutomationOrigin::MailArrival) => ReviewOrigin::MailArrival,
        Some(AutomationOrigin::RunNow) => ReviewOrigin::RunNow,
        Some(AutomationOrigin::Loop) => ReviewOrigin::Loop,
        None if chat.started_by_mail => ReviewOrigin::MailArrival,
        None => ReviewOrigin::Chat,
    }
}

impl Session {
    /// Every proposal waiting for the person, newest first, for the window's review inbox and
    /// the cards' "Always allow this": the chats that wait are read for it, never marked read.
    pub fn review_waiting(&mut self) -> Vec<ReviewItem> {
        self.review_items()
    }

    /// Every proposal waiting for the person, newest first (`review.list`): its chat and call,
    /// what it does, where it came from, and whether it may be approved with others.
    pub(crate) fn review_items(&mut self) -> Vec<ReviewItem> {
        self.assistant_load();
        let ids: Vec<String> = self.ai.assistant.heads.iter().filter(|h| !h.locked && h.waits_on_you != Some(false)).map(|h| h.id.clone()).collect();
        let mut items: Vec<ReviewItem> = Vec::new();
        for id in ids {
            let Ok(chat) = self.assistant_chat(&id).map(|c| c.clone()) else { continue };
            let at = chat.turns.last().map_or(chat.updated, |t| t.at);
            let planned = self.folders_proposed(&chat);
            for call in chat.proposals() {
                if items.len() >= LISTED_MOST {
                    break;
                }
                items.push(self.review_item(&chat, &call, &planned, at));
            }
        }
        items.sort_by_key(|i| std::cmp::Reverse(i.at));
        items
    }

    /// Proposal `call` of `chat` (the folders proposed with it `planned`), as the list has it.
    fn review_item(&mut self, chat: &Chat, call: &AiToolCall, planned: &[changes::NewFolder], at: i64) -> ReviewItem {
        let run = chat.run(&call.id);
        let (what, line) = (run.map(|r| r.what.clone()).unwrap_or_default(), run.and_then(|r| r.line.clone()));
        let change = self.change_to_make(chat, &call.name, &call.input, planned).ok();
        let deletes = GONE_FOR_GOOD.contains(&call.name.as_str())
            || match &change {
                Some(changes::Change::Delete { .. } | changes::Change::RuleDeleted(_)) => true,
                // Commands Undo puts back that delete or move to Junk Email (a notification's
                // messages only when it's asked to delete them): never covered by Always allow,
                // nor ticked with others.
                Some(changes::Change::Command { id, params, .. }) => match id.as_str() {
                    "notice.act" => params.get("action").and_then(Value::as_str) == Some("delete"),
                    other => crate::allowing::reach::ALWAYS_ASKED.contains(&other),
                },
                _ => false,
            };
        let allowable = change.map(|change| self.allowable(&change));
        let source = self.allow_sources(chat).into_iter().next();
        let offer = allowable.clone().and_then(|a| changes::offer_of(chat, &call.name, a, source).ok());
        let (reversible, accounts) = match allowable {
            Some(Ok((_, accounts))) => (true, accounts.into_iter().collect()),
            _ => (false, chat.accounts.clone()),
        };
        let alone = changes::approved_alone(&call.name);
        let gone = GONE_FOR_GOOD.contains(&call.name.as_str());
        let bulk = !alone && !gone && (reversible || !chat.started_by_mail);
        let arrival = chat.arrived.as_ref().filter(|_| chat.started_by_mail);
        ReviewItem {
            chat: chat.id.clone(),
            agent: self.agent_of_chat(&chat.id),
            title: chat.title.clone(),
            origin: origin(chat),
            automation: chat.automation.clone(),
            loop_id: chat.loop_id.clone(),
            call: call.id.clone(),
            tool: call.name.clone(),
            what,
            line,
            accounts,
            at,
            reversible,
            bulk,
            from_mail: arrival.map(|a| a.from.join(", ")),
            to_outsiders: arrival.map(|_| self.writes_to_outsiders(chat, call)),
            offer,
            deletes,
        }
    }

    /// What proposal `call` of chat `chat` does, when it's approved on its own only (not "bulk");
    /// none when it may go with others, or nothing waits for it (deciding it fails then).
    fn review_alone(&mut self, chat: &str, call: &str) -> Option<String> {
        let chat = self.assistant_chat(chat).ok()?.clone();
        let proposed = chat.proposals().into_iter().find(|c| c.id == call)?;
        let planned = self.folders_proposed(&chat);
        let item = self.review_item(&chat, &proposed, &planned, chat.updated);
        (!item.bulk).then_some(item.what)
    }

    /// `review.decide`: `items` approved (`approve`) or declined, chat by chat. Several are
    /// approved together only when each may be ("bulk"); `always` goes with one alone.
    fn review_decide(&mut self, v: &Value) -> CmdResult {
        let approve = p::bool(v, "approve").ok_or_else(|| CmdError::Params("`approve` (bool) is required".into()))?;
        let always = p::bool(v, "always").unwrap_or(false);
        let given = v.get("items").and_then(Value::as_array).filter(|l| !l.is_empty() && l.len() <= LISTED_MOST);
        let given = given.ok_or_else(|| CmdError::Params(format!("`items` is a list of 1 to {LISTED_MOST} {{\"chat\", \"call\"}}")))?;
        let mut wanted: Vec<(String, String)> = Vec::new();
        for item in given {
            let (Some(chat), Some(call)) = (item.get("chat").and_then(Value::as_str), item.get("call").and_then(Value::as_str)) else {
                return Err(CmdError::Params("each item is {\"chat\": string, \"call\": string}".into()));
            };
            if !wanted.iter().any(|(c, k)| c == chat && k == call) {
                wanted.push((chat.to_string(), call.to_string()));
            }
        }
        if always && wanted.len() != 1 {
            return Err(CmdError::Params("`always` goes with approving one item".into()));
        }
        // Each checked itself, not looked up in what `review.list` gives: that stops at
        // LISTED_MOST, and one past it would go with the others unchecked.
        if approve && wanted.len() > 1 {
            for (c, k) in &wanted {
                if let Some(what) = self.review_alone(c, k) {
                    return Err(CmdError::Disabled(format!("“{what}” is approved on its own, not with others: nothing was decided")));
                }
            }
        }
        let mut decided = 0usize;
        let mut failed = Vec::new();
        // Chat by chat, in the order given: each goes on once nothing of it waits.
        let mut chats: Vec<&str> = Vec::new();
        for (c, _) in &wanted {
            if !chats.contains(&c.as_str()) {
                chats.push(c);
            }
        }
        for chat in chats {
            for (_, call) in wanted.iter().filter(|(c, _)| c == chat) {
                match self.assistant_decide(chat, Some(call), approve, always) {
                    Ok(n) => decided = decided.saturating_add(n),
                    Err(e) => failed.push(json!({"chat": chat, "call": call, "why": e.to_string()})),
                }
            }
        }
        Ok(json!({"decided": decided, "failed": failed}))
    }
}

/// The review inbox's commands.
pub(in crate::session::ai::assistant) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("review.list", "What MailCraft's AI proposed that waits for you", WHERE, |s, _| Ok(json!({"items": s.review_items()})))
            .params(r#"{} (newest first: [{"chat", "title", "origin": "chat"|"schedule"|"mailArrival"|"runNow"|"loop", "automation"?, "loop"?, "call", "tool", "what", "accounts", "at", "reversible": Undo puts it back, "bulk": may be approved with others, "fromMail"?: who sent the mail that started it, "toOutsiders"?: a message to people not on that mail}])"#)
            .reads(),
        CommandSpec::new("review.decide", "Approve or decline what MailCraft's AI proposed", WHERE, |s, v| s.review_decide(v)).params(
            r#"{"items": [{"chat": string, "call": string}], "approve": bool, "always"?: bool (one item, approved: that kind of change is made without asking from now on)} (several are approved together only when each is "bulk"; gives {"decided", "failed": [{"chat", "call", "why"}]}; the person's alone)"#,
        ),
    ]
}
