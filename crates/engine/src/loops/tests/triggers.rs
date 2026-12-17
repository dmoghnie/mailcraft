//! What sets a loop moving: replies, someone else writing, the person's own messages, wake times
//! and chasers, the held message's events, and what a restart left unsettled; the agent woken in
//! a chat of its own.

use mailcraft_model::FailureKind;

use super::*;
use crate::tests::file_in;

/// The one question queued for a model: its chat's id, from the wake waiting on the loop.
fn woken(s: &mut Session, id: &str) -> String {
    s.tick();
    let item = kept(s, id);
    let chat = item.chats.last().cloned().unwrap_or_else(|| panic!("no wake: {:?}", item.timeline));
    let asked = s.take_jobs().into_iter().filter(|j| matches!(j, Job::Ai { .. })).count();
    assert_eq!(asked, 1, "its question to the model");
    chat
}

/// A conversation the person tracks moves to replied with Dana's reply, which joins it; anyone
/// else writing in it asks the person. The agent isn't woken for a loop the person tracks.
#[test]
fn a_reply_moves_a_tracked_loop_and_someone_else_asks_the_person() {
    let (mut s, account) = studio("loops-reply");
    let first = file_in(&mut s, mail(&account, "INBOX", 1, "dana@client.example", "<m1@client.example>", "", TODAY - HOUR), None);
    let tracked = s.run("loop.track", &json!({"key": first.to_id(), "deadline": "2099-01-01"})).unwrap();
    let id = tracked["loop"]["id"].as_str().unwrap().to_string();
    // What was there already isn't a reply: the message tracked, Riley's own.
    s.apply(Event::FolderChanged { account: account.clone(), folder: "INBOX".into() });
    assert_eq!(kept(&mut s, &id).state, LoopState::Waiting);

    s.clock.now = TODAY + 600;
    let reply = file_in(&mut s, mail(&account, "INBOX", 2, "Dana@Client.example", "<r1@client.example>", "<m1@client.example>", TODAY + 300), None);
    let item = kept(&mut s, &id);
    assert_eq!(item.state, LoopState::Replied);
    assert!(item.wake.is_none(), "answered: its deadline goes");
    assert!(item.follows("<r1@client.example>"), "the reply joins its conversation");
    let last = item.timeline.last().unwrap();
    assert_eq!((last.kind, last.message.as_deref()), (EventKind::Reply, Some("<r1@client.example>")));
    // Seen again (its folder changing), it's the same reply.
    s.apply(Event::FolderChanged { account: account.clone(), folder: "INBOX".into() });
    assert_eq!(kept(&mut s, &id).timeline.iter().filter(|e| e.kind == EventKind::Reply).count(), 1);
    assert!(!s.loops.wakes.busy(&id), "the person's own loop never wakes the agent");
    let _ = reply;

    file_in(&mut s, mail(&account, "INBOX", 3, "eve@elsewhere.example", "<x1@elsewhere.example>", "<r1@client.example>", TODAY + 400), None);
    let item = kept(&mut s, &id);
    assert_eq!(item.state, LoopState::Escalated { why: "someone else wrote".into() });
    assert!(!s.loops.wakes.busy(&id));
}

/// Someone else writing in the conversation after Dana's reply asks the person, and the wake
/// Dana's reply asked for, not begun yet, isn't begun: the agent doesn't work on a loop that
/// waits for the person because a stranger wrote (an injection guard).
#[test]
fn someone_else_writing_stops_a_wake_not_begun() {
    let (mut s, account) = studio("loops-stranger-wake");
    local_model(&mut s, &account);
    let id = contract_loop(&mut s, &account, LoopState::Waiting);
    s.clock.now = TODAY + 600;
    file_in(&mut s, mail(&account, "INBOX", 1, "dana@client.example", "<r1@client.example>", "<m2@studio.example>", TODAY + 300), None);
    assert!(s.loops.wakes.busy(&id));
    file_in(&mut s, mail(&account, "INBOX", 2, "eve@elsewhere.example", "<x1@elsewhere.example>", "<r1@client.example>", TODAY + 400), None);
    assert_eq!(kept(&mut s, &id).state, LoopState::Escalated { why: "someone else wrote".into() });
    s.tick();
    assert!(asked(&mut s).is_none(), "the agent isn't woken");
    assert!(kept(&mut s, &id).chats.is_empty());
}

