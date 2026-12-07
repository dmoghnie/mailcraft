use super::*;
use crux_core::Core;
use mailcraft_engine::model::{Checked, CheckedAt, Event as EngineEvent};
use mailcraft_engine::store::Store;

const NOW: i64 = 1_795_330_000;

/// The app on the sample mailbox, in memory.
fn sample() -> Core<Mail> {
    let store = Store::memory();
    assert!(mailcraft_engine::sample::seed_if_empty(&store, NOW).unwrap());
    let core: Core<Mail> = Core::new();
    core.process_event(Event::Opened(Box::new(Session::open(Some(store), Clock::new(NOW, 0)))));
    core
}

fn act(core: &Core<Mail>, json: &str) -> Vec<Effect> {
    let a: Action = serde_json::from_str(json).unwrap();
    core.process_event(Event::Shell(a))
}

fn jobs(effects: Vec<Effect>) -> Vec<Job> {
    effects
        .into_iter()
        .filter_map(|e| match e {
            Effect::Engine(r) => Some(r.operation.0),
            Effect::Render(_) => None,
        })
        .flatten()
        .collect()
}

#[test]
fn opens_on_the_folders_with_the_accounts() {
    let core = sample();
    let v = core.view();
    assert!(v.ready);
    assert_eq!(v.screen, Screen::Folders);
    assert_eq!(v.accounts.len(), 1);
    assert_eq!(v.accounts[0].email, "riley@studio.example");
    assert!(v.accounts[0].folders.iter().any(|f| f.role == "inbox"));
}

