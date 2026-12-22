//! Chrome's socket, with the test playing MailCraft's host on the other end of a socket pair.
use super::wire::{LINE_MOST, Lines, Read};
use super::*;
use crate::data_files::scratch::scratch;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};

/// How long a wait here goes on before it fails its test: never a measure, only what ends a
/// test that would hang (five seconds ran out on a busy computer).
const WAIT: Duration = crate::fakes::waiting::DEADLINE;

/// What the sink says, each with the account it was for.
type Events = mpsc::Receiver<(Event, Option<crate::worker::lives::Life>)>;

fn sink() -> (Sink, Events) {
    let (tx, rx) = mpsc::channel();
    (Sink { tx, wake: Arc::new(Mutex::new(None)), life: None }, rx)
}

/// The next of `rx`'s Chrome events.
fn next(rx: &Events) -> AiDone {
    match rx.recv_timeout(WAIT).unwrap().0 {
        Event::Ai { done } => done,
        other => panic!("not Chrome's: {other:?}"),
    }
}

/// The host's end of a connection MailCraft serves for `tabs`.
fn host(tabs: &ChromeTabs, sink: &Sink) -> (UnixStream, BufReader<UnixStream>) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    lock(&tabs.state).open += 1;
    let (state, sink) = (Arc::downgrade(&tabs.state), sink.clone());
    std::thread::spawn(move || conn::serve(ours, state, sink));
    theirs.set_read_timeout(Some(WAIT)).unwrap();
    let reader = BufReader::new(theirs.try_clone().unwrap());
    (theirs, reader)
}

fn say(stream: &mut UnixStream, value: Value) {
    writeln!(stream, "{value}").unwrap();
}

fn heard(reader: &mut BufReader<UnixStream>) -> Value {
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or(Value::Null)
}

/// The host says hello and is asked about: the request's id.
fn hello(tabs: &ChromeTabs, sink: &Sink, rx: &Events) -> (UnixStream, BufReader<UnixStream>, u64) {
    let (mut stream, mut reader) = host(tabs, sink);
    say(&mut stream, json!({"type":"hello","profile":"Work"}));
    let AiDone::ChromeAsked { request, profile } = next(rx) else { panic!("asked") };
    assert_eq!(profile, "Work");
    assert_eq!(heard(&mut reader), json!({"type":"asked"}));
    (stream, reader, request)
}

#[test]
fn only_this_users_mailcraft_host_may_connect() {
    let dir = scratch("cp");
    let host = dir.join("mailcraft-chrome-host");
    std::fs::write(&host, b"host").unwrap();
    std::os::unix::fs::symlink(&host, dir.join("linked")).unwrap();
    let other = dir.join("other");
    std::fs::write(&other, b"other").unwrap();
    let hosts = vec![host.clone(), dir.join("missing")];
    let peer = |uid: Option<u32>, exe: Option<&Path>| peer::Facts { uid, exe: exe.map(Path::to_path_buf) };
    assert!(peer::allowed(&peer(Some(501), Some(&host)), 501, &hosts));
    assert!(peer::allowed(&peer(Some(501), Some(&dir.join("linked"))), 501, &hosts), "the file itself is compared");
    assert!(!peer::allowed(&peer(Some(502), Some(&host)), 501, &hosts), "another user");
    assert!(!peer::allowed(&peer(None, Some(&host)), 501, &hosts), "a user the system didn't say");
    assert!(!peer::allowed(&peer(Some(501), Some(&other)), 501, &hosts), "another program");
    assert!(!peer::allowed(&peer(Some(501), None), 501, &hosts), "a program the system didn't say");
    assert!(!peer::allowed(&peer(Some(501), Some(&host)), 501, &[]), "no host known");
    // This test's own process is none of MailCraft's hosts.
    let (a, _b) = UnixStream::pair().unwrap();
    let me = peer::facts(&a);
    assert_eq!(me.uid, Some(nix::unistd::geteuid().as_raw()));
    assert_eq!(me.exe.as_deref().map(std::fs::canonicalize).transpose().unwrap(), Some(std::env::current_exe().unwrap().canonicalize().unwrap()));
    assert!(!peer::allowed(&me, nix::unistd::geteuid().as_raw(), &hosts));
}