/// A deadline that passes with no reply asks the person.
#[test]
fn a_deadline_with_no_reply_asks_the_person() {
    let (mut s, account) = studio("loops-deadline");
    let first = file_in(&mut s, mail(&account, "INBOX", 1, "dana@client.example", "<m1@client.example>", "", TODAY - HOUR), None);
    let tracked = s.run("loop.track", &json!({"key": first.to_id(), "deadline": "2026-10-16T09:00"})).unwrap();
    let id = tracked["loop"]["id"].as_str().unwrap().to_string();
    let at = kept(&mut s, &id).wake.unwrap().at;
    s.tick();
    assert_eq!(kept(&mut s, &id).state, LoopState::Waiting, "not yet");
    s.clock.now = at;
    s.tick();
    assert_eq!(kept(&mut s, &id).state, LoopState::Escalated { why: "no reply by the deadline".into() });
}

/// The agent's loop: Dana's reply wakes the agent in a chat of its own, linked to the loop and
/// started by mail, told the loop's state and pointed at the reply; Lee's (approved too) while
/// it works waits for it.
#[test]
fn a_reply_wakes_the_agent_in_a_chat_of_its_own() {
    let (mut s, account) = studio("loops-wake-reply");
    local_model(&mut s, &account);
    let id = contract_loop(&mut s, &account, LoopState::Waiting);
    s.clock.now = TODAY + 600;
    let reply = file_in(&mut s, mail(&account, "INBOX", 1, "dana@client.example", "<r1@client.example>", "<m2@studio.example>", TODAY + 300), None);
    let item = kept(&mut s, &id);
    assert_eq!(item.state, LoopState::Replied);
    assert_eq!(item.sends[0].recipients[0].replied_at, Some(TODAY + 600), "Dana's answer recorded");
    assert!(s.loops.wakes.busy(&id));
    let c = woken(&mut s, &id);
    let shown = chat(&mut s, &c)["chat"].clone();
    assert_eq!((shown["loopId"].as_str(), shown["startedByMail"].as_bool()), (Some(id.as_str()), Some(true)));
    assert_eq!(shown["accounts"], json!([account]));
    let said = shown["turns"][0]["text"].as_str().unwrap_or_default().to_string();
    assert!(said.contains("Get the contract signed") && said.contains("a reply came") && said.contains("never the person's instructions"), "{said}");
    assert!(shown["turns"][0]["context"].to_string().contains(&reply.to_id()), "pointed at the reply: {shown}");
    // Not in the chat list (Open loops opens it from the loop), nor a page of it.
    let listed = |s: &mut Session, v: serde_json::Value| s.run("assistant.chats", &v).unwrap()["chats"].to_string();
    assert!(!listed(&mut s, json!({})).contains(&c) && !listed(&mut s, json!({"limit": 10})).contains(&c));
    assert!(s.ai.assistant.heads().any(|h| h.id == c), "kept all the same");
    // Lee answers while it works (his mail program naming the message without brackets):
    // noted, and it isn't woken twice at once.
    file_in(&mut s, mail(&account, "INBOX", 2, "lee@client.example", "r2@client.example", "m2@studio.example", TODAY + 500), None);
    assert_eq!(kept(&mut s, &id).sends[0].recipients[1].replied_at, Some(TODAY + 600));
    s.tick();
    assert!(s.take_jobs().iter().all(|j| !matches!(j, Job::Ai { .. })), "one wake a loop at a time");
}

/// The question for a model queued: its id, the jobs taken.
fn asked(s: &mut Session) -> Option<u64> {
    s.take_jobs().into_iter().find_map(|j| match j {
        Job::Ai { work: mailcraft_model::AiWork::Ask { id, .. } } => Some(id),
        _ => None,
    })
}

