//! The person approves a loop's proposed message, with what more the loop may send in that
//! conversation (owner decision 1), read receipts only if they ask (decision 8); or declines it.
//! Only the person: an agent can't approve its own messages.

use serde_json::{Value, json};

use super::sending::{DANA, asker, says, studio};
use super::*;
use crate::tests::{NOW, file_in};
use crate::{ChatTurn, CmdError, RunState, Session, ToolRun};
use mailcraft_model::{AiRole, AiToolCall, AiTurn, EmailAddress, MessageKey, Summary};

/// A session whose account's mail may go to a model on this computer, and a first message for
/// Dana proposed in loop 1 (no conversation yet, nothing approved): the session, the account,
/// the loop.
pub(super) fn proposed(name: &str) -> (Session, String, LoopItem) {
    let (mut s, account) = studio(name);
    s.run("ai.allow", &json!({"account": account, "reach": "local"})).unwrap();
    let profile = json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"});
    s.run("ai.saveProfile", &profile).unwrap();
    let new = LoopItem::new("l0000000001".into(), "Get the contract signed", &account, super::sending::SAM, CreatedBy::Chat { id: "c1".into() }, NOW);
    s.loop_add(new.clone()).unwrap();
    let input = json!({"loop": new.id, "body": "Could you sign the contract this week?", "to": [DANA], "subject": "Contract"});
    let out = LoopOutgoing { to: vec![DANA.into()], subject: Some("Contract".into()), ..says(&new, "Could you sign the contract this week?") };
    assert_eq!(s.loop_send(&out, &asker()).unwrap(), LoopSent::Asked(Why::NoApproval), "a first message is always asked");
    proposed_in(&mut s, &account, input);
    s.take_jobs();
    (s, account, new)
}

/// A chat (`c1`) whose model proposed `input` as `send_in_loop`'s call `k1`, kept as the
/// assistant's.
fn proposed_in(s: &mut Session, account: &str, input: Value) {
    let turn = |turn: AiTurn| ChatTurn {
        turn,
        thinking: String::new(),
        context: Vec::new(),
        context_text: String::new(),
        cut: false,
        stopped: false,
        at: NOW,
        sources: Vec::new(),
        agent_changed: None,
        memory: Vec::new(),
    };
    let call = AiToolCall { id: "k1".into(), name: SEND_IN_LOOP.into(), input };
    let asked = AiTurn { role: AiRole::User, ..AiTurn::assistant("Ask Dana to sign") };
    let answered = AiTurn { calls: vec![call], ..AiTurn::assistant("") };
    let run = ToolRun {
        script_owner: None,
        script_base: None,
        call: "k1".into(),
        tool: SEND_IN_LOOP.into(),
        state: RunState::Proposed,
        what: String::new(),
        line: None,
        messages: Vec::new(),
        found: Vec::new(),
        result: String::new(),
        part_of: None,
        input: Value::Null,
        by_always: false,
        undone: false,
        next_model: None,
    };
    let chat = crate::Chat {
        id: "c1".into(),
        turns: vec![turn(asked), turn(answered)],
        runs: vec![run],
        accounts: vec![account.to_string()],
        ..crate::Chat::default()
    };
    s.chat_put_for_tests(chat);
}

/// The proposal's card state, as the chat shows it.
fn card(s: &mut Session) -> Value {
    s.run("assistant.chat", &json!({"chat": "c1"})).unwrap()["chat"]["runs"][0]["state"].clone()
}

/// The source of the newest message held in `account`'s Outbox.
fn newest_held(s: &Session, account: &str) -> String {
    let store = s.store.as_ref().unwrap();
    let id = store.outbox(account).iter().map(|i| i.id).max().unwrap();
    String::from_utf8_lossy(&store.outbox_raw(account, id).unwrap()).into_owned()
}

