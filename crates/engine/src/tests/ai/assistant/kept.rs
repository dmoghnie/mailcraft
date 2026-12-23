//! The chats kept on this computer: read again after a restart, deleted whole.

use super::*;

mod agents;
mod sealed;

/// Chats are kept on this computer, each in its own file, read again after a restart; one
/// deleted is gone from it.
#[test]
fn chats_are_kept_on_this_computer_and_deleted_whole() {
    let mut s = ready("assistant-kept");
    let c = send(&mut s, None, "Remember this chat\nplease");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Remembered.");
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let file = store.root().join(format!("assistant-{c}.json"));
    assert!(file.exists());
    let mut again = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    let list = again.run("assistant.chats", &json!({})).unwrap();
    assert_eq!(list["chats"][0]["title"], "Remember this chat");
    assert_eq!(list["chats"][0]["unread"], true);
    assert!(again.assistant_shown(&c).is_some());
    again.take_jobs();
    store.flush_docs();
    let mut again = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    let list = again.run("assistant.chats", &json!({})).unwrap();
    assert_ne!(list["chats"][0]["unread"], true);
    let v = chat(&mut again, &c);
    assert_eq!(v["chat"]["turns"][1]["text"], "Remembered.");
    let log = again.run("ai.log", &json!({})).unwrap().to_string();
    assert!(!log.contains("Remember"), "the record holds no chat: {log}");
    again.run("assistant.delete", &json!({"chat": c})).unwrap();
    again.take_jobs();
    store.flush_docs();
    assert!(!file.exists());
    let again = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0)).run("assistant.chats", &json!({})).unwrap();
    assert_eq!(again["chats"], json!([]));
}

/// A damaged list of chats is set aside and made again from the chats' files: none goes missing
/// from it (nor from Delete all), and a new chat never takes the id of one kept.
#[test]
fn a_damaged_list_of_chats_is_made_again_from_their_files() {
    let mut s = ready("assistant-list-damaged");
    let kept: Vec<String> = ["First chat", "Second chat"]
        .iter()
        .map(|said| {
            let c = send(&mut s, None, said);
            let (q, _) = question(&mut s);
            answer(&mut s, q, "Noted.");
            c
        })
        .collect();
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    std::fs::write(store.root().join("assistant.json"), b"{ damaged").unwrap();
    let mut again = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    let list = again.run("assistant.chats", &json!({})).unwrap();
    let mut ids: Vec<String> = list["chats"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
    ids.sort();
    assert_eq!(ids, kept, "{list}");
    again.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut again, "Local");
    let new = send(&mut again, None, "Third chat");
    assert!(!kept.contains(&new), "{new}");
    again.take_jobs();
    let v = chat(&mut again, &kept[0]);
    assert_eq!(v["chat"]["turns"][1]["text"], "Noted.", "not written over");
    // Read again, the list holds all three.
    let list = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0)).run("assistant.chats", &json!({})).unwrap();
    assert_eq!(list["chats"].as_array().unwrap().len(), 3, "{list}");
}