#[test]
fn the_socket_folder_is_this_users_alone_and_a_stale_socket_is_replaced() {
    let data = scratch("cd");
    let folder = door::folder(&data).unwrap();
    assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(std::fs::metadata(door::folder(&data).unwrap()).unwrap().permissions().mode() & 0o777, 0o700, "made private again");
    let path = folder.join(door::SOCKET);
    drop(UnixListener::bind(&path).unwrap());
    assert!(path.exists(), "a socket left by a MailCraft that didn't close cleanly");
    let live = door::bind(&path).expect("the stale socket is replaced");
    assert_eq!(door::bind(&path).unwrap_err().kind(), std::io::ErrorKind::AddrInUse, "a live one is left alone");
    drop(live);
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, b"not a socket").unwrap();
    assert!(door::bind(&path).is_err(), "anything else is left alone");
    let linked = scratch("cl");
    std::os::unix::fs::symlink(&data, linked.join(door::FOLDER)).unwrap();
    assert!(door::folder(&linked).is_err(), "never a link");
}

#[test]
fn the_door_opens_in_the_data_folder_and_its_socket_goes_with_it() {
    let data = scratch("co");
    let (sink, _rx) = sink();
    let mut tabs = ChromeTabs::default();
    tabs.listen(&sink, &data, vec![]).unwrap();
    let path = data.join(door::FOLDER).join(door::SOCKET);
    assert_eq!(path, super::super::chrome_socket(&data), "where the host looks");
    let mut stranger = UnixStream::connect(&path).unwrap();
    stranger.set_read_timeout(Some(WAIT)).unwrap();
    let _ = writeln!(stranger, "{}", json!({"type":"hello"}));
    assert_eq!(std::io::Read::read(&mut stranger, &mut [0; 1]).unwrap_or(0), 0, "not MailCraft's host: closed unread");
    assert!(lock(&tabs.state).asking.is_none());
    drop(tabs);
    assert!(!path.exists());
}

#[test]
fn an_oversized_line_or_junk_ends_the_connection() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    ours.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut lines = Lines::new(ours, 64);
    theirs.write_all(&[b'a'; 40]).unwrap();
    assert!(matches!(lines.next(), Read::Idle), "part of a line waits for the rest");
    theirs.write_all(&[b'a'; 40]).unwrap();
    assert!(matches!(lines.next(), Read::Closed), "past the most a line may be");
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let mut lines = Lines::new(ours, LINE_MOST);
    theirs.write_all(b"{not json}\n").unwrap();
    assert!(matches!(lines.next(), Read::Closed));
    // Junk for a hello, then a reply no action asked for.
    let (sink, rx) = sink();
    let tabs = ChromeTabs::default();
    let (mut stream, mut reader) = host(&tabs, &sink);
    say(&mut stream, json!({"type":"claim"}));
    assert_eq!(heard(&mut reader), Value::Null, "closed");
    let (mut stream, mut reader, request) = hello(&tabs, &sink, &rx);
    say(&mut stream, json!({"type":"reply","id":1,"ok":true,"result":"unasked"}));
    assert_eq!(next(&rx), AiDone::ChromeAskEnded { request });
    assert_eq!(heard(&mut reader), Value::Null);
}

