use super::*;
use crate::fakes::fake_ai::ModelServer;
use crate::waiting::{events_until, until};
use mailcraft_model::{AiApi, AiChat, AiEndpoint};
use std::net::TcpListener;

fn ask(id: u64, url: &str, key: Option<&str>) -> Job {
    let endpoint = AiEndpoint { api: AiApi::OpenAi, url: url.into(), model: "m".into() };
    Job::Ai { work: AiWork::Ask { id, endpoint, key: key.map(str::to_string), chat: AiChat::ask("", "hi", 16), stream: false } }
}

/// The answer to question `id`: its text, or its error.
fn answer_to(seen: &[Event], id: u64) -> Option<std::result::Result<String, String>> {
    seen.iter().find_map(|e| match e {
        Event::Ai { done: AiDone::Answered { id: i, answer, error } } if *i == id => {
            Some(answer.as_ref().map(|a| a.text.clone()).ok_or_else(|| error.clone().unwrap_or_default()))
        }
        _ => None,
    })
}

#[test]
fn a_kept_key_goes_to_the_model_and_a_missing_one_is_said() {
    let server = ModelServer::start();
    let creds = Arc::new(MemoryCredentials::default());
    creds.set_key("p1", "sk-kept").unwrap();
    let mut p = Pool::new(crate::fake::store("ai-keys"), creds.clone());
    p.submit(ask(1, &server.base, Some("p1")));
    p.submit(ask(2, &server.base, Some("p2")));
    p.submit(ask(3, &server.base, None));
    let seen = events_until(&p, "three answers", |s| (1..=3).all(|id| answer_to(s, id).is_some()));
    assert_eq!(answer_to(&seen, 1), Some(Ok("You said: hi".into())));
    assert!(answer_to(&seen, 2).is_some_and(|a| a.is_err_and(|e| e.contains("no key is kept"))), "{seen:?}");
    assert_eq!(answer_to(&seen, 3), Some(Ok("You said: hi".into())));
    let sent = server.seen();
    assert_eq!(sent.len(), 2, "nothing asked without its key");
    assert!(sent.iter().any(|r| r.header("Authorization") == Some("Bearer sk-kept")));
    assert!(sent.iter().any(|r| r.header("Authorization").is_none()));
    // Kept, trimmed, then forgotten.
    p.submit(Job::Ai { work: AiWork::SaveKey { name: "p2".into(), key: Some(Secret(" sk-new \n".into())) } });
    until(&p, "the key kept", |e| matches!(e, Event::Ai { done: AiDone::KeySaved { name, error: None } } if name == "p2"));
    assert_eq!(creds.get_key("p2").as_deref(), Some("sk-new"));
    p.submit(Job::Ai { work: AiWork::SaveKey { name: "p2".into(), key: None } });
    until(&p, "the key forgotten", |e| matches!(e, Event::Ai { done: AiDone::KeySaved { name, error: None } } if name == "p2"));
    assert_eq!(creds.get_key("p2"), None);
    // A keychain that can't keep one says so.
    struct NoKeychain;
    impl Credentials for NoKeychain {
        fn get(&self, _: &AccountConfig) -> Option<String> {
            None
        }
        fn set(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
            Ok(())
        }
        fn delete(&self, _: &AccountConfig) {}
        fn get_smtp(&self, _: &AccountConfig) -> Option<String> {
            None
        }
        fn set_smtp(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
            Ok(())
        }
        fn delete_smtp(&self, _: &AccountConfig) {}
    }
    let mut p = Pool::new(crate::fake::store("ai-no-keychain"), Arc::new(NoKeychain));
    p.submit(Job::Ai { work: AiWork::SaveKey { name: "p1".into(), key: Some(Secret("sk".into())) } });
    let seen = until(&p, "the key refused", |e| matches!(e, Event::Ai { done: AiDone::KeySaved { .. } }));
    assert!(seen.iter().any(|e| matches!(e, Event::Ai { done: AiDone::KeySaved { error: Some(e), .. } } if e.contains("keychain"))));
}