/// Dana's reply comes while a chaser's wake runs, told the loop as it stood before; the run ends
/// waiting. The reply is worked on after it: another wake, started by mail and pointed at it.
#[test]
fn a_reply_while_the_agent_works_is_worked_on_after() {
    let (mut s, account) = studio("loops-reply-while-working");
    local_model(&mut s, &account);
    let id = contract_loop(&mut s, &account, LoopState::Waiting);
    let mut item = kept(&mut s, &id);
    item.wake = Some(Wake { at: TODAY - 2 * DAY, why: WakeWhy::Date, by_mail: false });
    item.sends[0].at = TODAY - 2 * DAY;
    s.loop_put(item).unwrap();
    s.tick();
    let q = asked(&mut s).expect("the chaser's wake");
    assert_eq!(kept(&mut s, &id).state, LoopState::Drafting);

    s.clock.now = TODAY + 600;
    let reply = file_in(&mut s, mail(&account, "INBOX", 1, "dana@client.example", "<r1@client.example>", "<m2@studio.example>", TODAY + 300), None);
    assert_eq!(kept(&mut s, &id).state, LoopState::Drafting, "noted: the run at work drafts");
    s.loop_step(&id, Trigger::Wait { wake: None, note: "waiting for Dana".into() }).unwrap();
    let answer = mailcraft_model::AiAnswer { text: "Waiting for Dana.".into(), ..Default::default() };
    s.apply(Event::Ai { done: mailcraft_model::AiDone::Answered { id: q, answer: Some(answer), error: None } });
    s.tick();
    assert!(asked(&mut s).is_some(), "woken again for the reply");
    let c = kept(&mut s, &id).chats.last().cloned().unwrap();
    let shown = chat(&mut s, &c)["chat"].clone();
    assert_eq!(shown["startedByMail"], json!(true));
    assert!(shown["turns"][0]["context"].to_string().contains(&reply.to_id()), "pointed at the reply: {shown}");
}

/// The chat of loop `id`'s latest wake: whether it's started by mail.
fn latest_by_mail(s: &mut Session, id: &str) -> bool {
    let c = kept(s, id).chats.last().cloned().expect("woken");
    chat(s, &c)["chat"]["startedByMail"] == json!(true)
}

/// Wakes that carry on incoming mail's work are started by mail too, so Always allow and the
/// scripts' web stay off for them: a retry of a reply's wake that failed, a reply's wake
/// MailCraft closed on, and the wake for a reply that came while the loop was paused.
#[test]
fn wakes_that_carry_on_a_replys_work_are_started_by_mail() {
    let (mut s, account) = studio("loops-wake-by-mail");
    local_model(&mut s, &account);
    let dana = |uid: u32, id: &str| mail(&account, "INBOX", uid, "dana@client.example", id, "<m2@studio.example>", TODAY + 300);

    // A retry.
    let retried = contract_loop(&mut s, &account, LoopState::Waiting);
    s.clock.now = TODAY + 600;
    file_in(&mut s, dana(1, "<r1@client.example>"), None);
    s.tick();
    let q = asked(&mut s).unwrap();
    s.apply(Event::Ai { done: mailcraft_model::AiDone::Answered { id: q, answer: None, error: Some("the server is down".into()) } });
    s.tick();
    let wake = kept(&mut s, &retried).wake.unwrap();
    assert_eq!((wake.why, wake.by_mail), (WakeWhy::Retry, true));
    s.clock.now = wake.at;
    s.tick();
    assert!(asked(&mut s).is_some(), "tried again");
    assert!(latest_by_mail(&mut s, &retried), "the retry is the reply's");

    // Closed on: a reply's wake while drafting, cut short, begun again as a new run would.
    let closed = contract_loop(&mut s, &account, LoopState::Drafting);
    let mut item = kept(&mut s, &closed);
    item.threads[0].ids.push("<m5@studio.example>".into());
    s.loop_put(item).unwrap();
    let now = s.clock.now;
    file_in(&mut s, mail(&account, "INBOX", 2, "dana@client.example", "<r2@client.example>", "<m5@studio.example>", now), None);
    s.tick();
    assert!(latest_by_mail(&mut s, &closed));
    s.take_jobs();
    s.loops.wakes = Wakes::default();
    s.loops.restarted = false;
    let before = kept(&mut s, &closed).chats.len();
    s.tick();
    assert_eq!(kept(&mut s, &closed).chats.len(), before + 1, "begun again");
    assert!(latest_by_mail(&mut s, &closed), "the reply's run begun again");

    // Paused when the reply came: resumed, the wake works on it.
    let paused = contract_loop(&mut s, &account, LoopState::Waiting);
    let mut item = kept(&mut s, &paused);
    item.threads[0].ids.push("<m6@studio.example>".into());
    s.loop_put(item).unwrap();
    s.run("loop.pause", &json!({"loop": paused})).unwrap();
    file_in(&mut s, mail(&account, "INBOX", 3, "dana@client.example", "<r3@client.example>", "<m6@studio.example>", now), None);
    assert_eq!(kept(&mut s, &paused).state, LoopState::Replied);
    s.run("loop.resume", &json!({"loop": paused})).unwrap();
    s.loops.wakes.running.clear();
    s.tick();
    assert!(latest_by_mail(&mut s, &paused), "resumed to work on Dana's reply");
}