#[test]
fn allowed_the_connection_is_the_chats_and_carries_its_actions() {
    let (sink, rx) = sink();
    let tabs = ChromeTabs::default();
    let (mut stream, mut reader, request) = hello(&tabs, &sink, &rx);
    tabs.accept(&sink, request + 1, 7, "Wrong".into());
    assert_eq!(next(&rx), AiDone::ChromeConnection { binding: 7, connected: false }, "not the request asked");
    tabs.accept(&sink, request, 7, "Shopping".into());
    assert_eq!(heard(&mut reader), json!({"type":"attached","chat":"Shopping"}));
    assert_eq!(next(&rx), AiDone::ChromeConnection { binding: 7, connected: true });
    let read = ChromeOp::ReadTitle { tab: 3, host: "shop.example".into() };
    tabs.action(&sink, 40, 7, read.clone(), BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 5_000);
    let asked = heard(&mut reader);
    assert_eq!((asked["type"].clone(), asked["op"]["op"].clone()), (json!("action"), json!("read_title")));
    tabs.action(&sink, 41, 7, read.clone(), BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 5_000);
    let AiDone::Browser { id: 41, result } = next(&rx) else { panic!("one at a time") };
    assert!(result.0.is_err());
    say(&mut stream, json!({"type":"reply","id":asked["id"],"ok":true,"result":"Your cart"}));
    assert_eq!(next(&rx), AiDone::Browser { id: 40, result: BrowserResult(Ok(json!("Your cart"))) });
    say(&mut stream, json!({"type":"reply","id":asked["id"],"ok":true,"result":"late"}));
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "a reply after its action stopped waiting is let go");
    let blocked = BrowserNetworkPolicy { allowed: None, blocked: vec!["shop.example".into()] };
    tabs.action(&sink, 42, 7, read, blocked, ChromeFormPolicy::default(), 5_000);
    let AiDone::Browser { id: 42, result } = next(&rx) else { panic!("refused here") };
    assert!(result.0.is_err());
    tabs.label(7, "Elsewhere".into());
    assert_eq!(heard(&mut reader), json!({"type":"attached","chat":"Elsewhere"}));
    tabs.disconnect(7);
    assert_eq!(heard(&mut reader), json!({"type":"ended","reason":"disconnected"}));
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "MailCraft ended it: nothing more to tell");
}

#[test]
fn chrome_closing_an_allowed_connection_ends_it_in_the_chat() {
    let (sink, rx) = sink();
    let tabs = ChromeTabs::default();
    let (stream, reader, request) = hello(&tabs, &sink, &rx);
    tabs.accept(&sink, request, 9, "Chat".into());
    assert_eq!(next(&rx), AiDone::ChromeConnection { binding: 9, connected: true });
    tabs.action(&sink, 50, 9, ChromeOp::ListTabs {}, BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 5_000);
    drop((stream, reader));
    let mut done = [next(&rx), next(&rx)];
    done.sort_by_key(|d| format!("{d:?}"));
    assert!(done.contains(&AiDone::ChromeConnection { binding: 9, connected: false }));
    assert!(done.iter().any(|d| matches!(d, AiDone::Browser { id: 50, result } if result.0.is_err())));
}

#[test]
fn denied_replaced_and_expired_requests_end_with_why() {
    let (sink, rx) = sink();
    let tabs = ChromeTabs::default();
    let (_first, mut first_reader, first) = hello(&tabs, &sink, &rx);
    let (_s, mut second_reader) = host(&tabs, &sink);
    let mut second = _s.try_clone().unwrap();
    say(&mut second, json!({"type":"hello","profile":"\u{7}bell"}));
    assert_eq!(next(&rx), AiDone::ChromeAskEnded { request: first });
    let AiDone::ChromeAsked { request, profile } = next(&rx) else { panic!("asked") };
    assert_eq!(profile, "Chrome", "a name that isn't one line is Chrome's");
    assert_eq!(heard(&mut first_reader), json!({"type":"ended","reason":"replaced"}));
    assert_eq!(heard(&mut second_reader), json!({"type":"asked"}));
    tabs.refuse(request);
    assert_eq!(heard(&mut second_reader), json!({"type":"ended","reason":"denied"}));
    tabs.accept(&sink, request, 3, "Too late".into());
    assert_eq!(next(&rx), AiDone::ChromeConnection { binding: 3, connected: false });
    lock(&tabs.state).ask_for = Duration::from_millis(50);
    let (_third, mut third_reader, third) = hello(&tabs, &sink, &rx);
    assert_eq!(heard(&mut third_reader), json!({"type":"ended","reason":"expired"}));
    assert_eq!(next(&rx), AiDone::ChromeAskEnded { request: third });
}