/// Approved with two follow-ups and read receipts: the first message is held (using none of
/// them), and once it has gone the agent's follow-up goes without asking, in that conversation,
/// asking for a read receipt.
#[test]
fn an_approved_first_message_lets_its_follow_ups_go() {
    let (mut s, account, l) = proposed("loops-approve");
    let got = s.run("loop.approve", &json!({"loop": l.id, "followUps": 2, "days": 10, "receipts": true})).unwrap();
    assert_eq!(got["loop"]["state"], "sending", "{got}");
    assert_eq!(card(&mut s), "done");
    let item = s.loop_item(&l.id).unwrap();
    let first = item.sends.last().cloned().unwrap();
    assert!(!first.counted, "the person approved it: no follow-up used");
    let a = item.approval.clone().unwrap();
    assert_eq!((a.sends_left, a.receipts, a.expires_at), (2, true, NOW + 10 * DAY));
    assert_eq!(a.recipients.iter().map(String::as_str).collect::<Vec<_>>(), [DANA]);
    assert!(a.holds(&first.message_id), "its own message begins the conversation");
    let raw = newest_held(&s, &account);
    assert!(raw.contains("Disposition-Notification-To") && raw.contains("Subject: Contract"), "{raw}");
    // It went (as the network layer sends it, and says so).
    s.set_clock(NOW + 6 * 60, 0);
    s.tick();
    s.store.as_ref().unwrap().outbox_remove(&account, first.outbox.unwrap()).unwrap();
    s.loop_step(&l.id, Trigger::Sent).unwrap();
    let sent = s.loop_send(&says(&l, "Any news on the contract?"), &asker()).unwrap();
    assert!(matches!(sent, LoopSent::Held { .. }), "{sent:?}");
    let item = s.loop_item(&l.id).unwrap();
    assert_eq!(item.approval.map(|a| a.sends_left), Some(1));
    let raw = newest_held(&s, &account);
    assert!(raw.contains(&format!("In-Reply-To: <{}>", first.message_id)) && raw.contains("Disposition-Notification-To"), "{raw}");
}

/// Declined, the loop drafts again and the card says so; on the assistant's own card too. Each
/// refuses a loop that waits for nothing.
#[test]
fn a_declined_message_has_the_loop_draft_again() {
    let (mut s, account, l) = proposed("loops-decline");
    let got = s.run("loop.decline", &json!({"loop": l.id})).unwrap();
    assert_eq!(got["loop"]["state"], "drafting", "{got}");
    assert_eq!(card(&mut s), "declined");
    assert!(s.store.as_ref().unwrap().outbox(&account).is_empty());
    let item = s.loop_item(&l.id).unwrap();
    assert_eq!(item.timeline.last().map(|e| e.kind), Some(EventKind::Declined));
    for id in ["loop.approve", "loop.decline"] {
        assert!(matches!(s.run(id, &json!({"loop": l.id})), Err(CmdError::Disabled(_))), "{id}");
    }
    // Declined on the chat's card.
    let (mut s, _, l) = proposed("loops-decline-card");
    s.run("assistant.decide", &json!({"chat": "c1", "call": "k1", "approve": false})).unwrap();
    assert_eq!(s.loop_item(&l.id).unwrap().state, LoopState::Drafting);
}

/// Approved on the chat's card alone, that message goes, and nothing more is approved.
#[test]
fn approved_on_the_card_only_that_message_goes() {
    let (mut s, account, l) = proposed("loops-approve-card");
    s.run("assistant.decide", &json!({"chat": "c1", "call": "k1", "approve": true})).unwrap();
    let item = s.loop_item(&l.id).unwrap();
    assert!(matches!(item.state, LoopState::Sending { .. }), "{:?}", item.state);
    assert!(item.approval.is_none());
    assert_eq!(s.store.as_ref().unwrap().outbox(&account).len(), 1);
}