/// The pool waits for a few answers at once; one more is answered at once, and a place comes
/// back once a wait ends, however it ends.
#[test]
fn past_the_most_waiting_a_question_is_answered_at_once() {
    // A server that takes the questions and never answers, until its connections are dropped;
    // after that, it drops each one as it comes.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", silent.local_addr().unwrap().port());
    let held: Arc<Mutex<Vec<std::net::TcpStream>>> = Arc::default();
    let holds = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (holding, still) = (held.clone(), holds.clone());
    std::thread::spawn(move || {
        for c in silent.incoming().flatten() {
            if still.load(Ordering::Acquire) {
                holding.lock().unwrap().push(c);
            }
        }
    });
    let mut p = Pool::new(crate::fake::store("ai-most"), Arc::new(MemoryCredentials::default()));
    let most = u64::try_from(ASKING_MOST).unwrap();
    for id in 1..=most + 1 {
        p.submit(ask(id, &url, None));
    }
    let seen = until(&p, "the one too many", |e| matches!(e, Event::Ai { done: AiDone::Answered { id, .. } } if *id == most + 1));
    assert!(answer_to(&seen, most + 1).is_some_and(|a| a.is_err_and(|e| e.contains("already waiting"))), "{seen:?}");
    assert!((1..=most).all(|id| answer_to(&seen, id).is_none()), "the others still wait: {seen:?}");
    // Their connections closed: each wait ends with an error, and gives its place back (a cut
    // connection is asked once more, and that one is cut at once).
    crate::waiting::eventually("every question to reach the server", || held.lock().unwrap().len() == ASKING_MOST);
    holds.store(false, Ordering::Release);
    held.lock().unwrap().clear();
    let seen = events_until(&p, "the waits to end", |s| (1..=most).all(|id| answer_to(s, id).is_some()));
    assert!((1..=most).all(|id| answer_to(&seen, id).is_some_and(|a| a.is_err())), "{seen:?}");
    crate::waiting::eventually("the places given back", || p.asking.load(Ordering::Acquire) == 0);
    let server = ModelServer::start();
    p.submit(ask(99, &server.base, None));
    let seen = until(&p, "a question asked again", |e| matches!(e, Event::Ai { done: AiDone::Answered { id: 99, .. } }));
    assert_eq!(answer_to(&seen, 99), Some(Ok("You said: hi".into())));
}

/// A question stopped ends at once, whether streamed or not, its server still silent: its
/// connection is shut, and its place given back.
#[test]
fn a_question_stopped_ends_at_once_and_gives_its_place_back() {
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", silent.local_addr().unwrap().port());
    let held: Arc<Mutex<Vec<std::net::TcpStream>>> = Arc::default();
    let holding = held.clone();
    std::thread::spawn(move || {
        for c in silent.incoming().flatten() {
            holding.lock().unwrap().push(c);
        }
    });
    let mut p = Pool::new(crate::fake::store("ai-stop"), Arc::new(MemoryCredentials::default()));
    p.submit(ask(1, &url, None));
    let endpoint = AiEndpoint { api: AiApi::OpenAi, url: url.clone(), model: "m".into() };
    p.submit(Job::Ai { work: AiWork::Ask { id: 2, endpoint, key: None, chat: AiChat::ask("", "hi", 16), stream: true } });
    crate::waiting::eventually("both questions to reach the server", || held.lock().unwrap().len() == 2);
    p.submit(Job::Ai { work: AiWork::Cancel { id: 1 } });
    p.submit(Job::Ai { work: AiWork::Cancel { id: 2 } });
    let seen = events_until(&p, "both to end", |s| answer_to(s, 1).is_some() && answer_to(s, 2).is_some());
    for id in [1, 2] {
        assert_eq!(answer_to(&seen, id), Some(Err("the question was stopped".into())), "{seen:?}");
    }
    crate::waiting::eventually("the places given back", || p.asking.load(Ordering::Acquire) == 0);
    assert_eq!(held.lock().unwrap().len(), 2, "the server never answered");
    // Stopping one that's done, or never was, is no matter.
    p.submit(Job::Ai { work: AiWork::Cancel { id: 1 } });
    p.submit(Job::Ai { work: AiWork::Cancel { id: 7 } });
}