#[test]
fn before_the_cache_opens_nothing_runs() {
    let core: Core<Mail> = Core::new();
    act(&core, r#"{"type":"openFolder","account":"sample","folder":"INBOX"}"#);
    let v = core.view();
    assert!(!v.ready);
    assert_eq!(v.screen, Screen::Folders);
}

#[test]
fn a_folder_lists_its_messages_and_a_message_opens() {
    let core = sample();
    act(&core, r#"{"type":"openFolder","account":"sample","folder":"INBOX"}"#);
    let v = core.view();
    assert_eq!(v.screen, Screen::Messages);
    assert_eq!(v.title, "Inbox");
    assert_eq!(v.total, 7);
    assert_eq!(v.messages.len(), 7);
    // Only the row's fields a phone shows.
    assert!(v.messages[0].get("senderWarning").is_none());
    let key = v.messages.iter().find(|m| m["subject"] == "Storyboard review on Thursday").unwrap()["key"].as_str().unwrap().to_string();

    act(&core, &format!(r#"{{"type":"openMessage","key":"{key}"}}"#));
    let v = core.view();
    assert_eq!(v.screen, Screen::Message);
    let m = v.message.unwrap();
    assert_eq!(m["subject"], "Storyboard review on Thursday");
    assert!(m["text"].as_str().unwrap().starts_with("Hi Riley"));

    act(&core, r#"{"type":"back"}"#);
    assert_eq!(core.view().screen, Screen::Messages);
    assert!(core.view().message.is_none());
    act(&core, r#"{"type":"back"}"#);
    assert_eq!(core.view().screen, Screen::Folders);
}

#[test]
fn a_reply_is_written_and_back_keeps_it_in_drafts() {
    let core = sample();
    act(&core, r#"{"type":"openFolder","account":"sample","folder":"INBOX"}"#);
    let key = core.view().messages.iter().find(|m| m["subject"] == "Storyboard review on Thursday").unwrap()["key"].as_str().unwrap().to_string();
    act(&core, &format!(r#"{{"type":"openMessage","key":"{key}"}}"#));
    act(&core, r#"{"type":"compose","kind":"reply"}"#);
    let v = core.view();
    assert_eq!(v.screen, Screen::Compose);
    let c = v.compose.unwrap();
    assert_eq!(c.subject, "Re: Storyboard review on Thursday");
    assert!(c.to.contains("zoe@studio.example"));

    act(&core, r#"{"type":"edit","body":"Thursday works."}"#);
    assert!(core.view().compose.unwrap().body.starts_with("Thursday works."));

    act(&core, r#"{"type":"back"}"#);
    let v = core.view();
    assert_eq!(v.screen, Screen::Message, "back to the message replied to");
    assert!(v.compose.is_none());
}

/// The check job an action asked for: its id.
fn check_id(effects: Vec<Effect>) -> u64 {
    jobs(effects).iter().find_map(|j| if let Job::CheckAccount { check, .. } = j { Some(*check) } else { None }).expect("a sign-in check")
}

const ZOE: &str =
    r#"{"type":"addAccount","email":"zoe@example.org","password":"pw-not-shown","imap":"mail.example.org:993","smtp":"mail.example.org:465"}"#;

#[test]
fn the_first_accounts_home_inbox_arrives_with_its_folder_list_even_when_collapsed() {
    let core: Core<Mail> = Core::new();
    core.process_event(Event::Opened(Box::new(Session::open(Some(Store::memory()), Clock::new(NOW, 0)))));
    act(&core, r#"{"type":"startAdding"}"#);
    let id = check_id(act(&core, ZOE));
    core.process_event(Event::Engine(vec![EngineEvent::AccountChecked { check: id, incoming: Checked::Ok, outgoing: Checked::Ok }]));
    let view = core.view();
    let account = view.accounts[0].id.clone();
    assert!(view.ready && view.screen == Screen::Folders);
    let home = || serde_json::to_value(&core.view().accounts[0]).unwrap()["inboxPath"].clone();
    assert!(home().is_null(), "the server has not reported a folder");
    act(&core, &json!({"type":"collapse", "account":account}).to_string());
    let inbox = mailcraft_engine::model::Folder {
        account: account.clone(),
        path: "Inbox".into(),
        role: mailcraft_engine::model::FolderRole::Inbox,
        selectable: true,
        ..Default::default()
    };
    core.process_event(Event::Engine(vec![EngineEvent::Folders { account: account.clone(), folders: vec![inbox] }]));
    assert!(core.view().accounts[0].folders.is_empty(), "collapsed rows stay hidden");
    assert_eq!(home(), "Inbox", "the navigation target must still become available");
    assert!(!core.view().accounts[0].inbox_open);
    act(&core, &json!({"type":"openFolder", "account":account, "folder":home()}).to_string());
    assert_eq!(core.view().screen, Screen::Messages);
    assert!(core.view().accounts[0].inbox_open);
}

#[test]
fn an_account_is_added_once_its_sign_in_is_taken_and_its_password_stays_out_of_the_view() {
    let core = sample();
    act(&core, r#"{"type":"startAdding"}"#);
    assert_eq!(core.view().screen, Screen::AddAccount);
    let id = check_id(act(&core, ZOE));
    let v = core.view();
    assert_eq!((v.adding, v.adding_step.as_deref()), (true, Some("checking")));
    assert_eq!(v.accounts.len(), 1, "nothing added before the servers answer");

    let e = core.process_event(Event::Engine(vec![EngineEvent::AccountChecked { check: id, incoming: Checked::Ok, outgoing: Checked::Ok }]));
    assert!(jobs(e).iter().any(|j| matches!(j, Job::Start { account, .. } if account.imap.host == "mail.example.org")));
    let v = core.view();
    assert_eq!(v.screen, Screen::Folders);
    assert!(!v.adding);
    assert!(v.accounts.iter().any(|a| a.email == "zoe@example.org"));
    assert!(!serde_json::to_string(&v).unwrap().contains("pw-not-shown"));
}

#[test]
fn a_refused_sign_in_says_which_server_and_why_and_can_be_added_anyway() {
    let core = sample();
    act(&core, r#"{"type":"startAdding"}"#);
    let id = check_id(act(&core, ZOE));
    let outgoing = Checked::Failed { error: "535 authentication failed".into(), at: CheckedAt::Password, certificate: None };
    core.process_event(Event::Engine(vec![EngineEvent::AccountChecked { check: id, incoming: Checked::Ok, outgoing }]));
    let v = core.view();
    assert_eq!(v.screen, Screen::AddAccount);
    assert!(v.can_add_anyway && !v.adding);
    let notice = v.notice.unwrap();
    assert!(notice.contains("outgoing server mail.example.org") && notice.contains("535"), "{notice}");
    assert_eq!(v.accounts.len(), 1);

    act(&core, r#"{"type":"addAnyway"}"#);
    let v = core.view();
    assert_eq!(v.screen, Screen::Folders);
    assert!(!v.can_add_anyway);
    assert!(v.accounts.iter().any(|a| a.email == "zoe@example.org"));
    act(&core, r#"{"type":"addAnyway"}"#);
    assert_eq!(core.view().accounts.len(), 2, "added once");
}

#[test]
fn an_answer_to_an_older_check_isnt_taken_for_this_one() {
    let core = sample();
    let first = check_id(act(&core, ZOE));
    let second = check_id(act(&core, &ZOE.replace("zoe@", "sam@")));
    assert_ne!(first, second);
    core.process_event(Event::Engine(vec![EngineEvent::AccountChecked { check: first, incoming: Checked::Ok, outgoing: Checked::Ok }]));
    let v = core.view();
    assert_eq!(v.adding_step.as_deref(), Some("checking"), "still waiting for sam's");
    assert_eq!(v.accounts.len(), 1);
}

#[test]
fn an_account_without_servers_is_looked_up_first() {
    let core = sample();
    let e = act(&core, r#"{"type":"addAccount","email":"zoe@example.org","password":"pw"}"#);
    assert!(jobs(e).iter().any(|j| matches!(j, Job::Discover { email, .. } if email == "zoe@example.org")));
    assert!(core.view().adding);
    assert_eq!(core.view().accounts.len(), 1, "nothing added before the answer");
}

#[test]
fn half_a_form_is_said_and_adds_nothing() {
    let core = sample();
    act(&core, r#"{"type":"addAccount","email":"zoe@example.org","password":"pw","imap":"mail.example.org:993"}"#);
    assert!(core.view().notice.unwrap().contains("both servers"));
    act(&core, r#"{"type":"dismissNotice"}"#);
    act(&core, r#"{"type":"addAccount","email":"zoe@example.org","password":"pw","imap":"mail.example.org","smtp":"x:y"}"#);
    assert!(core.view().notice.unwrap().contains("host:port"));
    act(&core, r#"{"type":"addAccount","email":"","password":""}"#);
    assert!(core.view().notice.is_some());
    assert_eq!(core.view().accounts.len(), 1);
}

#[test]
fn junk_actions_are_refused_or_said_never_a_crash() {
    let core = sample();
    for a in [
        r#"{"type":"openFolder","account":"nobody","folder":"nowhere"}"#,
        r#"{"type":"openMessage","key":"not a key"}"#,
        r#"{"type":"row","key":"sample:9:9:INBOX","action":"delete"}"#,
        r#"{"type":"row","key":"x","action":"explode"}"#,
        r#"{"type":"row","key":"x","action":"archive"}"#,
        r#"{"type":"collapse","account":""}"#,
        r#"{"type":"from","account":"nobody","from":"x@y"}"#,
        r#"{"type":"undoSend"}"#,
        r#"{"type":"dismissSent"}"#,
        r#"{"type":"collapse","account":"nobody","folder":"nowhere"}"#,
        r#"{"type":"compose","kind":"telegram"}"#,
        r#"{"type":"compose","kind":"reply"}"#,
        r#"{"type":"edit","to":"a"}"#,
        r#"{"type":"send"}"#,
        r#"{"type":"discard"}"#,
        r#"{"type":"removeAccount","account":"nobody"}"#,
        r#"{"type":"search","query":""}"#,
        r#"{"type":"loadMore"}"#,
        r#"{"type":"refresh"}"#,
        r#"{"type":"back"}"#,
    ] {
        act(&core, a);
        let _ = serde_json::to_string(&core.view()).unwrap();
    }
    assert!(serde_json::from_str::<Action>(r#"{"type":"nonsense"}"#).is_err());
}

#[test]
fn the_drawer_shows_the_folders_as_a_tree_in_the_desktops_order() {
    let core = sample();
    let v = core.view();
    let a = &v.accounts[0];
    assert_eq!(a.avatar.initials.chars().count(), 2, "{:?}", a.avatar);
    assert_eq!(a.unread, 3);
    let names: Vec<(&str, usize)> = a.folders.iter().map(|f| (f.path.as_str(), f.depth)).collect();
    assert_eq!(names.first(), Some(&("INBOX", 0)), "the Inbox first: {names:?}");
    let projects = names.iter().position(|(p, _)| *p == "Projects").unwrap();
    assert_eq!(names.get(projects + 1), Some(&("Projects/Short film", 1)), "a folder's folders under it: {names:?}");
    let p = &a.folders[projects];
    assert!(p.parent && !p.collapsed);
}

#[test]
fn accounts_and_folders_collapse_and_it_is_kept() {
    let core = sample();
    act(&core, r#"{"type":"collapse","account":"sample","folder":"Projects"}"#);
    let v = core.view();
    assert!(v.accounts[0].folders.iter().any(|f| f.path == "Projects" && f.collapsed));
    assert!(!v.accounts[0].folders.iter().any(|f| f.path == "Projects/Short film"), "hidden inside its collapsed parent");

    act(&core, r#"{"type":"collapse","account":"sample"}"#);
    let v = core.view();
    assert!(v.accounts[0].collapsed && v.accounts[0].folders.is_empty());
    assert_eq!(v.accounts[0].unread, 3, "the count still shows");

    act(&core, r#"{"type":"collapse","account":"sample"}"#);
    let v = core.view();
    assert!(!v.accounts[0].collapsed);
    assert!(v.accounts[0].folders.iter().any(|f| f.path == "Projects" && f.collapsed), "the folder stays as it was");
}

#[test]
fn the_open_folder_is_marked_and_rows_have_avatars() {
    let core = sample();
    act(&core, r#"{"type":"openFolder","account":"sample","folder":"INBOX"}"#);
    let v = core.view();
    assert!(v.accounts[0].folders.iter().any(|f| f.path == "INBOX" && f.open));
    assert_eq!(v.accounts[0].folders.iter().filter(|f| f.open).count(), 1);
    let zoe = v.messages.iter().find(|m| m["from"].as_str().unwrap_or_default().contains("Zoe")).unwrap();
    assert_eq!(zoe["avatar"]["initials"], "ZP");
}

#[test]
fn a_row_is_archived_alone() {
    let core = sample();
    act(&core, r#"{"type":"openFolder","account":"sample","folder":"INBOX"}"#);
    let keys: Vec<String> = core.view().messages.iter().map(|m| m["key"].as_str().unwrap().to_string()).collect();
    act(&core, &format!(r#"{{"type":"openMessage","key":"{}"}}"#, keys[0]));
    act(&core, &format!(r#"{{"type":"row","key":"{}","action":"archive"}}"#, keys[1]));
    let v = core.view();
    assert_eq!(v.total, 6, "one went");
    assert!(!v.messages.iter().any(|m| m["key"] == keys[1].as_str()));
    assert!(v.messages.iter().any(|m| m["key"] == keys[0].as_str()), "the open one stays");
    let archive = v.accounts[0].folders.iter().find(|f| f.role == "archive").unwrap();
    assert_eq!(archive.total, 2);
}

/// The sample mailbox with Zoe's account on a server added too (its sign-in taken), Zoe's id.
fn with_server_account() -> (Core<Mail>, String) {
    let core = sample();
    let id = check_id(act(&core, ZOE));
    core.process_event(Event::Engine(vec![EngineEvent::AccountChecked { check: id, incoming: Checked::Ok, outgoing: Checked::Ok }]));
    let zoe = core.view().accounts.iter().find(|a| a.email == "zoe@example.org").unwrap().id.clone();
    (core, zoe)
}

/// A new message from Zoe's account to Sam, its id.
fn write_from(core: &Core<Mail>, account: &str) -> u64 {
    act(core, r#"{"type":"compose","kind":"new"}"#);
    act(core, &format!(r#"{{"type":"from","account":"{account}","from":""}}"#));
    act(core, r#"{"type":"edit","to":"sam@studio.example","subject":"Hi","body":"Hello"}"#);
    core.view().compose.unwrap().id
}

#[test]
fn every_account_is_a_sender_and_the_message_says_which_it_goes_from() {
    let (core, zoe) = with_server_account();
    let v = core.view();
    let addresses: Vec<&str> = v.senders.iter().map(|s| s.address.as_str()).collect();
    assert!(addresses.contains(&"riley@studio.example") && addresses.contains(&"zoe@example.org"), "{addresses:?}");
    write_from(&core, &zoe);
    let c = core.view().compose.unwrap();
    assert_eq!((c.account.as_str(), c.address.as_str()), (zoe.as_str(), "zoe@example.org"));
    act(&core, r#"{"type":"from","account":"sample","from":""}"#);
    assert_eq!(core.view().compose.unwrap().address, "riley@studio.example");
}

#[test]
fn a_message_sent_is_followed_until_the_server_takes_it() {
    let (core, zoe) = with_server_account();
    let id = write_from(&core, &zoe);
    let e = act(&core, r#"{"type":"send"}"#);
    assert!(jobs(e).iter().any(|j| matches!(j, Job::Send { id: sent, .. } if *sent == id)));
    let v = core.view();
    assert_eq!(v.outgoing.as_ref().map(|o| (o.id, o.stage)), Some((id, sending::Stage::Sending)));
    assert_ne!(v.screen, Screen::Compose);

    core.process_event(Event::Engine(vec![mailcraft_engine::model::Event::Sent { account: zoe, id }]));
    assert_eq!(core.view().outgoing.unwrap().stage, sending::Stage::Sent);
    act(&core, r#"{"type":"dismissSent"}"#);
    assert!(core.view().outgoing.is_none());
}

#[test]
fn a_refused_message_opens_again_with_why_said_once() {
    let (core, zoe) = with_server_account();
    let id = write_from(&core, &zoe);
    act(&core, r#"{"type":"send"}"#);
    let refused = mailcraft_engine::model::Event::SendFailed { account: zoe, id, error: "554 relay denied".into() };
    core.process_event(Event::Engine(vec![refused]));
    let v = core.view();
    let o = v.outgoing.unwrap();
    assert_eq!((o.stage, o.error.as_deref()), (sending::Stage::Failed, Some("554 relay denied")));
    assert_eq!(v.screen, Screen::Compose, "back to the message, to fix and send again");
    assert_eq!(v.compose.unwrap().id, id);
    assert!(v.notice.is_none(), "said by outgoing, not as a notice too");
}

#[test]
fn a_message_held_for_undo_comes_back_to_be_written_again() {
    // Undo Send's wait set as File › Options › Mail sets it (the phone's settings will too).
    let store = Store::memory();
    assert!(mailcraft_engine::sample::seed_if_empty(&store, NOW).unwrap());
    let mut session = Session::open(Some(store), Clock::new(NOW, 0));
    session.run("options.undoSend", &json!({"seconds": 10})).unwrap();
    let core: Core<Mail> = Core::new();
    core.process_event(Event::Opened(Box::new(session)));
    let id = check_id(act(&core, ZOE));
    core.process_event(Event::Engine(vec![EngineEvent::AccountChecked { check: id, incoming: Checked::Ok, outgoing: Checked::Ok }]));
    let zoe = core.view().accounts.iter().find(|a| a.email == "zoe@example.org").unwrap().id.clone();

    let id = write_from(&core, &zoe);
    act(&core, r#"{"type":"send"}"#);
    let o = core.view().outgoing.unwrap();
    assert_eq!((o.id, o.stage, o.until), (id, sending::Stage::Held, Some(NOW + 10)));
    act(&core, r#"{"type":"undoSend"}"#);
    let v = core.view();
    assert_eq!(v.screen, Screen::Compose);
    assert!(v.outgoing.is_none());
    assert_eq!(v.compose.unwrap().subject, "Hi");
}

#[test]
fn phone_chats_search_page_and_open_the_selected_conversation() {
    let mut session = Session::open(Some(Store::memory()), Clock::new(NOW, 0));
    session.run("ai.saveProfile", &json!({"name":"Fixture", "api":"openAi","url":"http://127.0.0.1:1/v1","model":"fixture"})).unwrap();
    for n in 0..21 {
        let sent = session.run("assistant.send", &json!({"text":format!("Phone topic {n:02}")})).unwrap();
        let id = sent["chat"].as_str().unwrap();
        let q = session.ai.assistant.asking(id).unwrap();
        session.apply(EngineEvent::Ai {
            done: mailcraft_engine::model::AiDone::Answered {
                id: q,
                answer: Some(mailcraft_engine::model::AiAnswer { text: format!("Answer {n}"), ..Default::default() }),
                error: None,
            },
        });
    }
    let core: Core<Mail> = Core::new();
    core.process_event(Event::Opened(Box::new(session)));
    act(&core, r#"{"type":"chats"}"#);
    let first = core.view();
    assert_eq!(first.chats.len(), 20);
    assert!(first.next_chats);
    act(&core, r#"{"type":"nextChats"}"#);
    assert_eq!(core.view().chats.len(), 1);
    act(&core, r#"{"type":"previousChats"}"#);
    assert_eq!(core.view().chats, first.chats);
    act(&core, r#"{"type":"chats","query":"topic 04"}"#);
    let filtered = core.view();
    assert_eq!(filtered.chats.len(), 1);
    act(&core, &json!({"type":"openChat","id":filtered.chats[0]["id"]}).to_string());
    let transcript = core.view().transcript.unwrap();
    assert_eq!(transcript.turns[0].text, "Phone topic 04");
    assert_eq!(transcript.turns[1].text, "Answer 4");
    act(&core, r#"{"type":"back"}"#);
    assert_eq!(core.view().chats[0]["id"], filtered.chats[0]["id"]);
    assert_eq!(core.view().chats[0]["unread"], false);
    act(&core, r#"{"type":"back"}"#);
    assert_eq!(core.view().screen, Screen::Folders);
}

#[test]
fn phone_configures_a_model_and_requests_an_approved_script_with_its_permissions() {
    let core = sample();
    act(&core, r#"{"type":"chats"}"#);
    act(&core, r#"{"type":"saveModel","name":"Synthetic","api":"openAi","url":"http://127.0.0.1:9/v1","model":"fixture","scripts":true}"#);
    assert_eq!(core.view().assistant.unwrap()["profiles"][0]["name"], "Synthetic");
    act(&core, r#"{"type":"scriptDomains","hosts":["example.org"]}"#);
    act(&core, r#"{"type":"scriptWeb","on":true}"#);
    act(&core, r#"{"type":"scriptBrowser","on":true}"#);
    let ai = core.view().assistant.unwrap();
    assert_eq!(ai["blocked"], json!(["example.org"]));
    assert_eq!((ai["web"].as_bool(), ai["browser"].as_bool()), (Some(true), Some(true)));
    act(&core, r#"{"type":"saveScript","name":"fixture","about":"Return the fixture","code":"42"}"#);
    assert!(core.view().assistant.unwrap()["scripts"].as_array().unwrap().iter().any(|script| script["name"] == "fixture"));
    act(&core, r#"{"type":"askScript","name":"missing","params":{}}"#);
    assert_eq!(core.view().screen, Screen::Chats);
    let effect = act(&core, r#"{"type":"askScript","name":"fixture","params":{"value":3}}"#);
    assert_eq!(core.view().screen, Screen::Chat);
    assert!(core.view().transcript.unwrap().turns[0].text.contains("fixture"));
    assert!(!jobs(effect).is_empty());
    act(&core, r#"{"type":"stopChat"}"#);
    assert_eq!(core.view().assistant.unwrap()["busy"], false);
}

#[test]
fn two_active_browser_runs_follow_the_originating_phone_transcript() {
    use mailcraft_engine::model::{AiAnswer, AiDone, AiToolCall, AiWork};
    let store = Store::memory();
    mailcraft_engine::sample::seed_if_empty(&store, NOW).unwrap();
    let mut s = Session::open(Some(store), Clock::new(NOW, 0));
    s.run("ai.saveProfile", &json!({"name":"Phone fixture","api":"openAi","url":"http://localhost:8200/v1","model":"fixture","scripts":true}))
        .unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true})).unwrap();
    let mut start =
        |name: &str, url: &str| {
            let code = format!(r#"browser(#{{action:"navigate",url:"{url}"}})"#);
            s.run("script.save", &json!({"name":name,"about":"Read a sample page","code":code})).unwrap();
            let id = s.run("assistant.send", &json!({"text":name})).unwrap()["chat"].as_str().unwrap().to_owned();
            let q = s
                .take_jobs()
                .into_iter()
                .find_map(|job| match job {
                    Job::Ai { work: AiWork::Ask { id, .. } } => Some(id),
                    _ => None,
                })
                .unwrap();
            let answer = AiAnswer { calls: vec![AiToolCall { id: "call".into(), name: name.into(), input: json!({}) }], ..Default::default() };
            s.apply(EngineEvent::Ai { done: AiDone::Answered { id: q, answer: Some(answer), error: None } });
            let run =
                s.take_jobs()
                    .into_iter()
                    .find_map(|job| match job {
                        Job::Ai {
                            work: AiWork::Browser { run, action: mailcraft_engine::model::job::BrowserAction::Navigate { url: dest }, .. },
                        } if dest == url => Some(run),
                        _ => None,
                    })
                    .unwrap();
            (id, run)
        };
    let (first, first_run) = start("first_page", "https://first.example.test/");
    let (second, second_run) = start("second_page", "https://second.example.test/");
    assert_ne!(first_run, second_run);
    let core: Core<Mail> = Core::new();
    core.process_event(Event::Opened(Box::new(s)));
    let open = |id: &str| {
        act(&core, r#"{"type":"chats"}"#);
        assert!(core.view().transcript.is_none());
        act(&core, &json!({"type":"openChat","id":id}).to_string());
        let t = core.view().transcript.unwrap();
        assert_eq!(t.id, id);
        t.browsers.into_iter().map(|p| (p.run, p.name)).collect::<Vec<_>>()
    };
    assert_eq!(open(&first), vec![(first_run, "first_page".into())]);
    assert_eq!(open(&second), vec![(second_run, "second_page".into())]);
    assert_eq!(open(&first), vec![(first_run, "first_page".into())]);
    assert!(jobs(act(&core, r#"{"type":"stopChat"}"#)).iter().any(|j| matches!(j,Job::Ai{work:AiWork::CloseBrowser{run}} if *run==first_run)));
    assert!(core.view().transcript.unwrap().browsers.is_empty());
    assert_eq!(open(&second), vec![(second_run, "second_page".into())]);
}