/// Read again after MailCraft closed while it waited (for the model's answer, or a message a
/// read needs), a chat says the answer never came, and the record no longer says it waits;
/// sent again, it goes on.
#[test]
fn a_chat_cut_short_by_closing_says_so_when_read_again() {
    let mut s = ready("assistant-cut-short");
    let c = send(&mut s, None, "Anything new?");
    question(&mut s);
    let store = s.store.clone().unwrap();
    let open = || Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    let mut again = open();
    let v = chat(&mut again, &c);
    assert_eq!(v["chat"]["error"], "MailCraft closed before the answer came: send again to go on", "{v}");
    let log = again.run("ai.log", &json!({})).unwrap();
    assert!(log.to_string().contains("\"failed\"") && !log.to_string().contains("\"waiting\""), "{log}");
    again.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut again, "Local");
    send(&mut again, Some(&c), "Again?");
    let (q, asked) = question(&mut again);
    assert!(asked.turns.first().is_some_and(|t| t.text.ends_with(")\n\nAnything new?")), "{:?}", asked.turns.first().map(|t| &t.text));
    answer(&mut again, q, "Nothing.");
    again.take_jobs();
    assert!(chat(&mut open(), &c)["chat"]["error"].is_null(), "answered: nothing cut short");
    // A read that waited for its message as MailCraft closed: failed, and the chat says so.
    let file = format!("assistant-{c}.json");
    store.flush_docs();
    let kept: crate::Chat = store.load_doc(&file).unwrap();
    let call = AiToolCall { id: "call_0".into(), name: "read_message".into(), input: json!({"id": "m1"}) };
    let turn = crate::ChatTurn {
        turn: mailcraft_model::AiTurn {
            role: AiRole::Assistant,
            text: String::new(),
            calls: vec![call],
            results: Vec::new(),
            images: Vec::new(),
            thoughts: Vec::new(),
        },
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
    let run = crate::ToolRun {
        script_owner: None,
        script_base: None,
        call: "call_0".into(),
        tool: "read_message".into(),
        state: RunState::Waiting,
        what: "Read a message".into(),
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
    store.save_doc(&file, &crate::Chat { turns: [kept.turns.clone(), vec![turn]].concat(), runs: vec![run], ..kept }).unwrap();
    let v = chat(&mut open(), &c);
    assert_eq!(v["chat"]["runs"][0]["state"], "failed", "{v}");
    assert_eq!(v["chat"]["runs"][0]["result"], "MailCraft closed before the message came");
    assert_eq!(v["chat"]["error"], "MailCraft closed before the answer came: send again to go on");
}

/// Deleted, a chat's copy set aside as damaged goes with it; Delete all leaves no chat file
/// at all, listed or not, nor the list's damaged copy.
#[test]
fn deleting_chats_leaves_no_copy_of_them() {
    let mut s = ready("assistant-no-copies");
    let c = send(&mut s, None, "Keep this");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Kept.");
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let root = store.root().to_path_buf();
    std::fs::write(root.join(format!("assistant-{c}.json.bad")), b"{ mail").unwrap();
    s.run("assistant.delete", &json!({"chat": c})).unwrap();
    assert!(!root.join(format!("assistant-{c}.json.bad")).exists(), "its damaged copy deleted with it");
    let d = send(&mut s, None, "And this");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Kept.");
    s.take_jobs();
    for left in ["assistant-c90.json.bad", "assistant-c91.json", "assistant.json.bad"] {
        std::fs::write(root.join(left), b"{ mail").unwrap();
    }
    assert_eq!(s.run("assistant.deleteAll", &json!({})).unwrap()["deleted"], 1);
    s.take_jobs();
    store.flush_docs();
    let files: Vec<String> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(files.iter().all(|f| !f.starts_with("assistant") || f == "assistant.json"), "{d}: {files:?}");
}

/// What a read gave is kept once: whole in the turn the model is sent, its start on the card.
#[test]
fn what_a_read_gave_is_kept_once() {
    let mut s = ready("assistant-kept-once");
    let c = send(&mut s, None, "Read the storyboard mail");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "", "limit": 50}))]);
    let (_, asked) = question(&mut s);
    let whole = unfenced(&asked.turns.last().unwrap().results[0].content);
    assert!(whole.chars().count() > 1_000, "a long result: {}", whole.len());
    let v = chat(&mut s, &c);
    let card = v["chat"]["runs"][0]["result"].as_str().unwrap();
    assert!(card.chars().count() < 1_100 && whole.starts_with(card.split("\n[… cut here").next().unwrap()), "{card}");
}

/// A chat that holds as much as a chat gets takes no more: another is begun.
#[test]
fn a_chat_as_big_as_a_chat_gets_takes_no_more() {
    let mut s = ready("assistant-big");
    let c = send(&mut s, None, "Begin");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Begun.");
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let file = format!("assistant-{c}.json");
    let kept: crate::Chat = store.load_doc(&file).unwrap();
    let mut turns = kept.turns.clone();
    turns[1].turn.text = "x".repeat(9 << 20);
    store.save_doc(&file, &crate::Chat { turns, ..kept }).unwrap();
    let mut again = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    again.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut again, "Local");
    let e = again.run("assistant.send", &json!({"chat": c, "text": "More"})).unwrap_err().to_string();
    assert!(e.contains("as long as a chat gets"), "{e}");
}