/// Streamed, what more of the answer came is sent on as it's written, a while apart, and the
/// answer whole after it.
#[test]
fn a_streamed_answer_comes_in_parts_then_whole() {
    let server = ModelServer::start();
    let chunk = |text: &str| format!("data: {}\n\n", serde_json::json!({"choices": [{"delta": {"content": text, "reasoning": "."}}]}));
    let pieces =
        [chunk("One "), chunk("two "), chunk("three "), chunk("four."), "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n".into()];
    let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();
    server.then_events_every(&pieces, PART_EVERY + std::time::Duration::from_millis(40));
    let mut p = Pool::new(crate::fake::store("ai-stream"), Arc::new(MemoryCredentials::default()));
    let endpoint = AiEndpoint { api: AiApi::OpenAi, url: server.base.clone(), model: "m".into() };
    p.submit(Job::Ai { work: AiWork::Ask { id: 7, endpoint, key: None, chat: AiChat::ask("", "hi", 16), stream: true } });
    let seen = events_until(&p, "the answer", |s| answer_to(s, 7).is_some());
    let parts: Vec<(&str, &str)> = seen
        .iter()
        .filter_map(|e| match e {
            Event::Ai { done: AiDone::Part { id: 7, text, thinking } } => Some((text.as_str(), thinking.as_str())),
            _ => None,
        })
        .collect();
    assert!(parts.len() >= 2, "sent on as it came: {parts:?}");
    let so_far: String = parts.iter().map(|(t, _)| *t).collect();
    assert!("One two three four.".starts_with(&so_far) && !so_far.is_empty(), "{so_far:?}");
    assert!(parts.iter().any(|(_, th)| !th.is_empty()), "thinking too");
    assert_eq!(answer_to(&seen, 7), Some(Ok("One two three four.".into())), "then the answer whole");
    assert_eq!(server.seen()[0].body["stream"], true);
    // How long it took, from asking to its end: at least the pieces' gaps.
    let millis = seen.iter().find_map(|e| match e {
        Event::Ai { done: AiDone::Answered { id: 7, answer: Some(a), .. } } => a.millis,
        _ => None,
    });
    assert!(millis.is_some_and(|m| m >= 4 * PART_EVERY.as_millis() as u64), "{millis:?}");
}

/// Text embedded through the pool: the vectors come back for its id, or why there are none.
#[test]
fn text_is_embedded_through_the_pool() {
    let server = ModelServer::start();
    let mut p = Pool::new(crate::fake::store("ai-embed"), Arc::new(MemoryCredentials::default()));
    let endpoint = |url: &str| AiEndpoint { api: AiApi::OpenAi, url: url.into(), model: "m".into() };
    let texts = vec!["storyboard review".to_string()];
    p.submit(Job::Ai { work: AiWork::Embed { id: 7, endpoint: endpoint(&server.base), key: None, texts: texts.clone() } });
    p.submit(Job::Ai { work: AiWork::Embed { id: 8, endpoint: endpoint(&server.base), key: Some("none kept".into()), texts } });
    let embedded = |s: &[Event], want: u64| {
        s.iter().find_map(|e| match e {
            Event::Ai { done: AiDone::Embedded { id, vectors, error } } if *id == want => Some((vectors.len(), error.clone())),
            _ => None,
        })
    };
    let seen = events_until(&p, "both embedded", |s| embedded(s, 7).is_some() && embedded(s, 8).is_some());
    assert_eq!(embedded(&seen, 7), Some((1, None)));
    assert!(embedded(&seen, 8).is_some_and(|(n, e)| n == 0 && e.is_some_and(|e| e.contains("no key is kept"))));
    assert_eq!(server.seen().len(), 1, "nothing sent without its key");
}

/// What a pass reported last, once it finished: its id's report.
fn pass_ended(seen: &[Event], want: u64) -> Option<(u64, u64, Option<String>)> {
    seen.iter().find_map(|e| match e {
        Event::Ai { done: AiDone::Meaning { id, embedded, total, finished: true, error, .. } } if *id == want => {
            Some((*embedded, *total, error.clone()))
        }
        _ => None,
    })
}