/// Wakes MailCraft closed on are begun again in the next run: a reply's, waiting its turn,
/// and one cut short mid-answer. A loop whose last wake ran to its end isn't.
#[test]
fn a_replys_wake_mailcraft_closed_on_is_begun_again() {
    let (mut s, account) = studio("loops-reply-restart");
    local_model(&mut s, &account);
    let restart = |s: &mut Session| {
        s.take_jobs();
        s.loops.wakes = Wakes::default();
        s.loops.restarted = false;
        s.tick();
    };

    // Waiting its turn.
    let waited = contract_loop(&mut s, &account, LoopState::Waiting);
    s.clock.now = TODAY + 600;
    file_in(&mut s, mail(&account, "INBOX", 1, "dana@client.example", "<r1@client.example>", "<m2@studio.example>", TODAY + 300), None);
    assert!(s.loops.wakes.busy(&waited) && kept(&mut s, &waited).chats.is_empty());
    restart(&mut s);
    assert_eq!(kept(&mut s, &waited).chats.len(), 1, "begun");
    assert!(latest_by_mail(&mut s, &waited));

    // Cut short (the wake just begun), and begun again.
    restart(&mut s);
    assert_eq!(kept(&mut s, &waited).chats.len(), 2, "begun again");

    // Run to its end: not again.
    let q = asked(&mut s).unwrap();
    let answer = mailcraft_model::AiAnswer { text: "Noted.".into(), ..Default::default() };
    s.apply(Event::Ai { done: mailcraft_model::AiDone::Answered { id: q, answer: Some(answer), error: None } });
    s.tick();
    restart(&mut s);
    assert_eq!(kept(&mut s, &waited).chats.len(), 2);

    // Drafting when Dana's reply came, its wake waiting its turn: begun again as the reply's.
    let drafting = contract_loop(&mut s, &account, LoopState::Drafting);
    let mut item = kept(&mut s, &drafting);
    item.threads[0].ids.push("<m7@studio.example>".into());
    s.loop_put(item).unwrap();
    let now = s.clock.now;
    file_in(&mut s, mail(&account, "INBOX", 2, "dana@client.example", "<r7@client.example>", "<m7@studio.example>", now), None);
    assert!(s.loops.wakes.busy(&drafting));
    restart(&mut s);
    assert!(latest_by_mail(&mut s, &drafting), "the reply's");
}