/// Chats are kept as long as the person says: older ones are deleted, files and all, looked
/// for again as time passes; a chat its model is answering stays.
#[test]
fn chats_older_than_the_person_keeps_them_are_deleted() {
    let mut s = ready("assistant-expire");
    let old = send(&mut s, None, "An old chat");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Old.");
    s.clock.now += 10 * 86_400;
    let new = send(&mut s, None, "A new chat");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "New.");
    let answering = send(&mut s, None, "Still answering");
    s.take_jobs();
    let v = s.run("ai.keepChats", &json!({"days": 7})).unwrap();
    assert_eq!(v["deleted"], 1, "the one ten days old goes at once");
    s.clock.now += 5 * 86_400;
    s.tick();
    let ids = listed(&mut s);
    assert!(!ids.contains(&old) && ids.contains(&new) && ids.contains(&answering), "five days old: kept: {ids:?}");
    s.clock.now += 3 * 86_400;
    s.tick();
    let ids = listed(&mut s);
    assert!(!ids.contains(&new) && ids.contains(&answering), "eight days old: gone, but the one answering: {ids:?}");
    let store = s.store.clone().unwrap();
    s.take_jobs();
    store.flush_docs();
    assert!(!store.root().join(format!("assistant-{old}.json")).exists());
    assert!(s.run("ai.keepChats", &json!({"days": 40_000})).is_err());
    assert_eq!(s.run("ai.keepChats", &json!({"days": 0})).unwrap()["deleted"], 0);
}

/// An account removed, the chats holding its mail go with it; the others stay.
#[test]
fn a_removed_accounts_chats_go_with_it() {
    let mut s = ready("assistant-account-removed");
    let story = id_of(&s, STORYBOARD);
    let holds = s.run("assistant.send", &json!({"text": "What's this?", "context": [{"kind": "message", "id": story}]})).unwrap()["chat"]
        .as_str()
        .unwrap()
        .to_string();
    let (q, _) = question(&mut s);
    answer(&mut s, q, "A review.");
    let other = send(&mut s, None, "Hello");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Hi.");
    s.run("account.remove", &json!({"account": "sample"})).unwrap();
    assert_eq!(listed(&mut s), [other], "{holds} went");
}

/// The ids of the chats listed.
fn listed(s: &mut Session) -> Vec<String> {
    let v = s.run("assistant.chats", &json!({})).unwrap();
    v["chats"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect()
}

#[test]
fn parallel_chats_receive_their_own_out_of_order_replies() {
    let mut s = ready("assistant-parallel-routing");
    let first = send(&mut s, None, "First question");
    let (first_request, _) = question(&mut s);
    let second = send(&mut s, None, "Second question");
    let (second_request, _) = question(&mut s);
    assert_ne!(first, second);
    assert_ne!(first_request, second_request);
    answer(&mut s, second_request, "Second answer");
    assert_eq!(chat(&mut s, &first)["chat"]["turns"].as_array().unwrap().len(), 1);
    answer(&mut s, first_request, "First answer");
    for (id, expected) in [(first, "First answer"), (second, "Second answer")] {
        let transcript = chat(&mut s, &id);
        let turns = transcript["chat"]["turns"].as_array().unwrap();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[1]["text"], expected);
    }
}

