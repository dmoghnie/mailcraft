//! The review inbox's engine (design C, section 8): one list of everything MailCraft's AI
//! proposed that waits for the person, across chats, automations and open loops
//! (`review.list`), and the person's decision on any of them (`review.decide`), made chat by chat
//! as each card's own Approve and Decline make it. Which may be decided together with others
//! ("bulk"), and why each of the rest goes on its own, is worked out once, in `together.rs`:
//! a message sent, a delete, new standing permission and anything Undo can't put back from a run
//! arriving mail started are decided one at a time. Deciding is the person's alone
//! (`review.decide` is in `crate::agents::PERSON_ONLY`).

use serde::Serialize;
use serde_json::{Value, json};

use super::together::{DecidedAlone, DecidedTogether};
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
    /// notification's messages) or moves to Junk Email: decided on its own, never with others.
    #[serde(skip)]
    pub deletes: bool,
    /// Why it's approved on its own, never with others (`together.rs`); none: it may go with
    /// others (`bulk`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alone: Option<DecidedAlone>,
    /// It may be declined with others: what `bulk` may, and a loop's message or a proposed loop.
    pub decline_bulk: bool,
    /// Why it's asked rather than made under an Always allow rule (fork issue 188); none: a
    /// rule covers it as things are now.
    #[serde(skip)]
    pub asked: Option<crate::allowing::Why>,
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
        self.review_items(None)
    }

    /// Every proposal waiting for the person, chat `scope`'s alone when given, newest first
    /// (`review.list`): its chat and call, what it does, where it came from, and whether it may
    /// be decided with others.
    pub(crate) fn review_items(&mut self, scope: Option<&str>) -> Vec<ReviewItem> {
        self.assistant_load();
        let waits = |h: &&ChatHead| !h.locked && h.waits_on_you != Some(false) && scope.is_none_or(|id| id == h.id);
        let ids: Vec<String> = self.ai.assistant.heads.iter().filter(waits).map(|h| h.id.clone()).collect();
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
    pub(in crate::session::ai::assistant) fn review_item(
        &mut self,
        chat: &Chat,
        call: &AiToolCall,
        planned: &[changes::NewFolder],
        at: i64,
    ) -> ReviewItem {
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
        let allowable = change.as_ref().map(|change| self.allowable(change));
        let source = self.allow_sources(chat).into_iter().next();
        // An MCP server's tool offers a rule of its own kind: that tool, as it stands.
        let offer = if call.name == script::CALL_MCP_TOOL {
            self.mcp_always_offer(chat, call).ok()
        } else {
            allowable.clone().and_then(|a| changes::offer_of(chat, &call.name, a, source).ok())
        };
        let (reversible, accounts) = match allowable {
            Some(Ok((_, accounts))) => (true, accounts.into_iter().collect()),
            _ => (false, chat.accounts.clone()),
        };
        let alone = self.taken_alone(chat, call, change.as_ref(), deletes, reversible);
        let asked = self.asked_why(chat, call, change.as_ref());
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
            bulk: alone.is_none(),
            from_mail: arrival.map(|a| a.from.join(", ")),
            to_outsiders: arrival.map(|_| self.writes_to_outsiders(chat, call)),
            offer,
            deletes,
            alone,
            decline_bulk: alone.is_none_or(DecidedAlone::declined_with_others),
            asked,
        }
    }

    /// `review.decide`: `items` approved (`approve`) or declined. One is decided as on its
    /// card, whatever it is; several are a set decided together (`together.rs`): each checked as
    /// it stands now, and what no longer waits, or may no longer go with others, skipped and
    /// said. `always` goes with one alone.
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
        if let [(chat, call)] = wanted.as_slice() {
            let mut out = DecidedTogether::default();
            match self.assistant_decide(chat, Some(call), approve, always) {
                Ok(_) => self.decided_noted(chat, std::slice::from_ref(call), &mut out),
                Err(e) => out.failed.push((chat.clone(), call.clone(), e.to_string())),
            }
            out.pending = self.ai.assistant.chat(chat).map_or(0, |c| c.proposals().len());
            return Ok(out.json());
        }
        Ok(self.decide_together(&wanted, approve).json())
    }
}

/// The review inbox's commands.
pub(in crate::session::ai::assistant) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("review.list", "What MailCraft's AI proposed that waits for you", WHERE, |s, v| Ok(json!({"items": s.review_items(p::str(v, "chat"))})))
            .params(r#"{"chat"?: string (one chat's alone)} (newest first: [{"chat", "title", "origin": "chat"|"schedule"|"mailArrival"|"runNow"|"loop", "automation"?, "loop"?, "call", "tool", "what", "accounts", "at", "reversible": Undo puts it back, "bulk": may be approved with others, "alone"?: why not: "loopSend"|"loopStart"|"newAgent"|"deletes"|"site"|"form"|"folder"|"filedAgain"|"mailStarted", "declineBulk": may be declined with others (what's "bulk", and a loop's message, a proposed loop or a proposed agent), "fromMail"?: who sent the mail that started it, "toOutsiders"?: a message to people not on that mail}])"#)
            .reads(),
        // The window's: which decision is selected is its own to keep.
        CommandSpec::new("review.next", "Next decision", WHERE, |s, v| {
            let back = p::bool(v, "back").unwrap_or(false);
            s.ai.review_step = Some(back);
            Ok(json!({"back": back}))
        })
        .key("Mod+Shift+D")
        .params(r#"{"back"?: bool (the one before)} (the window selects the next decision waiting for you, round to the first, and its row takes the keyboard)"#),
        CommandSpec::new("review.decide", "Approve or decline what MailCraft's AI proposed", WHERE, |s, v| s.review_decide(v)).params(
            r#"{"items": [{"chat": string, "call": string}], "approve": bool, "always"?: bool (one item, approved: that kind of change is made without asking from now on)} (one item is decided whatever it is; several are decided together only where each may be as it stands now, "bulk" to approve and "declineBulk" to decline: one that isn't, or no longer waits, is skipped and said; gives {"decided", "applied": [{"chat", "call"}], "skipped": [{"chat", "call", "code", "why"}], "failed": [{"chat", "call", "why"}], "pending": how many still wait in those chats}; the person's alone)"#,
        ),
    ]
}