/// Search by meaning's pass: each message synced embedded once, with the words its model reads
/// before a message, its subject and its text, and kept; a second pass sends nothing; another
/// model's makes them all again.
#[test]
fn a_meaning_pass_embeds_each_message_once_and_again_for_another_model() {
    let st = crate::fake::State::new();
    {
        let mut s = st.lock().unwrap();
        s.add("INBOX", "storyboard", &[]);
        s.add("INBOX", "invoice", &["\\Seen"]);
    }
    let port = crate::fake::serve_tcp(&st);
    let store = crate::fake::store("ai-meaning-pass");
    crate::fakes::fake_dav::looked_for_today(&store, "a1");
    let mut p = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    p.submit(Job::Start { account: super::super::tests::imap_account("a1", port), password: Some(Secret("pw".into())) });
    until(&p, "online", |e| matches!(e, Event::Status { status: mailcraft_model::SyncStatus::Online { .. }, .. }));
    p.submit(Job::Index { account: "a1".into(), folders: Vec::new() });
    until(&p, "indexed", |e| matches!(e, Event::Indexed { finished: true, .. }));
    let server = ModelServer::start();
    let endpoint = |model: &str| AiEndpoint { api: AiApi::Ollama, url: server.base.clone(), model: model.into() };
    let pass = |id: u64, model: &str| Job::Ai {
        work: AiWork::Meaning { id, account: "a1".into(), endpoint: endpoint(model), key: None, model: format!("ollama {model}") },
    };
    p.submit(pass(1, "nomic-embed-text"));
    let seen = events_until(&p, "the pass ended", |s| pass_ended(s, 1).is_some());
    assert_eq!(pass_ended(&seen, 1), Some((2, 2, None)));
    let sent = server.seen();
    assert_eq!(sent.len(), 1, "both in one turn");
    assert!(sent[0].target.ends_with("/api/embed"));
    let texts: Vec<String> = sent[0].body["input"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
    assert!(texts.iter().all(|t| t.starts_with("search_document: Subject: ")), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("Body of storyboard.")), "the text the word index kept: {texts:?}");
    let m = mailcraft_store::search::Meanings::open(&store, "a1").unwrap();
    assert_eq!((m.len(), m.model()), (2, "ollama nomic-embed-text"));
    // Nothing new: nothing sent.
    p.submit(pass(2, "nomic-embed-text"));
    let seen = events_until(&p, "the second pass ended", |s| pass_ended(s, 2).is_some());
    assert_eq!(pass_ended(&seen, 2), Some((2, 2, None)));
    assert_eq!(server.seen().len(), 1);
    // Another model: all made again.
    p.submit(pass(3, "mxbai-embed-large"));
    let seen = events_until(&p, "the third pass ended", |s| pass_ended(s, 3).is_some());
    assert_eq!(pass_ended(&seen, 3), Some((2, 2, None)));
    assert_eq!(server.seen().len(), 2);
    let m = mailcraft_store::search::Meanings::open(&store, "a1").unwrap();
    assert_eq!((m.len(), m.model()), (2, "ollama mxbai-embed-large"));
    // A model that isn't there: said.
    server.then("404 Not Found", r#"{"error": "model 'gone' not found"}"#);
    p.submit(pass(4, "gone"));
    let seen = events_until(&p, "the fourth pass ended", |s| pass_ended(s, 4).is_some());
    assert!(pass_ended(&seen, 4).is_some_and(|(_, _, e)| e.is_some_and(|e| e.contains("not found"))), "{seen:?}");
    p.submit(Job::Remove { account: "a1".into() });
}

/// Found in review: a pass whose folder couldn't be read took its mail for gone. Its vectors,
/// more than a quarter of them, were let go, and the mail embedded again by the next pass. Only
/// a whole listing lets vectors go.
#[test]
fn a_meaning_pass_keeps_the_vectors_of_a_folder_it_couldnt_read() {
    use mailcraft_model::{Folder, MessageKey, Summary};
    use mailcraft_store::search::{Meanings, meaning_identity};
    let store = mailcraft_store::Store::failing();
    let folder = |path: &str| Folder { account: "a1".into(), path: path.into(), selectable: true, ..Default::default() };
    store.save_folders("a1", &[folder("INBOX"), folder("Plans")]).unwrap();
    let save = |path: &str, uids: std::ops::Range<u32>| {
        let key = |uid| MessageKey { account: "a1".into(), folder: path.into(), validity: 7, uid };
        let messages: Vec<Summary> = uids.map(|uid| Summary { key: key(uid), subject: format!("{path} {uid}"), ..Default::default() }).collect();
        let ids: Vec<u64> = messages.iter().map(|m| meaning_identity(&m.key, &m.message_id, m.size)).collect();
        let state =
            mailcraft_store::FolderState { validity: 7, uid_next: 9, messages: messages.into_iter().map(Into::into).collect(), ..Default::default() };
        store.save_folder("a1", path, &state).unwrap();
        (ids, store.body_path(&key(1)))
    };
    let (inbox, _) = save("INBOX", 1..2);
    let (plans, plans_body) = save("Plans", 1..4);
    let mut kept = Meanings::open(&store, "a1").unwrap();
    let model = "ollama nomic-embed-text";
    kept.add(&store, "a1", model, inbox.iter().chain(&plans).map(|id| (*id, vec![1, 2, 3])).collect()).unwrap();
    // Plans' list can't be read: its three messages of four look gone.
    let plans_dir = plans_body.parent().and_then(std::path::Path::parent).and_then(std::path::Path::file_name).unwrap();
    store.fail(Some(&format!("{}/state.json", plans_dir.to_string_lossy())), None);
    let server = ModelServer::start();
    let mut p = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let endpoint = AiEndpoint { api: AiApi::Ollama, url: server.base.clone(), model: "nomic-embed-text".into() };
    let pass = |id: u64| Job::Ai { work: AiWork::Meaning { id, account: "a1".into(), endpoint: endpoint.clone(), key: None, model: model.into() } };
    p.submit(pass(1));
    let seen = events_until(&p, "the pass ended", |s| pass_ended(s, 1).is_some());
    assert_eq!(pass_ended(&seen, 1).and_then(|(_, _, e)| e), None);
    assert_eq!(Meanings::open(&store, "a1").unwrap().len(), 4, "Plans' vectors kept");
    assert!(server.seen().is_empty(), "nothing embedded again");
    // Read whole, with Plans' mail gone: its vectors are let go.
    store.fail(None, None);
    save("Plans", 0..0);
    p.submit(pass(2));
    let seen = events_until(&p, "the second pass ended", |s| pass_ended(s, 2).is_some());
    assert_eq!(pass_ended(&seen, 2), Some((1, 1, None)));
    assert_eq!(Meanings::open(&store, "a1").unwrap().len(), 1);
}

/// A run may be cancelled while a browser is still answering discovery. Its connection
/// must close even while the action thread is blocked, and the other run must stay open.
#[test]
fn cancelling_a_browser_run_interrupts_only_its_socket() {
    use mailcraft_model::job::{BrowserAction, BrowserPaneAction, BrowserResult};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{SocketAddr, TcpStream};

    fn accept_discovery(listener: &TcpListener) -> TcpStream {
        let (socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut reader = BufReader::new(&socket);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
            line.clear();
        }
        socket
    }
    fn request(run: u64, id: u64, endpoint: SocketAddr, action: BrowserAction) -> Job {
        Job::Ai {
            work: AiWork::Browser {
                id,
                run,
                endpoint: mailcraft_model::job::BrowserTarget::Endpoint(endpoint),
                allowed: None,
                blocked: Vec::new(),
                keep_open: false,
                action,
                remaining_ms: 30_000,
            },
        }
    }

    let mut pool = Pool::new(crate::fake::store("cancel-script-browser"), Arc::new(MemoryCredentials::default()));
    let one = TcpListener::bind("127.0.0.1:0").unwrap();
    let two = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = one.local_addr().unwrap();
    pool.submit(request(1, 1, address, BrowserAction::Tabs {}));
    pool.submit(request(2, 2, two.local_addr().unwrap(), BrowserAction::Tabs {}));
    let mut first = accept_discovery(&one);
    let mut second = accept_discovery(&two);
    // Fill the remaining worker slots on actual sockets, then refuse only the excess page.
    let extra: Vec<_> = (3..=mailcraft_model::job::BROWSER_RUNS_MOST as u64)
        .map(|run| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            pool.submit(request(run, run + 10, listener.local_addr().unwrap(), BrowserAction::Tabs {}));
            (run, accept_discovery(&listener))
        })
        .collect();
    pool.submit(request(100, 100, address, BrowserAction::Tabs {}));
    let rejected = events_until(&pool, "browser limit", |events| {
        events.iter().any(|event| matches!(event, Event::Ai { done: AiDone::Browser { id: 100, .. } }))
    });
    assert!(
        rejected
            .iter()
            .any(|event| matches!(event,Event::Ai{done:AiDone::Browser{id:100,result:BrowserResult(Err(why))}} if why==BrowserResult::AT_CAPACITY))
    );
    // Discovery holds run 1 busy. Neither queued caller may be silently abandoned
    // when the person closes the page while both a frame and handoff are waiting.
    pool.submit(request(1, 3, address, BrowserAction::Pane { input: BrowserPaneAction::Frame }));
    pool.submit(request(1, 4, address, BrowserAction::RequestHandoff {}));
    pool.submit(Job::Ai { work: AiWork::CloseBrowser { run: 1 } });
    assert_eq!(first.read(&mut [0u8; 1]).unwrap(), 0, "the cancelled run's socket closed");
    // The released slot accepts a new page without displacing run 2 or the other chats.
    let retry = TcpListener::bind("127.0.0.1:0").unwrap();
    pool.submit(request(100, 101, retry.local_addr().unwrap(), BrowserAction::Tabs {}));
    let _retry = accept_discovery(&retry);
    pool.submit(Job::Ai { work: AiWork::CloseBrowser { run: 100 } });
    for (run, _) in extra {
        pool.submit(Job::Ai { work: AiWork::CloseBrowser { run } });
    }
    second.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    let seen = events_until(&pool, "active and queued browser requests to settle", |events| {
        (1..=4).all(|want| events.iter().any(|event| matches!(event, Event::Ai { done: AiDone::Browser { id,.. }} if *id == want)))
    });
    for want in [3, 4] {
        assert!(seen.iter().any(|e| matches!(e, Event::Ai { done: AiDone::Browser { id,result }} if *id == want
            && result.0.as_ref().is_err_and(|why| why == BrowserResult::SESSION_CLOSED))));
    }
    assert!(seen.iter().any(|e| matches!(e, Event::Ai { done: AiDone::Browser { id: 2,result }}
        if result.0.as_ref().is_err_and(|why| why.contains("did not return its debugging endpoint")))));
}