/// An outside agent can't approve a loop's message through the command for every proposal
/// (`assistant.decide`, which agents may be let run without asking): that's `loop.approve`'s,
/// the person's. It may decline it, or approve all (which leaves it out); a chat not read yet
/// can't be told, so it's refused till it is.
#[test]
fn an_outside_agent_doesnt_approve_a_loops_message_with_assistant_decide() {
    let (mut s, _, _) = proposed("loops-agent-decide");
    s.prefs.agents = true;
    s.prefs.agents_run = true;
    let decide = |call: Option<&str>, approve: bool| {
        let mut v = json!({"chat": "c1", "approve": approve});
        if let Some(k) = call {
            v["call"] = json!(k);
        }
        v
    };
    let refused = s.agent_may_run("assistant.decide", &decide(Some("k1"), true)).unwrap_err();
    assert!(refused.contains("Only the person"), "{refused}");
    assert!(s.agent_may_run("assistant.decide", &decide(Some("k1"), false)).is_ok());
    assert!(s.agent_may_run("assistant.decide", &decide(None, true)).is_ok());
    let unread = json!({"chat": "c99", "call": "k1", "approve": true});
    assert!(s.agent_may_run("assistant.decide", &unread).unwrap_err().contains("isn't read yet"));
}

/// `loop.approveStart` approves a proposed loop alone: named another proposal (a loop's message
/// here), it approves nothing, with its terms or without.
#[test]
fn approving_a_proposed_loop_approves_nothing_else() {
    let (mut s, account, l) = proposed("loops-approve-start-other");
    for v in [json!({"chat": "c1", "call": "k1"}), json!({"chat": "c1", "call": "k1", "followUps": 2})] {
        assert!(matches!(s.run("loop.approveStart", &v), Err(CmdError::Disabled(_))), "{v}");
    }
    assert_eq!(card(&mut s), json!("proposed"));
    assert!(matches!(s.loop_item(&l.id).unwrap().state, LoopState::AwaitingApproval { .. }));
    assert!(s.store.as_ref().unwrap().outbox(&account).is_empty(), "nothing went");
}

