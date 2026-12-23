//! A loop as read from its file is hostile: each field is cut to its cap, addresses kept in
//! lower case, and one that can't be a loop is left out.

use super::*;

/// A loop with every field past its cap, as a damaged or hostile file may hold.
fn swollen() -> LoopItem {
    let n = |k: usize| (0..k).map(|i| format!("<{i}@client.example>")).collect::<Vec<_>>();
    let event = |i: usize| LoopEvent { at: NOW + i as i64, kind: EventKind::Delayed, text: "x".repeat(1_000), ..LoopEvent::default() };
    let send = |i: usize| LoopSend {
        at: NOW + i as i64,
        message_id: format!("<s{i}@studio.example>"),
        recipients: (0..80).map(|r| RcptState { addr: format!("P{r}@Client.example"), ..RcptState::default() }).collect(),
        ..LoopSend::default()
    };
    LoopItem {
        goal: "g".repeat(GOAL_MOST + 500),
        from: "  Sam@Studio.Example ".into(),
        threads: (0..THREADS_MOST + 5)
            .map(|_| ThreadRef { root_id: "<r@client.example>".into(), subject_key: "Re: Contract".into(), ids: n(THREAD_IDS_MOST + 40) })
            .collect(),
        people: ["Dana@Client.example", "dana@client.example", "not an address", "", "lee@client.example"].map(String::from).to_vec(),
        approval: Some(ThreadApproval {
            recipients: (0..PEOPLE_MOST + 9).map(|i| format!("P{i}@client.example")).collect(),
            thread_ids: n(THREAD_IDS_MOST + 9).into_iter().collect(),
            sends_left: 200,
            expires_at: i64::MAX,
            ..approval()
        }),
        sends: (0..SENDS_MOST + 30).map(send).collect(),
        timeline: (0..TIMELINE_MOST + 100).map(event).collect(),
        notes: "n".repeat(NOTES_MOST * 2),
        chats: (0..CHATS_MOST + 10).map(|i| format!("c{i}")).collect(),
        state: LoopState::Escalated { why: "w".repeat(9_000) },
        failed_wakes: 250,
        replies_waiting: (0..WAKE_MESSAGES_MOST + 4).map(|i| format!("studio:7:{i}:INBOX")).chain(["".into(), "k".repeat(400)]).collect(),
        ..agent_loop()
    }
}

#[test]
fn a_loop_read_back_is_cut_to_its_caps() {
    let l = swollen().sound().expect("a loop");
    assert_eq!(l.goal.chars().count(), GOAL_MOST);
    assert_eq!(l.from, "sam@studio.example");
    assert_eq!(l.threads.len(), THREADS_MOST);
    assert_eq!(l.threads[0].ids.len(), THREAD_IDS_MOST);
    assert_eq!(l.threads[0].ids.last().map(String::as_str), Some(format!("<{}@client.example>", THREAD_IDS_MOST + 39).as_str()), "the newest");
    assert_eq!(l.threads[0].subject_key, "contract");
    assert_eq!(l.people, ["dana@client.example", "lee@client.example"]);
    let a = l.approval.as_ref().unwrap();
    assert_eq!((a.recipients.len(), a.thread_ids.len(), a.sends_left), (PEOPLE_MOST, THREAD_IDS_MOST, FOLLOW_UPS_MOST));
    assert_eq!(a.expires_at, a.approved_at + 90 * DAY, "at most 90 days");
    assert_eq!(l.sends.len(), SENDS_MOST);
    assert_eq!(l.sends.last().map(|s| s.at), Some(NOW + (SENDS_MOST + 29) as i64), "the newest");
    assert!(l.sends.iter().all(|s| s.recipients.len() == PEOPLE_MOST && s.recipients[0].addr == "p0@client.example"));
    assert_eq!(l.timeline.len(), TIMELINE_MOST);
    assert!(l.timeline.iter().all(|e| e.text.chars().count() == EVENT_TEXT_MOST));
    assert_eq!(l.notes.chars().count(), NOTES_MOST);
    assert_eq!((l.chats.len(), l.chats.last().map(String::as_str)), (CHATS_MOST, Some("c59")));
    assert!(matches!(&l.state, LoopState::Escalated { why } if why.chars().count() == 1_000));
    assert_eq!(l.failed_wakes, FAILED_WAKES_MOST);
    assert_eq!(l.replies_waiting.len(), WAKE_MESSAGES_MOST);
    assert_eq!(l.replies_waiting.last().map(String::as_str), Some(format!("studio:7:{}:INBOX", WAKE_MESSAGES_MOST + 3).as_str()), "the newest");
    assert_eq!(l.clone().sound(), Some(l), "sound already");
}

/// One whose id or account can't be a loop's isn't one.
#[test]
fn a_loop_without_its_id_or_account_is_none() {
    for id in ["", "l012345678", "l0123456789a", "L0123456789", "x0123456789", "l012345678G", "l01234é6789"] {
        assert!(LoopItem { id: id.into(), ..agent_loop() }.sound().is_none(), "{id}");
        assert!(!id_ok(id), "{id}");
    }
    assert!(LoopItem { account: " ".into(), ..agent_loop() }.sound().is_none());
    assert!(LoopItem { account: "a".repeat(400), ..agent_loop() }.sound().is_none());
    assert!(id_ok(&id_from(u64::MAX)) && id_ok(&id_from(0)) && id_from(0xabc) == "l0000000abc");
}