#[test]
fn checking_the_browsers_answers_each_local_one_and_starts_none() {
    use mailcraft_model::job::{BrowserReadiness, BrowserTarget};
    let mut p = Pool::new(crate::fake::store("ai-browser-check"), Arc::new(MemoryCredentials::default()));
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let targets = vec![BrowserTarget::Endpoint(closed), BrowserTarget::ChromeTab, BrowserTarget::Cef];
    p.submit(Job::Ai { work: AiWork::CheckBrowsers { id: 9, targets } });
    let seen = events_until(&p, "the browsers checked", |s| s.iter().any(|e| matches!(e, Event::Ai { done: AiDone::BrowsersChecked { id: 9, .. } })));
    let states = seen.iter().find_map(|e| match e {
        Event::Ai { done: AiDone::BrowsersChecked { id: 9, states } } => Some(states.clone()),
        _ => None,
    });
    assert_eq!(
        states,
        Some(vec![(BrowserTarget::Endpoint(closed), BrowserReadiness::NotAnswering), (BrowserTarget::Cef, BrowserReadiness::NotInstalled)])
    );
}

#[test]
fn a_browser_check_ends_at_its_deadline_when_an_endpoint_answers_a_byte_at_a_time() {
    use mailcraft_model::job::{BrowserReadiness, BrowserTarget};
    use std::io::Write;
    use std::time::{Duration, Instant};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    // A service that takes the connection, then answers a byte every 100 ms: each read is in
    // time, the whole answer never is.
    let server = std::thread::spawn(move || {
        let (probe, _) = listener.accept().unwrap();
        drop(probe);
        let (mut stream, _) = listener.accept().unwrap();
        for byte in b"HTTP/1.1 200 OK\r\nServer: slow\r\nX-Padding: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".iter() {
            if stream.write_all(&[*byte]).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let started = Instant::now();
    let targets = [BrowserTarget::Endpoint(address), BrowserTarget::Cef];
    let states = super::readiness::checked_within(&targets, Duration::from_millis(400));
    assert!(started.elapsed() < Duration::from_secs(2), "the check waited {:?}", started.elapsed());
    assert_eq!(states[0], (BrowserTarget::Endpoint(address), BrowserReadiness::NotAnswering), "{states:?}");
    server.join().unwrap();
}

/// A question kept to a JSON Schema, as a script's `ask(question, text, schema)` asks one: the
/// server is sent the schema as its structured output takes it, and its JSON comes back whole,
/// for the engine to read and check.
#[test]
fn a_question_kept_to_a_schema_sends_it_and_gets_its_json() {
    let server = ModelServer::start();
    let mut p = Pool::new(crate::fake::store("ai-answer-schema"), Arc::new(MemoryCredentials::default()));
    let schema =
        serde_json::json!({"type": "object", "properties": {"answer": {"type": "boolean"}}, "required": ["answer"], "additionalProperties": false});
    let said =
        serde_json::json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": "{\"answer\": true}"}, "finish_reason": "stop"}]});
    server.then("200 OK", &said.to_string());
    let endpoint = AiEndpoint { api: AiApi::OpenAi, url: server.base.clone(), model: "m".into() };
    let chat = AiChat { answer_schema: Some(schema.clone()), ..AiChat::ask("Answer with JSON", "Is it urgent?", 64) };
    p.submit(Job::Ai { work: AiWork::Ask { id: 1, endpoint, key: None, chat, stream: false } });
    let seen = events_until(&p, "the answer", |s| answer_to(s, 1).is_some());
    assert_eq!(answer_to(&seen, 1), Some(Ok("{\"answer\": true}".into())));
    let sent = server.seen();
    assert_eq!(sent[0].body["response_format"]["json_schema"]["schema"], schema, "{:?}", sent[0].body);
    assert_eq!(sent[0].body["response_format"]["json_schema"]["strict"], true);
}