/// Whoever ends a connection says why while the requests are still locked, so the connection's
/// own thread, finding it no longer wanted and reaching its end first, tells the host that
/// reason. With another project's tests running beside these, a denied request's host was
/// closed on with no word, a moment before "denied" would have been written.
#[test]
fn a_connection_reaching_its_end_first_still_says_why() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    theirs.set_read_timeout(Some(WAIT)).unwrap();
    let mut reader = BufReader::new(theirs);
    let conn = Conn::new(&ours).unwrap();
    conn.leaving("denied");
    // Its own thread first, then the one who ended it.
    conn.finish();
    conn.end("denied");
    assert_eq!(heard(&mut reader), json!({"type":"ended","reason":"denied"}));
    assert_eq!(heard(&mut reader), Value::Null, "said once, then closed");
    // One that ended by itself is closed, with nothing said.
    let (ours, theirs) = UnixStream::pair().unwrap();
    theirs.set_read_timeout(Some(WAIT)).unwrap();
    Conn::new(&ours).unwrap().finish();
    assert_eq!(heard(&mut BufReader::new(theirs)), Value::Null);
}

#[test]
fn files_go_both_ways_within_their_sizes() {
    let (sink, rx) = sink();
    let tabs = ChromeTabs::default();
    let (mut stream, mut reader, request) = hello(&tabs, &sink, &rx);
    tabs.accept(&sink, request, 4, "Files".into());
    assert_eq!(heard(&mut reader), json!({"type":"attached","chat":"Files"}));
    assert_eq!(next(&rx), AiDone::ChromeConnection { binding: 4, connected: true });
    // An upload far past what a page's text needs goes out whole.
    let data = "QUJD".repeat(300 * 1024);
    let upload = ChromeOp::Upload {
        tab: 3,
        host: "shop.example".into(),
        selector: "input[type=file]".into(),
        name: "a.txt".into(),
        mime: "text/plain".into(),
        data: data.clone(),
        drop: false,
    };
    tabs.action(&sink, 60, 4, upload, BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 5_000);
    let asked = heard(&mut reader);
    assert_eq!(asked["op"]["data"].as_str().map(str::len), Some(data.len()));
    say(&mut stream, json!({"type":"reply","id":asked["id"],"ok":true,"result":true}));
    assert_eq!(next(&rx), AiDone::Browser { id: 60, result: BrowserResult(Ok(json!(true))) });
    // A downloaded file's bytes come back whole too.
    let download = ChromeOp::Download { tab: 3, host: "shop.example".into(), selector: Some("a".into()), url: None };
    tabs.action(&sink, 61, 4, download, BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 5_000);
    let asked = heard(&mut reader);
    let file = json!({"name":"big.bin","mime":"application/octet-stream","size":data.len() / 4 * 3,"data":data,"left":false});
    say(&mut stream, json!({"type":"reply","id":asked["id"],"ok":true,"result":file}));
    assert_eq!(next(&rx), AiDone::Browser { id: 61, result: BrowserResult(Ok(file)) });
}

/// The page map's operations go to the host as they are; a page's answer past what one of
/// Chrome's messages can carry is refused, where a file's comes whole.
#[test]
fn a_page_maps_answer_is_held_to_its_size() {
    let (sink, rx) = sink();
    let tabs = ChromeTabs::default();
    let (mut stream, mut reader, request) = hello(&tabs, &sink, &rx);
    tabs.accept(&sink, request, 5, "Map".into());
    assert_eq!(heard(&mut reader), json!({"type":"attached","chat":"Map"}));
    assert_eq!(next(&rx), AiDone::ChromeConnection { binding: 5, connected: true });
    let snapshot =
        ChromeOp::Snapshot { tab: 3, host: "shop.example".into(), mode: mailcraft_model::job::ChromeMapMode::Interactive, within: None, most: None };
    tabs.action(&sink, 70, 5, snapshot.clone(), BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 5_000);
    let asked = heard(&mut reader);
    assert_eq!(asked["op"], json!({"op":"snapshot","tab":3,"host":"shop.example"}));
    let map = json!({"items":[{"ref":"e1","role":"row","name":"Zoe: invoice"}]});
    say(&mut stream, json!({"type":"reply","id":asked["id"],"ok":true,"result":map}));
    assert_eq!(next(&rx), AiDone::Browser { id: 70, result: BrowserResult(Ok(map)) });
    tabs.action(&sink, 71, 5, snapshot, BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 5_000);
    let asked = heard(&mut reader);
    let huge = json!({"items":[{"name":"a".repeat(PAGE_ANSWER_MOST)}]});
    say(&mut stream, json!({"type":"reply","id":asked["id"],"ok":true,"result":huge}));
    let AiDone::Browser { id: 71, result } = next(&rx) else { panic!("answered") };
    assert!(result.0.unwrap_err().contains("larger than MailCraft takes"));
    let click = ChromeOp::Click { tab: 3, host: "shop.example".into(), target: mailcraft_model::job::ChromeTarget::reference("e1") };
    tabs.action(&sink, 72, 5, click, BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 5_000);
    assert_eq!(heard(&mut reader)["op"], json!({"op":"click","tab":3,"host":"shop.example","target":{"ref":"e1"}}));
}