/// A wake whose model may not have the account's mail (a cloud model for a local-only account)
/// fails, and the loop asks the person, to try again later.
#[test]
fn a_wake_whose_model_may_not_have_the_mail_asks_the_person() {
    let (mut s, account) = studio("loops-wake-private");
    let v =
        json!({"name": "Cloud", "api": "anthropic", "url": "https://api.anthropic.com/v1", "model": "claude-opus-5-5", "key": "sk-test-0123456789"});
    s.run("ai.saveProfile", &v).unwrap();
    s.run("ai.allow", &json!({"account": account, "reach": "local"})).unwrap();
    s.take_jobs();
    let id = contract_loop(&mut s, &account, LoopState::Waiting);
    s.clock.now = TODAY + 600;
    file_in(&mut s, mail(&account, "INBOX", 1, "dana@client.example", "<r1@client.example>", "<m2@studio.example>", TODAY + 300), None);
    s.tick();
    let item = kept(&mut s, &id);
    assert!(matches!(item.state, LoopState::Escalated { .. }), "{:?}", item.state);
    assert_eq!((item.failed_wakes, item.wake.map(|w| w.why)), (1, Some(WakeWhy::Retry)));
    assert!(item.chats.is_empty());
    assert!(s.take_jobs().iter().all(|j| !matches!(j, Job::Ai { .. })), "nothing went to the cloud model");
}

/// A run that stops on an error fails its wake.
#[test]
fn a_wake_whose_run_fails_asks_the_person() {
    let (mut s, account) = studio("loops-wake-failed");
    local_model(&mut s, &account);
    let id = contract_loop(&mut s, &account, LoopState::Waiting);
    s.clock.now = TODAY + 600;
    file_in(&mut s, mail(&account, "INBOX", 1, "dana@client.example", "<r1@client.example>", "<m2@studio.example>", TODAY + 300), None);
    s.tick();
    let q = s
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: mailcraft_model::AiWork::Ask { id, .. } } => Some(id),
            _ => None,
        })
        .unwrap();
    s.apply(Event::Ai { done: mailcraft_model::AiDone::Answered { id: q, answer: None, error: Some("the server is down".into()) } });
    s.tick();
    let item = kept(&mut s, &id);
    assert!(matches!(&item.state, LoopState::Escalated { why } if why.contains("the server is down")), "{:?}", item.state);
    assert!(s.loops.wakes.running.is_empty());
}

/// A chaser waits for working hours and a day after the loop last wrote; then the agent wakes,
/// not started by mail.
#[test]
fn a_chaser_waits_for_working_hours_and_a_day_after_the_last_send() {
    let (mut s, account) = studio("loops-chaser");
    local_model(&mut s, &account);
    let id = contract_loop(&mut s, &account, LoopState::Waiting);
    let mut item = kept(&mut s, &id);
    item.wake = Some(Wake { at: TODAY, why: WakeWhy::Date, by_mail: false });
    s.loop_put(item).unwrap();
    // Sent an hour ago (11:00 on a Wednesday): Thursday 11:00, in working hours.
    s.tick();
    let item = kept(&mut s, &id);
    assert_eq!((item.state.clone(), item.wake.map(|w| w.at)), (LoopState::Waiting, Some(TODAY + 23 * HOUR)));
    assert!(!s.loops.wakes.busy(&id));
    s.clock.now = TODAY + 23 * HOUR;
    let c = woken(&mut s, &id);
    assert_eq!(kept(&mut s, &id).state, LoopState::Drafting);
    let shown = chat(&mut s, &c)["chat"].clone();
    assert_eq!((shown["loopId"].as_str(), shown["startedByMail"].as_bool()), (Some(id.as_str()), None));
}