/// A search goes with the key kept under its provider's own name, never another's: with none
/// kept, it says so and nothing is sent. A page off the public internet is refused, whatever
/// its link.
#[test]
fn the_web_takes_its_providers_own_key_and_public_pages_alone() {
    use mailcraft_model::{WebFetch, WebProvider, WebSearch};
    let creds = Arc::new(MemoryCredentials::default());
    // A model's key, kept under its profile's name, isn't one a search may send.
    creds.set_key("p1", "sk-model").unwrap();
    let mut p = Pool::new(crate::fake::store("ai-web"), creds);
    let search = WebSearch { provider: WebProvider::Tavily, query: "agenda".into(), count: 3 };
    p.submit(Job::Ai { work: AiWork::WebSearch { id: 1, search } });
    let fetch = WebFetch { url: "https://127.0.0.1:9/".into(), blocked: Vec::new() };
    p.submit(Job::Ai { work: AiWork::WebFetch { id: 2, fetch } });
    let seen = events_until(&p, "both answered", |s| {
        let came = |want: u64| {
            s.iter().any(|e| matches!(e, Event::Ai { done: AiDone::WebSearched { id, .. } | AiDone::WebFetched { id, .. } } if *id == want))
        };
        came(1) && came(2)
    });
    let searched = seen.iter().find_map(|e| match e {
        Event::Ai { done: AiDone::WebSearched { id: 1, result } } => Some(result.clone()),
        _ => None,
    });
    assert!(searched.is_some_and(|r| r.is_err_and(|e| e.contains("no key is kept for Tavily"))), "{seen:?}");
    let fetched = seen.iter().find_map(|e| match e {
        Event::Ai { done: AiDone::WebFetched { id: 2, result } } => Some(result.clone()),
        _ => None,
    });
    assert!(fetched.is_some_and(|r| r.is_err_and(|e| e.contains("only addresses on the internet"))), "{seen:?}");
}