/// Kept and read back, a loop is the same; what a file left out takes its default.
#[test]
fn a_loop_reads_back_as_it_was_kept() {
    let l = LoopItem {
        approval: Some(approval()),
        wake: Some(Wake { at: NOW + DAY, why: WakeWhy::NoReplyBy, by_mail: false }),
        sends: vec![LoopSend {
            compose_id: 4,
            outbox: Some(2),
            message_id: "<s1@studio.example>".into(),
            envid: "mc.l0123456789.1".into(),
            at: NOW,
            by: SentBy::Agent,
            recipients: vec![RcptState {
                addr: "dana@client.example".into(),
                delivery: Delivery::Failed { status: "5.1.1".into(), diag: "no such user".into() },
                read_at: Some(NOW + 5),
                replied_at: None,
            }],
            subject: "Contract".into(),
            counted: true,
        }],
        state: LoopState::Sending { outbox: Some(2), until: NOW + 300 },
        ..agent_loop()
    };
    let text = serde_json::to_string(&l).unwrap();
    assert!(text.contains(r#""state":{"kind":"sending","outbox":2,"until":1800000300}"#), "{text}");
    assert!(text.contains(r#""createdBy":{"kind":"chat","id":"c1"}"#), "{text}");
    let back: LoopItem = serde_json::from_str(&text).unwrap();
    assert_eq!(back.sound(), Some(l));
    let bare: LoopItem = serde_json::from_str(r#"{"id":"l0123456789","account":"studio"}"#).unwrap();
    let bare = bare.sound().unwrap();
    assert_eq!((bare.state, bare.created_by, bare.approval), (LoopState::Drafting, CreatedBy::Person, None));
}

/// Made new, the person's loop waits and the agent's drafts; each starts its timeline.
#[test]
fn a_new_loop_starts_as_who_made_it_says() {
    let mine = person_loop();
    assert_eq!((mine.state.clone(), mine.agent_works()), (LoopState::Waiting, false));
    let agents = agent_loop();
    assert_eq!((agents.state.clone(), agents.agent_works(), agents.from.as_str()), (LoopState::Drafting, true, "sam@studio.example"));
    assert_eq!(agents.timeline.iter().map(|e| (e.at, e.kind)).collect::<Vec<_>>(), [(NOW, EventKind::Created)]);
    let followed = LoopItem {
        threads: vec![ThreadRef { root_id: "<r@x.example>".into(), ids: vec!["<m@x.example>".into()], ..ThreadRef::default() }],
        ..agents
    };
    assert!(followed.follows("<r@x.example>") && followed.follows(" <m@x.example> ") && !followed.follows("") && !followed.follows("<n@x.example>"));
    assert_eq!(subject_key("RE: Fwd: [Studio] Contract"), "contract");
}

#[test]
fn a_message_asked_about_is_read_back_within_its_caps() {
    let asked = Asked {
        to: (0..PEOPLE_MOST + 9).map(|i| format!("P{i}@Client.example")).chain(["not an address".into()]).collect(),
        cc: vec!["Lee@Client.example".into(), "lee@client.example".into()],
        subject: "s".repeat(LOOP_SUBJECT_MOST + 10),
        body: "b".repeat(ASKED_BODY_MOST * 3),
        why: "w".repeat(5_000),
        files: (0..FILES_NAMED_MOST + 5).map(|i| format!("{i}{}", "f".repeat(LOOP_SUBJECT_MOST))).collect(),
        checks: Vec::new(),
        bcc: Vec::new(),
        signature: String::new(),
    };
    let l = LoopItem { asked: Some(asked), ..agent_loop() }.sound().expect("a loop");
    let a = l.asked.expect("kept");
    assert_eq!((a.to.len(), a.to[0].as_str()), (PEOPLE_MOST, "p0@client.example"));
    assert_eq!(a.cc, ["lee@client.example"]);
    assert_eq!(a.subject.chars().count(), LOOP_SUBJECT_MOST);
    assert_eq!(a.body.chars().count(), ASKED_BODY_MOST);
    assert_eq!(a.why.chars().count(), 1_000);
    assert_eq!(a.files.len(), FILES_NAMED_MOST);
    assert!(a.files.iter().all(|f| f.chars().count() == LOOP_SUBJECT_MOST));
}

/// A message asked about is kept whole, however long a loop's message may be: the person
/// approves all of what goes.
#[test]
fn a_message_asked_about_is_kept_whole() {
    let body = format!("{}And the rest.", "b".repeat(LOOP_BODY_MOST - 20));
    let l = LoopItem { asked: Some(Asked { body: body.clone(), ..Asked::default() }), ..agent_loop() }.sound().expect("a loop");
    assert_eq!(l.asked.map(|a| a.body), Some(body));
}