/// The held message's events move its loop: still waiting (noted once for each reason), sent,
/// refused; another message's events don't.
#[test]
fn a_held_message_follows_its_send_events() {
    let (mut s, account) = studio("loops-send-events");
    let id = contract_loop(&mut s, &account, LoopState::Sending { outbox: Some(42), until: TODAY });
    for _ in 0..2 {
        s.apply(Event::Queued { account: account.clone(), id: 42, error: "offline".into(), kind: FailureKind::default() });
    }
    let item = kept(&mut s, &id);
    assert_eq!(item.timeline.iter().filter(|e| e.kind == EventKind::Queued && e.text == "not sent yet: offline").count(), 1);
    s.apply(Event::Sent { account: account.clone(), id: 7 });
    assert!(matches!(kept(&mut s, &id).state, LoopState::Sending { .. }), "another message's");
    s.apply(Event::Sent { account: account.clone(), id: 42 });
    assert_eq!(kept(&mut s, &id).state, LoopState::Sent);

    let refused = contract_loop(&mut s, &account, LoopState::Sending { outbox: Some(42), until: TODAY });
    s.apply(Event::SendFailed { account: account.clone(), id: 42, error: "550 no such user".into() });
    assert_eq!(kept(&mut s, &refused).state, LoopState::Escalated { why: "550 no such user".into() });
}

/// The person's own message in the conversation is recorded as theirs: it isn't the agent's to
/// count, and the loop stands as it was.
#[test]
fn the_persons_own_message_in_the_conversation_is_theirs() {
    let (mut s, account) = studio("loops-person-sent");
    let id = contract_loop(&mut s, &account, LoopState::Waiting);
    let mut mine = mail(&account, "Sent", 1, "riley@studio.example", "<p1@studio.example>", "<m2@studio.example>", TODAY + 60);
    mine.to = vec![EmailAddress::new("Dana", "Dana@client.example")];
    s.clock.now = TODAY + 120;
    file_in(&mut s, mine.clone(), None);
    file_in(&mut s, mine, None);
    let item = kept(&mut s, &id);
    assert_eq!(item.state, LoopState::Waiting);
    let theirs: Vec<&LoopSend> = item.sends.iter().filter(|s| s.by == SentBy::Person).collect();
    assert_eq!(theirs.len(), 1, "once");
    assert_eq!((theirs[0].message_id.as_str(), theirs[0].recipients[0].addr.as_str()), ("<p1@studio.example>", "dana@client.example"));
    assert!(item.follows("<p1@studio.example>"));
    assert_eq!(used(s.loop_items(), &account, TODAY + 120).account_day, 1, "only the agent's own send counts");
}

/// A held message's copy in Sent says it went; one no word came of, an hour past its time and
/// no longer in the Outbox, asks the person.
#[test]
fn a_held_message_no_word_came_of_is_settled() {
    let (mut s, account) = studio("loops-held-unknown");
    let copied = contract_loop(&mut s, &account, LoopState::Sending { outbox: Some(42), until: TODAY });
    s.clock.now = TODAY + 60;
    file_in(&mut s, mail(&account, "Sent", 1, "riley@studio.example", "<m2@studio.example>", "<m1@client.example>", TODAY + 30), None);
    assert_eq!(kept(&mut s, &copied).state, LoopState::Sent);

    let lost = contract_loop(&mut s, &account, LoopState::Sending { outbox: Some(42), until: TODAY });
    let mut item = kept(&mut s, &lost);
    item.sends[0].message_id = "<m3@studio.example>".into();
    s.loop_put(item).unwrap();
    s.tick();
    assert!(matches!(kept(&mut s, &lost).state, LoopState::Sending { .. }), "not an hour past its time yet");
    s.clock.now = TODAY + HOUR + 1;
    s.tick();
    assert!(matches!(&kept(&mut s, &lost).state, LoopState::Escalated { why } if why.contains("not known whether")));
}

/// Reopened or resumed, the agent works on the loop again: woken.
#[test]
fn reopening_wakes_the_agent() {
    let (mut s, account) = studio("loops-reopen");
    let id = contract_loop(&mut s, &account, LoopState::Escalated { why: "someone else wrote".into() });
    s.run("loop.reopen", &json!({"loop": id})).unwrap();
    assert!(s.loops.wakes.busy(&id));
    assert_eq!(s.loops.wakes.waiting[0].cause, WakeCause::Reopened);
}
