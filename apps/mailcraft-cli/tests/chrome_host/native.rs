//! Run the native executable over Chrome's actual wire protocol, the test playing MailCraft on
//! the socket in its data folder (`MAILCRAFT_DATA`).
#![cfg(unix)]
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

const BIN: &str = env!("CARGO_BIN_EXE_mailcraft-chrome-host");
const EXTENSION: &str = "chrome-extension://hecenaaoaagpildnabfcooodpdogbbad/";
const SITE: &str = "site.example";
/// How long a wait for the host goes on before it fails the test: a guard against hanging, never
/// a measure. Every wait is for something to happen (an answer, the host ending, a line), and
/// returns as soon as it does; what must not happen is looked at once it's known done, never by
/// waiting this long. The first wait includes starting the host, which took over 4 s with four
/// test runs at once (macOS also looks over a newly built program the first time it starts).
const LIMIT: Duration = Duration::from_secs(120);

/// A data folder of its own for a test, short enough for a socket's name.
fn data(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mc-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// MailCraft listening in data folder `data`, its socket's folder this user's alone.
fn mailcraft(data: &std::path::Path) -> UnixListener {
    let folder = data.join("chrome");
    fs::create_dir(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    UnixListener::bind(folder.join("chrome.sock")).unwrap()
}

struct Port {
    child: Child,
    input: Option<ChildStdin>,
    replies: Receiver<Value>,
}

impl Port {
    fn start(data: &std::path::Path) -> Self {
        let mut child = Command::new(BIN).arg(EXTENSION).env("MAILCRAFT_DATA", data).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let input = child.stdin.take();
        let mut out = child.stdout.take().unwrap();
        let (send, replies) = mpsc::channel();
        std::thread::spawn(move || {
            let mut header = [0; 4];
            while out.read_exact(&mut header).is_ok() {
                let len = u32::from_ne_bytes(header) as usize;
                if len > 1024 * 1024 {
                    break;
                }
                let mut body = vec![0; len];
                if out.read_exact(&mut body).is_err() {
                    break;
                }
                let v: Value = serde_json::from_slice(&body).unwrap();
                if send.send(v).is_err() {
                    break;
                }
            }
        });
        Self { child, input, replies }
    }

    fn send(&mut self, v: Value) {
        let data = serde_json::to_vec(&v).unwrap();
        let input = self.input.as_mut().unwrap();
        input.write_all(&(data.len() as u32).to_ne_bytes()).unwrap();
        input.write_all(&data).unwrap();
        input.flush().unwrap();
    }
    fn next(&self) -> Value {
        self.replies.recv_timeout(LIMIT).unwrap()
    }
    fn exited(&mut self) {
        let end = Instant::now() + LIMIT;
        while self.child.try_wait().unwrap().is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(self.child.try_wait().unwrap().is_some());
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        self.input.take();
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

/// MailCraft's end of the host's connection.
struct Host {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
}

impl Host {
    /// The host's connection to `listener`, its hello read.
    fn hello(listener: &UnixListener) -> (Self, Value) {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        let mut host = Host { reader: BufReader::new(stream.try_clone().unwrap()), stream };
        let hello = host.heard();
        (host, hello)
    }
    fn say(&mut self, v: Value) {
        writeln!(self.stream, "{v}").unwrap();
    }
    fn heard(&mut self) -> Value {
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or(Value::Null)
    }
}

/// Chrome connected through the host to MailCraft, allowed in chat "My sample chat".
fn allowed(name: &str) -> (PathBuf, UnixListener, Port, Host) {
    let data = data(name);
    let listener = mailcraft(&data);
    let mut chrome = Port::start(&data);
    chrome.send(json!({"type":"connect"}));
    let (mut host, hello) = Host::hello(&listener);
    assert_eq!(hello, json!({"type":"hello","profile":"Chrome"}));
    host.say(json!({"type":"asked"}));
    assert_eq!(chrome.next(), json!({"type":"asked"}));
    host.say(json!({"type":"attached","chat":"My sample chat"}));
    assert_eq!(chrome.next(), json!({"type":"attached","chat":"My sample chat"}));
    (data, listener, chrome, host)
}

fn read_action(id: u64) -> Value {
    json!({"type":"action","id":id,"op":{"op":"read_title","tab":17,"host":SITE},"allowed":null,"blocked":[]})
}

#[test]
fn the_host_connects_to_mailcraft_says_hello_and_carries_actions_once_allowed() {
    let (data, _listener, mut chrome, mut host) = allowed("ch-act");
    let refused = |host: &mut Host, call: Value| {
        host.say(call);
        let r = host.heard();
        assert_eq!((r["type"].clone(), r["ok"].clone()), (json!("reply"), json!(false)), "{r}");
    };
    let mut call = read_action(1);
    call["allowed"] = json!(["other.example"]);
    refused(&mut host, call);
    let mut call = read_action(2);
    call["blocked"] = json!(["site.example"]);
    refused(&mut host, call);
    for op in [
        json!({"op":"read_value","tab":17,"host":SITE,"selector":"input"}),
        json!({"op":"evaluate","tab":17,"host":SITE,"expression":"1"}),
        json!({"op":"read_title","tab":17}),
        json!({"op":"read_title","tab":0,"host":SITE}),
        json!({"op":"navigate","tab":17,"host":SITE,"url":"http://site.example/path"}),
        json!({"op":"open_tab","url":"https://someone@site.example/"}),
    ] {
        let mut call = read_action(3);
        call["op"] = op;
        refused(&mut host, call);
    }
    // Where it goes is held to the policy as the tab's own site is.
    let mut elsewhere = read_action(4);
    elsewhere["op"] = json!({"op":"navigate","tab":17,"host":SITE,"url":"https://blocked.example/"});
    elsewhere["blocked"] = json!(["blocked.example"]);
    refused(&mut host, elsewhere);
    host.say(read_action(10));
    let action = chrome.next();
    assert_eq!(action["type"], "action");
    assert_eq!(action["op"], json!({"op":"read_title","tab":17,"host":SITE}));
    refused(&mut host, read_action(11));
    chrome.send(json!({"type":"reply","id":action["id"],"ok":true,"result":"local fixture"}));
    assert_eq!(host.heard(), json!({"type":"reply","id":10,"ok":true,"result":"local fixture"}));
    host.say(read_action(12));
    let action = chrome.next();
    chrome.send(json!({"type":"reply","id":action["id"],"ok":false,"reason":"paused","error":"sensitive exception"}));
    let paused = host.heard();
    assert_eq!((paused["id"].clone(), paused["ok"].clone()), (json!(12), json!(false)));
    assert!(paused["error"].as_str().unwrap().contains("return control") && !paused.to_string().contains("sensitive"));
    host.say(json!({"type":"attached","chat":"Another sample chat"}));
    assert_eq!(chrome.next(), json!({"type":"attached","chat":"Another sample chat"}), "moved to another chat");
    host.say(json!({"type":"ended","reason":"disconnected"}));
    assert_eq!(chrome.next(), json!({"type":"disconnected","reason":"disconnected"}));
    chrome.exited();
    fs::remove_dir_all(data).unwrap();
}

#[test]
fn without_mailcraft_listening_chrome_is_told_to_open_it() {
    let empty = data("ch-none");
    let mut chrome = Port::start(&empty);
    chrome.send(json!({"type":"connect"}));
    assert_eq!(chrome.next(), json!({"type":"disconnected","reason":"not-running"}));
    chrome.exited();
    // A socket in a folder others may enter isn't MailCraft's.
    let open = data("ch-open");
    let listener = mailcraft(&open);
    fs::set_permissions(open.join("chrome"), fs::Permissions::from_mode(0o755)).unwrap();
    let mut chrome = Port::start(&open);
    chrome.send(json!({"type":"connect","profile":"Work"}));
    assert_eq!(chrome.next(), json!({"type":"disconnected","reason":"not-running"}));
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err(), "never reached");
    chrome.exited();
    fs::remove_dir_all(empty).unwrap();
    fs::remove_dir_all(open).unwrap();
}

#[test]
fn mailcraft_ending_the_request_tells_chrome_why() {
    for (said, told) in [("denied", "denied"), ("expired", "expired"), ("replaced", "replaced"), ("something else", "closed")] {
        let data = data("ch-end");
        let listener = mailcraft(&data);
        let mut chrome = Port::start(&data);
        chrome.send(json!({"type":"connect","profile":"Work"}));
        let (mut host, hello) = Host::hello(&listener);
        assert_eq!(hello["profile"], "Work", "the profile's name, when the extension gives one");
        host.say(json!({"type":"ended","reason":said}));
        assert_eq!(chrome.next(), json!({"type":"disconnected","reason":told}));
        chrome.exited();
        fs::remove_dir_all(data).unwrap();
    }
}

#[test]
fn chrome_disconnecting_closes_mailcrafts_socket_and_junk_ends_it() {
    let (data, _listener, mut chrome, mut host) = allowed("ch-gone");
    host.say(read_action(1));
    let _ = chrome.next();
    chrome.send(json!({"type":"disconnect"}));
    assert_eq!(host.heard(), Value::Null, "MailCraft's socket closed, nothing answered");
    assert_eq!(chrome.next(), json!({"type":"disconnected","reason":"disconnected"}));
    chrome.exited();
    fs::remove_dir_all(data).unwrap();
    for junk in [json!({"type":"claim","code":"x"}), json!({"type":"action","op":{"op":"list_tabs"}})] {
        let (data, _listener, mut chrome, mut host) = allowed("ch-junk");
        host.say(junk);
        assert_eq!(chrome.next(), json!({"type":"disconnected","reason":"closed"}));
        chrome.exited();
        fs::remove_dir_all(data).unwrap();
    }
    // A line past the most MailCraft may send (a 20 MB upload in base64) ends it too.
    let (data, _listener, mut chrome, mut host) = allowed("ch-long");
    let _ = host.stream.write_all(&vec![b'a'; 29 << 20]);
    assert_eq!(chrome.next(), json!({"type":"disconnected","reason":"closed"}));
    chrome.exited();
    fs::remove_dir_all(data).unwrap();
    // A reply Chrome was never asked for ends it.
    let (data, _listener, mut chrome, mut host) = allowed("ch-stray");
    chrome.send(json!({"type":"reply","id":999,"ok":true,"result":"stale"}));
    assert_eq!(chrome.next(), json!({"type":"disconnected","reason":"closed"}));
    assert_eq!(host.heard(), Value::Null);
    chrome.exited();
    fs::remove_dir_all(data).unwrap();
}

#[test]
fn only_the_registered_extension_can_connect_its_chrome_profile() {
    let empty = data("ch-origin");
    for origin in ["", "chrome-extension://hecenaaoaagpildnabfcooodpdogbbad.evil/", "chrome-extension://hecenaaoaagpildnabfcooodpdogbbae/"] {
        let status = Command::new(BIN).arg(origin).stdin(Stdio::null()).stdout(Stdio::null()).status().unwrap();
        assert!(!status.success());
    }
    // The old pairing offer, and anything else that isn't the profile's own Connect.
    for first in [json!({"type":"offer"}), json!({"type":"claim"}), json!("connect")] {
        let mut chrome = Port::start(&empty);
        chrome.send(first);
        chrome.exited();
        assert!(chrome.replies.try_recv().is_err());
    }
    fs::remove_dir_all(empty).unwrap();
}

#[test]
fn explicit_registration_is_idempotent_and_preserves_other_registrations() {
    let profile = std::env::temp_dir().join(format!("mailcraft-native-host-test-{}", std::process::id()));
    fs::create_dir(&profile).unwrap();
    let register = || Command::new(BIN).arg("--register-profile").arg(&profile).status().unwrap();
    assert!(register().success());
    assert!(register().success());
    let manifest = profile.join("NativeMessagingHosts/org.mailcraft.chrome_tab.json");
    let data: Value = serde_json::from_reader(fs::File::open(&manifest).unwrap()).unwrap();
    assert_eq!(data["allowed_origins"], json!([EXTENSION]));
    assert_eq!(data["type"], "stdio");
    assert_eq!(data["path"].as_str().unwrap(), fs::canonicalize(BIN).unwrap().to_str().unwrap());
    fs::write(&manifest, b"existing host").unwrap();
    assert!(!register().success());
    assert_eq!(fs::read(&manifest).unwrap(), b"existing host");
    fs::remove_dir_all(&profile).unwrap();
}

#[test]
fn an_upload_reaches_chrome_in_parts_and_a_download_is_read_then_deleted_in_chrome() {
    let (data, _listener, mut chrome, mut host) = allowed("ch-files");
    let bytes = "QUJD".repeat(200 * 1024);
    host.say(json!({"type":"action","id":1,"allowed":null,"blocked":[],"op":{
        "op":"upload","tab":17,"host":SITE,"selector":"input[type=file]","name":"a.txt","mime":"text/plain","data":bytes}}));
    let (first, second, action) = (chrome.next(), chrome.next(), chrome.next());
    assert_eq!((first["type"].clone(), first["parts"].clone(), second["part"].clone()), (json!("file"), json!(2), json!(1)));
    assert_eq!(format!("{}{}", first["data"].as_str().unwrap(), second["data"].as_str().unwrap()), bytes);
    assert_eq!((action["type"].clone(), action["id"].clone(), action["op"]["name"].clone()), (json!("action"), first["id"].clone(), json!("a.txt")));
    assert!(action["op"].get("data").is_none(), "the bytes went before it, in parts");
    chrome.send(json!({"type":"reply","id":action["id"],"ok":true,"result":true}));
    assert_eq!(host.heard(), json!({"type":"reply","id":1,"ok":true,"result":true}));
    // A download: the file Chrome saved is read, Chrome deletes it, then MailCraft gets it.
    let saved = data.join("invoice.pdf");
    fs::write(&saved, b"%PDF fixture").unwrap();
    host.say(json!({"type":"action","id":2,"allowed":null,"blocked":[],"op":{"op":"download","tab":17,"host":SITE,"selector":"a.invoice"}}));
    let action = chrome.next();
    assert_eq!(action["op"]["op"], "download");
    chrome.send(json!({"type":"reply","id":action["id"],"ok":true,"result":{"path":saved,"name":"invoice.pdf","mime":"application/pdf"}}));
    assert_eq!(chrome.next(), json!({"type":"collected","id":action["id"]}));
    chrome.send(json!({"type":"removed","id":action["id"],"ok":true}));
    let got = host.heard();
    assert_eq!(got["result"], json!({"name":"invoice.pdf","mime":"application/pdf","size":12,"data":"JVBERiBmaXh0dXJl","left":false}));
    // Chrome refusing one says why, in MailCraft's words.
    host.say(
        json!({"type":"action","id":3,"allowed":null,"blocked":[],"op":{"op":"download","tab":17,"host":SITE,"url":"https://site.example/big.bin"}}),
    );
    let action = chrome.next();
    chrome.send(json!({"type":"reply","id":action["id"],"ok":false,"reason":"too_large","error":"sensitive"}));
    let refused = host.heard();
    assert!(refused["error"].as_str().unwrap().contains("over 25 MB") && !refused.to_string().contains("sensitive"), "{refused}");
    // An address on another site than the tab's is never downloaded.
    host.say(json!({"type":"action","id":4,"allowed":null,"blocked":[],"op":{"op":"download","tab":17,"host":SITE,"url":"https://other.example/x"}}));
    assert_eq!(host.heard()["ok"], false);
    host.say(json!({"type":"ended","reason":"disconnected"}));
    assert_eq!(chrome.next()["type"], "disconnected");
    chrome.exited();
    fs::remove_dir_all(data).unwrap();
}

/// The page map's operations go to Chrome as MailCraft sent them, only within their bounds; what
/// Chrome says of an element that's stale, absent, hidden or covered reaches MailCraft in its own
/// words, never the page's; several matches come back named, as a result.
#[test]
fn the_page_maps_operations_and_their_refusals_cross_the_host() {
    let (data, _listener, mut chrome, mut host) = allowed("ch-map");
    let action = |id: u64, op: Value| json!({"type":"action","id":id,"op":op,"allowed":null,"blocked":[]});
    for (id, op) in [
        (1, json!({"op":"snapshot","tab":17,"host":SITE,"mode":"text","within":{"ref":"e4"},"most":50})),
        (2, json!({"op":"click","tab":17,"host":SITE,"target":{"text":"Archive","role":"button"}})),
        (3, json!({"op":"type","tab":17,"host":SITE,"target":{"ref":"e2"},"text":"invoice"})),
        (4, json!({"op":"select","tab":17,"host":SITE,"target":{"selector":"select"},"option":"Archive"})),
        (5, json!({"op":"key","tab":17,"host":SITE,"key":"Escape"})),
        (6, json!({"op":"wait","tab":17,"host":SITE,"until":{"for":"gone","text":"PLEASE WAIT"},"timeout_ms":30000})),
    ] {
        host.say(action(id, op.clone()));
        let sent = chrome.next();
        assert_eq!(sent["op"], op, "carried as it was");
        chrome.send(json!({"type":"reply","id":sent["id"],"ok":true,"result":{"done":"x"}}));
        assert_eq!(host.heard()["ok"], true);
    }
    for op in [
        json!({"op":"click","tab":17,"host":SITE,"selector":"a"}),
        json!({"op":"click","tab":17,"host":SITE,"target":{"ref":"e1","selector":"a"}}),
        json!({"op":"key","tab":17,"host":SITE,"key":"Delete"}),
        json!({"op":"wait","tab":17,"host":SITE,"until":{"for":"load"},"timeout_ms":30001}),
        json!({"op":"type","tab":17,"host":SITE,"target":{"ref":"e2"},"text":"a".repeat(16 * 1024 + 1)}),
        json!({"op":"snapshot","tab":17,"host":SITE,"most":501}),
    ] {
        host.say(action(9, op));
        let refused = host.heard();
        assert_eq!((refused["id"].clone(), refused["ok"].clone()), (json!(9), json!(false)), "{refused}");
    }
    for (reason, says) in [
        ("stale", "chrome_snapshot"),
        ("absent", "No element matched"),
        ("hidden", "isn't visible"),
        ("covered", "covers"),
        ("timeout", "didn't answer in time"),
    ] {
        host.say(action(10, json!({"op":"click","tab":17,"host":SITE,"target":{"ref":"e3"}})));
        let sent = chrome.next();
        chrome.send(json!({"type":"reply","id":sent["id"],"ok":false,"reason":reason,"error":"sensitive page text"}));
        let refused = host.heard();
        let error = refused["error"].as_str().unwrap();
        assert!(error.contains(says) && !refused.to_string().contains("sensitive"), "{refused}");
    }
    host.say(action(11, json!({"op":"click","tab":17,"host":SITE,"target":{"text":"Zoe"}})));
    let sent = chrome.next();
    let several = json!({"refused":"several","count":2,"matches":[{"ref":"e4","role":"row","name":"Zoe: invoice"},{"ref":"e6","role":"row","name":"Zoe: notes"}]});
    chrome.send(json!({"type":"reply","id":sent["id"],"ok":true,"result":several}));
    assert_eq!(host.heard()["result"], several);
    // What covers an element, and a ref found again, come back as results too.
    for result in [
        json!({"refused":"covered","by":{"role":"dialog","name":"Cookie preferences","ref":"e9","close":"e12"}}),
        json!({"done":"click","ref":"e44","refound":{"from":"e18","to":"e44"},"tab":17,"host":SITE}),
    ] {
        host.say(action(12, json!({"op":"click","tab":17,"host":SITE,"target":{"ref":"e18"}})));
        let sent = chrome.next();
        chrome.send(json!({"type":"reply","id":sent["id"],"ok":true,"result":result}));
        assert_eq!(host.heard()["result"], result);
    }
    // An action MailCraft gave up waiting for is let go: the next is taken while Chrome still
    // hasn't answered the first, and its late answer goes nowhere.
    host.say(action(13, json!({"op":"snapshot","tab":17,"host":SITE})));
    let first = chrome.next();
    host.say(json!({"type":"forget","id":13}));
    host.say(action(14, json!({"op":"snapshot","tab":17,"host":SITE})));
    let again = chrome.next();
    assert_eq!((again["type"].clone(), again["op"]["op"].clone()), (json!("action"), json!("snapshot")), "taken: {again}");
    chrome.send(json!({"type":"reply","id":first["id"],"ok":true,"result":{"items":[],"title":"late"}}));
    chrome.send(json!({"type":"reply","id":again["id"],"ok":true,"result":{"items":[],"title":"now"}}));
    assert_eq!(host.heard(), json!({"type":"reply","id":14,"ok":true,"result":{"items":[],"title":"now"}}));
    host.say(json!({"type":"ended","reason":"disconnected"}));
    assert_eq!(chrome.next()["type"], "disconnected");
    chrome.exited();
    fs::remove_dir_all(data).unwrap();
}

/// The form policy MailCraft sends goes to Chrome with its action, checked: none said is off, and
/// one that isn't a policy refuses the action. A download whose button submits a form Chrome
/// asks about comes back as its result, with no file collected; a submission refused because
/// the setting is off says so in MailCraft's words.
#[test]
fn the_form_policy_crosses_the_host_and_a_form_asked_about_comes_back() {
    let (data, _listener, mut chrome, mut host) = allowed("ch-forms");
    let click = json!({"op":"click","tab":17,"host":SITE,"target":{"ref":"e2"}});
    let action = |id: u64, forms: Value| json!({"type":"action","id":id,"op":click,"allowed":null,"blocked":[],"forms":forms});
    for (id, forms) in [(1, json!({"submit":"allow","sites":[SITE]})), (2, json!({"submit":"ask"})), (3, json!({"submit":"off"}))] {
        host.say(action(id, forms.clone()));
        let sent = chrome.next();
        assert_eq!(sent["forms"]["submit"], forms["submit"], "{sent}");
        chrome.send(json!({"type":"reply","id":sent["id"],"ok":true,"result":{"done":"click"}}));
        assert_eq!(host.heard()["ok"], true);
    }
    host.say(json!({"type":"action","id":4,"op":click,"allowed":null,"blocked":[]}));
    let sent = chrome.next();
    assert_eq!(sent["forms"], json!({"submit":"off"}), "none said: off");
    chrome.send(json!({"type":"reply","id":sent["id"],"ok":false,"reason":"forms_off","error":"sensitive page text"}));
    let off = host.heard();
    assert!(off["error"].as_str().unwrap().contains("Submitting forms in Chrome is off") && !off.to_string().contains("sensitive"), "{off}");
    for junk in [json!({"submit":"always"}), json!({"submit":"allow","sites":["Not A Site"]}), json!({"submit":"allow","passwords":true}), json!(7)] {
        host.say(action(5, junk));
        let refused = host.heard();
        assert_eq!((refused["id"].clone(), refused["ok"].clone()), (json!(5), json!(false)), "{refused}");
    }
    host.say(json!({"type":"action","id":6,"allowed":null,"blocked":[],"forms":{"submit":"ask"},
        "op":{"op":"download","tab":17,"host":SITE,"selector":"button.pdf"}}));
    let sent = chrome.next();
    let asked = json!({"refused":"form","site":SITE,"button":"Download PDF","ask":true});
    chrome.send(json!({"type":"reply","id":sent["id"],"ok":true,"result":asked}));
    assert_eq!(host.heard(), json!({"type":"reply","id":6,"ok":true,"result":asked}), "no file to collect");
    host.say(json!({"type":"ended","reason":"disconnected"}));
    assert_eq!(chrome.next()["type"], "disconnected");
    chrome.exited();
    fs::remove_dir_all(data).unwrap();
}