#[test]
fn stopping_one_parallel_chat_leaves_the_other_request_running() {
    let mut s = ready("assistant-parallel-stop");
    let start = |s: &mut Session, model: &str, url: &str, text: &str| {
        let profile = s.run("ai.saveProfile", &json!({"name":model,"model":model,"url":url,"api":"openAi"})).unwrap();
        let result = s.run("assistant.send", &json!({"text":text,"profile":profile["id"]})).unwrap();
        let requests = asked(s);
        assert_eq!(requests.len(), 1);
        let (id, _, endpoint, _) = &requests[0];
        assert_eq!(endpoint.model, model);
        assert_eq!(endpoint.url, url);
        (result["chat"].as_str().unwrap().to_owned(), *id)
    };
    let (stopped, stop_id) = start(&mut s, "Planner", "http://localhost:11434/v1", "Stop this request");
    let (continuing, keep_id) = start(&mut s, "Reviewer", "http://localhost:11435/v1", "Continue this request");
    s.run("assistant.stop", &json!({"chat": stopped})).unwrap();
    let cancelled: Vec<_> = s
        .take_jobs()
        .into_iter()
        .filter_map(|job| match job {
            Job::Ai { work: AiWork::Cancel { id } } => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(cancelled, [stop_id]);
    answer(&mut s, stop_id, "Late answer");
    answer(&mut s, keep_id, "Still running");
    assert_eq!(chat(&mut s, &stopped)["chat"]["turns"].as_array().unwrap().len(), 1);
    let transcript = chat(&mut s, &continuing);
    let turns = transcript["chat"]["turns"].as_array().unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[1]["text"], "Still running");
}

#[test]
fn chat_history_pages_survive_a_deleted_cursor_and_newer_chats() {
    let mut s = ready("assistant-history-pages");
    let create = |s: &mut Session, title: &str| {
        let id = send(s, None, title);
        let (q, _) = question(s);
        answer(s, q, "Done");
        id
    };
    let first = create(&mut s, "Digest one");
    create(&mut s, "Other");
    let second = create(&mut s, "Digest two");
    let third = create(&mut s, "Digest three");
    let page = s.run("assistant.chats", &json!({"query":"DIGEST", "limit":2})).unwrap();
    assert_eq!(page["chats"][0]["id"], third);
    assert_eq!(page["chats"][1]["id"], second);
    s.run("assistant.delete", &json!({"chat":second})).unwrap();
    create(&mut s, "Digest four");
    let rest = s.run("assistant.chats", &json!({"query":"digest", "limit":2, "cursor":page["nextCursor"]})).unwrap();
    assert_eq!(rest["chats"].as_array().unwrap().len(), 1);
    assert_eq!(rest["chats"][0]["id"], first);
    assert!(rest["nextCursor"].is_null());
    assert!(s.run("assistant.chats", &json!({"limit":0})).is_err());
}

#[test]
fn older_chat_headers_recover_an_outstanding_approval() {
    let mut s = ready("assistant-legacy-approval");
    let id = send(&mut s, None, "Add a task");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("add_task", json!({"title":"Approve this task"}))]);
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let mut headers: Vec<Value> = store.load_doc("assistant.json").unwrap();
    for h in &mut headers {
        h.as_object_mut().unwrap().remove("waitsOnYou");
    }
    store.save_doc("assistant.json", &headers).unwrap();
    let mut reopened = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    let status = |s: &mut Session| s.run("assistant.chats", &json!({"limit":1})).unwrap()["chats"][0]["waitsOnYou"].clone();
    assert_eq!(status(&mut reopened), true);
    reopened.run("assistant.decide", &json!({"chat":id,"approve":false})).unwrap();
    assert_eq!(status(&mut reopened), false);
}

/// What the assistant's Agents view (fork issue 143) shows of a chat reads it from this computer
/// and leaves it unread: the person hasn't read it.
#[test]
fn a_chat_peeked_at_stays_unread() {
    let mut s = ready("assistant-peek");
    let c = send(&mut s, None, "Look after my inbox");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Looked after.");
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let mut again = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    again.assistant_history();
    assert!(again.ai.assistant.chat(&c).is_none(), "not read yet");
    assert_eq!(again.assistant_peek(&c).map(|chat| chat.turns.len()), Some(2), "its turns read");
    let list = again.run("assistant.chats", &json!({})).unwrap();
    assert_eq!(list["chats"][0]["unread"], true, "still unread: {list}");
    assert!(again.assistant_peek("c999").is_none(), "no such chat");
}