/// The form policy goes with each action as the engine gave it: what a submission may do, and
/// the chat's approved sites a form may send to.
#[test]
fn an_actions_form_policy_reaches_the_host() {
    use mailcraft_model::job::ChromeSubmit;
    let (sink, rx) = sink();
    let tabs = ChromeTabs::default();
    let (mut stream, mut reader, request) = hello(&tabs, &sink, &rx);
    tabs.accept(&sink, request, 6, "Forms".into());
    assert_eq!(heard(&mut reader), json!({"type":"attached","chat":"Forms"}));
    assert_eq!(next(&rx), AiDone::ChromeConnection { binding: 6, connected: true });
    let click = ChromeOp::Click { tab: 3, host: "shop.example".into(), target: mailcraft_model::job::ChromeTarget::reference("e2") };
    for (submit, said) in [(ChromeSubmit::Allow, "allow"), (ChromeSubmit::Ask, "ask"), (ChromeSubmit::Off, "off")] {
        let forms = ChromeFormPolicy { submit, sites: vec!["shop.example".into(), "pay.example".into()] };
        tabs.action(&sink, 80, 6, click.clone(), BrowserNetworkPolicy::default(), forms, 5_000);
        let asked = heard(&mut reader);
        assert_eq!(asked["forms"], json!({"submit": said, "sites": ["shop.example", "pay.example"]}), "{asked}");
        say(&mut stream, json!({"type":"reply","id":asked["id"],"ok":true,"result":{"done":"click"}}));
        assert_eq!(next(&rx), AiDone::Browser { id: 80, result: BrowserResult(Ok(json!({"done":"click"}))) });
    }
    tabs.action(&sink, 81, 6, click, BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 5_000);
    assert_eq!(heard(&mut reader)["forms"], json!({"submit": "off"}), "none said: off");
}

/// An action Chrome doesn't answer within its time is said so, in the words the chat asks again
/// by, and the host is told to let it go: the next action is taken, and a late answer isn't.
#[test]
fn an_action_not_answered_in_time_is_given_up_and_the_host_told() {
    let (sink, rx) = sink();
    let tabs = ChromeTabs::default();
    let (mut stream, mut reader, request) = hello(&tabs, &sink, &rx);
    tabs.accept(&sink, request, 8, "Slow".into());
    assert_eq!(heard(&mut reader), json!({"type":"attached","chat":"Slow"}));
    assert_eq!(next(&rx), AiDone::ChromeConnection { binding: 8, connected: true });
    let read = ChromeOp::ReadTitle { tab: 3, host: "shop.example".into() };
    tabs.action(&sink, 90, 8, read.clone(), BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 50);
    let first = heard(&mut reader);
    assert_eq!(first["type"], "action");
    assert_eq!(next(&rx), AiDone::Browser { id: 90, result: BrowserResult(Err(CHROME_NO_ANSWER.into())) });
    assert_eq!(heard(&mut reader), json!({"type":"forget","id":first["id"]}));
    tabs.action(&sink, 91, 8, read, BrowserNetworkPolicy::default(), ChromeFormPolicy::default(), 5_000);
    let again = heard(&mut reader);
    assert_eq!((again["type"].clone(), again["op"]["op"].clone()), (json!("action"), json!("read_title")), "asked again: {again}");
    say(&mut stream, json!({"type":"reply","id":first["id"],"ok":true,"result":"late"}));
    say(&mut stream, json!({"type":"reply","id":again["id"],"ok":true,"result":"Your cart"}));
    assert_eq!(next(&rx), AiDone::Browser { id: 91, result: BrowserResult(Ok(json!("Your cart"))) }, "the late answer is let go");
}