/// Only the person approves, declines, reopens and sets how the agent sends; the settings keep
/// to their ranges.
#[test]
fn only_the_person_approves_and_sets_how_the_agent_sends() {
    let (mut s, _, l) = proposed("loops-person-only");
    for id in ["loop.approve", "loop.decline", "loop.reopen", "loop.resume", "options.agentSendHold", "options.agentSendingPaused"] {
        assert!(s.agent_command(id).is_err(), "{id}");
    }
    for bad in [json!({"loop": l.id, "followUps": 11}), json!({"loop": l.id, "days": 0}), json!({"loop": l.id, "days": "soon"})] {
        assert!(matches!(s.run("loop.approve", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    assert_eq!(s.loop_item(&l.id).unwrap().approval, None, "nothing approved");
    assert_eq!(s.run("options.agentSendHold", &json!({})).unwrap()["minutes"], 5);
    assert_eq!(s.run("options.agentSendHold", &json!({"minutes": 60})).unwrap()["minutes"], 60);
    for bad in [0, 61] {
        assert!(matches!(s.run("options.agentSendHold", &json!({"minutes": bad})), Err(CmdError::Params(_))), "{bad}");
    }
    assert_eq!(s.prefs.ai.agent_send_hold(), 3_600);
    assert_eq!(s.run("options.agentSendingPaused", &json!({})).unwrap()["paused"], true);
    assert_eq!(s.run("options.agentSendingPaused", &json!({"on": false})).unwrap()["paused"], false);
}

/// A message the person approved on its card alone, in another conversation, doesn't bring that
/// conversation under the loop's approval: the agent's follow-up to it is asked again.
#[test]
fn a_message_approved_alone_elsewhere_doesnt_widen_the_approval() {
    let (mut s, account) = studio("loops-approve-elsewhere");
    s.run("ai.allow", &json!({"account": account, "reach": "local"})).unwrap();
    let profile = json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"});
    s.run("ai.saveProfile", &profile).unwrap();
    let lunch = Summary {
        key: MessageKey { account: account.clone(), folder: "INBOX".into(), validity: 1, uid: 2 },
        message_id: "m9@client.example".into(),
        subject: "Lunch".into(),
        from: EmailAddress { name: String::new(), email: DANA.into() },
        date: NOW - 60,
        ..Summary::default()
    };
    let lunch = file_in(&mut s, lunch, None).to_id();
    let l = super::sending::dana_loop(1, &account, true);
    s.loop_add(l.clone()).unwrap();
    let out = LoopOutgoing { reply_to: Some(lunch.clone()), ..says(&l, "Thursday suits me") };
    assert_eq!(s.loop_send(&out, &asker()).unwrap(), LoopSent::Asked(Why::OtherThread));
    proposed_in(&mut s, &account, json!({"loop": l.id, "body": "Thursday suits me", "reply_to": lunch}));
    s.run("assistant.decide", &json!({"chat": "c1", "call": "k1", "approve": true})).unwrap();
    let item = s.loop_item(&l.id).unwrap();
    let sent = item.sends.last().cloned().unwrap();
    assert!(!item.approval.clone().unwrap().holds(&sent.message_id), "approved alone, outside the approval");
    // It went, and is listed in Sent: the agent follows it up.
    s.set_clock(NOW + 6 * 60, 0);
    s.tick();
    s.store.as_ref().unwrap().outbox_remove(&account, sent.outbox.unwrap()).unwrap();
    s.loop_step(&l.id, Trigger::Sent).unwrap();
    let mine = Summary {
        key: MessageKey { account: account.clone(), folder: "Sent".into(), validity: 1, uid: 1 },
        message_id: sent.message_id.clone(),
        subject: "Re: Lunch".into(),
        from: EmailAddress { name: String::new(), email: super::sending::SAM.into() },
        to: vec![EmailAddress { name: String::new(), email: DANA.into() }],
        date: NOW + 6 * 60,
        ..Summary::default()
    };
    file_in(&mut s, mine, None);
    let again = s.loop_send(&says(&l, "Shall I book?"), &asker()).unwrap();
    assert_eq!(again, LoopSent::Asked(Why::OtherThread));
}

/// Paused while it waits for approval, the loop's message can still be declined, here or on its
/// card: the loop drafts again (without waking the agent until it's resumed), never left
/// waiting on a proposal that's gone.
#[test]
fn a_paused_loops_message_is_declined() {
    let (mut s, _, l) = proposed("loops-decline-paused");
    s.run("loop.pause", &json!({"loop": l.id})).unwrap();
    let got = s.run("loop.decline", &json!({"loop": l.id})).unwrap();
    assert_eq!(got["loop"]["state"], "drafting", "{got}");
    assert_eq!(card(&mut s), "declined");
    let (mut s, _, l) = proposed("loops-decline-paused-card");
    s.run("loop.pause", &json!({"loop": l.id})).unwrap();
    s.run("assistant.decide", &json!({"chat": "c1", "call": "k1", "approve": false})).unwrap();
    assert_eq!(s.loop_item(&l.id).unwrap().state, LoopState::Drafting);
}

/// Asked about, the message is kept on the loop as it would go, for the window to show without
/// its chat; once it's decided, it isn't.
#[test]
fn a_message_asked_about_is_kept_to_show_until_its_decided() {
    let (mut s, _, l) = proposed("loops-asked");
    let asked = s.loop_item(&l.id).unwrap().asked.expect("kept to show");
    assert_eq!((asked.to.as_slice(), asked.cc.len()), ([DANA.to_string()].as_slice(), 0));
    assert_eq!((asked.subject.as_str(), asked.body.as_str()), ("Contract", "Could you sign the contract this week?"));
    assert_eq!(asked.why, Why::NoApproval.said());
    assert!(s.run("loop.get", &json!({"loop": l.id})).unwrap()["loop"]["asked"]["to"][0] == DANA);
    s.run("loop.decline", &json!({"loop": l.id})).unwrap();
    assert_eq!(s.loop_item(&l.id).unwrap().asked, None, "declined: nothing waits");
}

/// Readdressed by the person as they approve it, the message goes to whom they chose, the
/// approval covers them, and the chat's card says so; addresses that aren't are refused.
#[test]
fn readdressed_as_its_approved_it_goes_to_whom_the_person_chose() {
    const LEE: &str = "lee@client.example";
    let (mut s, account, l) = proposed("loops-readdress");
    for bad in [json!({"to": []}), json!({"to": "not an address"}), json!({"cc": [7]})] {
        let mut v = bad.clone();
        v["loop"] = json!(l.id);
        assert!(matches!(s.run("loop.approve", &v), Err(CmdError::Params(_))), "{bad}");
    }
    assert!(s.store.as_ref().unwrap().outbox(&account).is_empty(), "refused, nothing went");
    s.run("loop.approve", &json!({"loop": l.id, "to": [LEE], "cc": DANA})).unwrap();
    let a = s.loop_item(&l.id).unwrap().approval.unwrap();
    assert_eq!(a.recipients.iter().map(String::as_str).collect::<Vec<_>>(), [DANA, LEE]);
    let raw = newest_held(&s, &account);
    assert!(raw.contains(&format!("To: <{LEE}>")) && raw.contains(&format!("Cc: <{DANA}>")), "{raw}");
    let shown = s.run("assistant.chat", &json!({"chat": "c1"})).unwrap();
    assert_eq!(shown["chat"]["turns"][1]["calls"][0]["input"]["to"], json!([LEE]), "{shown}");
    assert!(shown["chat"]["runs"][0]["what"].as_str().is_some_and(|w| w.contains(LEE)), "{shown}");
}

/// A refused approval changes nothing of the message; one readdressed that couldn't go then
/// shows whom it now goes to, so approving it unchanged later sends it where it says.
#[test]
fn a_readdressed_message_that_didnt_go_shows_whom_it_goes_to() {
    const LEE: &str = "lee@client.example";
    let (mut s, account, l) = proposed("loops-readdress-unsent");
    let to_of = |s: &mut Session| s.run("assistant.chat", &json!({"chat": "c1"})).unwrap()["chat"]["turns"][1]["calls"][0]["input"]["to"].clone();
    let refused = json!({"loop": l.id, "to": [LEE], "followUps": 50});
    assert!(matches!(s.run("loop.approve", &refused), Err(CmdError::Params(_))));
    assert_eq!(to_of(&mut s), json!([DANA]), "refused: to Dana still");
    // No server to send it with: it can't go now.
    let a = s.accounts.iter_mut().find(|a| a.config.id == account).unwrap();
    a.config.smtp.host.clear();
    assert!(s.run("loop.approve", &json!({"loop": l.id, "to": [LEE]})).is_err());
    let item = s.loop_item(&l.id).unwrap();
    assert!(matches!(item.state, LoopState::AwaitingApproval { .. }), "{:?}", item.state);
    assert_eq!(to_of(&mut s), json!([LEE]));
    assert_eq!(item.asked.map(|a| a.to), Some(vec![LEE.to_string()]), "shown as it now goes");
}

/// Approving all a chat proposed at once leaves a loop's message waiting for its own card: it
/// never goes without the person seeing it and choosing what more may follow it (said so, since
/// nothing else waits there). Declined with the rest, it is (owner decision 1), and the list
/// says so: what Decline all counts includes it.
#[test]
fn approving_all_at_once_leaves_a_loops_message_to_its_card() {
    let (mut s, account, l) = proposed("loops-approve-all");
    let all = s.run("assistant.decide", &json!({"chat": "c1", "approve": true}));
    assert!(all.is_err_and(|e| e.to_string().contains("one at a time")));
    assert_eq!(card(&mut s), json!("proposed"));
    assert!(matches!(s.loop_item(&l.id).unwrap().state, LoopState::AwaitingApproval { .. }));
    assert!(s.store.as_ref().unwrap().outbox(&account).is_empty(), "nothing went");
    let listed = s.decisions_waiting(Some("c1"));
    assert!(matches!(&listed[..], [i] if !i.together(true) && i.together(false) && !i.bulk && i.decline_bulk), "{listed:?}");
    // Declined with the rest, it is.
    let declined = s.run("assistant.decide", &json!({"chat": "c1", "approve": false})).unwrap();
    assert_eq!(declined["decided"], 1, "{declined}");
    assert_eq!(s.loop_item(&l.id).unwrap().state, LoopState::Drafting);
}

/// Owner decision 7: a notification may approve a loop's reply inside the approved conversation,
/// to the people approved, while it has follow-ups left, and names them in full; never the first
/// message of a conversation, a reply past the approval's count, nor one to someone new.
#[test]
fn a_notification_approves_only_a_reply_inside_the_approval() {
    let (mut s, _, _) = proposed("loops-notice-first");
    let first = s.notice_proposals("c1");
    assert!(matches!(&first[..], [p] if !p.here && p.what.contains(DANA)), "the first message: {first:?}");
    let (mut s, account) = studio("loops-notice-reply");
    s.run("ai.allow", &json!({"account": account, "reach": "local"})).unwrap();
    let profile = json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"});
    s.run("ai.saveProfile", &profile).unwrap();
    let l = super::sending::dana_loop(1, &account, true);
    let spent = LoopItem { approval: l.approval.clone().map(|a| ThreadApproval { sends_left: 0, ..a }), ..l };
    s.loop_add(spent.clone()).unwrap();
    assert_eq!(s.loop_send(&says(&spent, "Any news?"), &asker()).unwrap(), LoopSent::Asked(Why::CountUsed));
    proposed_in(&mut s, &account, json!({"loop": spent.id, "body": "Any news?"}));
    let past = s.notice_proposals("c1");
    assert!(matches!(&past[..], [p] if !p.here && p.what.contains(DANA)), "past its count: Open only: {past:?}");
    s.loop_update(&spent.id, |l| l.approval.as_mut().unwrap().sends_left = 1).unwrap();
    proposed_in(&mut s, &account, json!({"loop": spent.id, "body": "Any news?"}));
    let reply = s.notice_proposals("c1");
    assert!(matches!(&reply[..], [p] if p.here && p.what.contains(DANA)), "a reply inside it, to Dana: {reply:?}");
    // Beside another proposal, the notification's one Approve would take both together, and a
    // loop's message never goes with others (fork issue 184): Open only.
    let mut kept = s.ai.assistant.chat("c1").cloned().unwrap();
    let second = AiToolCall { id: "k2".into(), ..kept.turns[1].turn.calls[0].clone() };
    kept.turns[1].turn.calls.push(second);
    kept.runs.push(ToolRun { call: "k2".into(), ..kept.runs[0].clone() });
    s.chat_put_for_tests(kept);
    let several = s.notice_proposals("c1");
    assert!(matches!(&several[..], [a, b] if !a.here && !b.here), "two proposed: {several:?}");
    proposed_in(&mut s, &account, json!({"loop": spent.id, "body": "Any news?", "cc": ["lee@client.example"]}));
    let new = s.notice_proposals("c1");
    assert!(matches!(&new[..], [p] if !p.here && p.what.contains("lee@client.example")), "someone new: {new:?}");
    // Someone else wrote in the conversation meanwhile: the loop asks the person (an injection
    // guard) and can't send this, so its notification's Approve is Open.
    proposed_in(&mut s, &account, json!({"loop": spent.id, "body": "Any news?"}));
    assert!(matches!(&s.notice_proposals("c1")[..], [p] if p.here), "inside it again");
    let waiting = |chat: &str, call: &str| LoopState::AwaitingApproval { chat: chat.into(), call: call.into() };
    s.loop_update(&spent.id, |l| l.state = waiting("c1", "k2")).unwrap();
    assert!(matches!(&s.notice_proposals("c1")[..], [p] if !p.here), "the loop waits on another proposal");
    s.loop_update(&spent.id, |l| l.state = waiting("c1", "k1")).unwrap();
    s.loop_step(&spent.id, Trigger::Stranger { message: "<lee@client.example>".into() }).unwrap();
    let escalated = s.notice_proposals("c1");
    assert!(matches!(&escalated[..], [p] if !p.here), "escalated: {escalated:?}");
}
