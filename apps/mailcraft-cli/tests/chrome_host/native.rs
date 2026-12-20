//! Run the native executable over Chrome's actual wire protocol and a private Unix socket.
#![cfg(unix)]
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

const BIN: &str = env!("CARGO_BIN_EXE_mailcraft-chrome-host");
const EXTENSION: &str = "chrome-extension://hecenaaoaagpildnabfcooodpdogbbad/";
const SITE: &str = "site.example";
const LIMIT: Duration = Duration::from_secs(4);

struct Port {
    child: Child,
    input: Option<ChildStdin>,
    replies: Receiver<Value>,
}

impl Port {
    fn start() -> Self {
        let mut child = Command::new(BIN).arg(EXTENSION).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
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
    fn offer(&mut self) -> (String, PathBuf) {
        self.send(json!({"type":"offer"}));
        let result = self.next();
        assert_eq!(result["type"], "offered");
        let code = result["code"].as_str().unwrap().to_owned();
        let (locator, pin) = code.split_once('.').unwrap();
        assert!([locator, pin].iter().all(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())));
        let dir = PathBuf::from(format!("/tmp/mailcraft-chrome-{locator}"));
        assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        (code, dir.join("tab.sock"))
    }
    fn claim(&self, path: &Path, code: &str) -> (UnixStream, String) {
        let mut owner = request(path, json!({"type":"claim","chat":"My sample chat","code":code}));
        let answer = reply(&mut owner);
        assert_eq!(answer["ok"], true);
        assert!(answer.get("tab").is_none() && answer.get("origin").is_none(), "a connection is the profile's, not one tab's");
        assert_eq!(self.next(), json!({"type":"attached","chat":"My sample chat"}));
        (owner, answer["lease"].as_str().unwrap().to_owned())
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

fn request(path: &Path, v: Value) -> UnixStream {
    let mut socket = UnixStream::connect(path).unwrap();
    socket.set_read_timeout(Some(LIMIT)).unwrap();
    writeln!(socket, "{}", json!({"type":"challenge","nonce":"0123456789abcdef0123456789abcdef"})).unwrap();
    let proof = reply(&mut socket);
    assert_eq!(proof["ok"], true);
    assert_eq!(proof["proof"].as_str().unwrap().len(), 64);
    writeln!(socket, "{v}").unwrap();
    socket
}
fn reply(s: &mut UnixStream) -> Value {
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}
fn read_action(token: &str) -> Value {
    json!({"type":"action","lease":token,"op":{"op":"read_title","tab":17,"host":SITE},"allowed":null,"blocked":[]})
}

#[test]
fn chrome_host_binds_one_claim_and_ends_access_after_disconnect() {
    let mut chrome = Port::start();
    let (code, path) = chrome.offer();
    let mut wrong = request(&path, json!({"type":"claim","chat":"Other chat","code":"wrong"}));
    assert_eq!(reply(&mut wrong)["ok"], false);
    let (mut owner, lease) = chrome.claim(&path, &code);
    let mut replay = request(&path, json!({"type":"claim","chat":"Second chat","code":code}));
    assert_eq!(reply(&mut replay)["ok"], false);
    assert_eq!(reply(&mut request(&path, read_action("a different lease")))["ok"], false);
    let mut allowed = read_action(&lease);
    allowed["allowed"] = json!(["other.example"]);
    assert_eq!(reply(&mut request(&path, allowed))["ok"], false);
    let mut blocked = read_action(&lease);
    blocked["blocked"] = json!(["site.example"]);
    assert_eq!(reply(&mut request(&path, blocked))["ok"], false);
    for op in [
        json!({"op":"read_value","tab":17,"host":SITE,"selector":"input"}),
        json!({"op":"evaluate","tab":17,"host":SITE,"expression":"1"}),
        json!({"op":"read_title","tab":17}),
        json!({"op":"read_title","tab":0,"host":SITE}),
        json!({"op":"navigate","tab":17,"host":SITE,"url":"http://site.example/path"}),
        json!({"op":"open_tab","url":"https://someone@site.example/"}),
    ] {
        let mut call = read_action(&lease);
        call["op"] = op;
        assert_eq!(reply(&mut request(&path, call))["ok"], false);
    }
    // Where it goes is held to the policy as the tab's own site is.
    let mut elsewhere = read_action(&lease);
    elsewhere["op"] = json!({"op":"navigate","tab":17,"host":SITE,"url":"https://blocked.example/"});
    elsewhere["blocked"] = json!(["blocked.example"]);
    assert_eq!(reply(&mut request(&path, elsewhere))["ok"], false);
    let mut in_flight = request(&path, read_action(&lease));
    let action = chrome.next();
    assert_eq!(action["type"], "action");
    assert_eq!(action["op"], json!({"op":"read_title","tab":17,"host":SITE}));
    assert_eq!(reply(&mut request(&path, read_action(&lease)))["ok"], false);
    chrome.send(json!({"type":"reply","id":action["id"],"ok":true,"result":"local fixture"}));
    assert_eq!(reply(&mut in_flight), json!({"ok":true,"result":"local fixture"}));
    let mut paused = request(&path, read_action(&lease));
    let action = chrome.next();
    chrome.send(json!({"type":"reply","id":action["id"],"ok":false,"reason":"paused","error":"sensitive exception"}));
    let refused = reply(&mut paused);
    assert_eq!(refused["ok"], false);
    assert!(refused["error"].as_str().unwrap().contains("return control") && !refused.to_string().contains("sensitive"));
    assert_eq!(reply(&mut request(&path, json!({"type":"disconnect","lease":lease})))["ok"], true);
    assert_eq!(chrome.next()["type"], "disconnected");
    chrome.exited();
    assert!(!path.parent().unwrap().exists());
    assert_eq!(owner.read(&mut [0u8; 1]).unwrap(), 0);
}

// Run the owner in its own process, as MailCraft runs separately from Chrome and its host.
#[test]
#[ignore = "child of the abrupt-owner-exit test"]
fn disposable_claim_owner() {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    let grant: Value = serde_json::from_str(&line).unwrap();
    let mut owner = request(
        Path::new(grant["path"].as_str().unwrap()),
        json!({
            "type":"claim", "chat":"Sample", "code":grant["code"]
        }),
    );
    let answer = reply(&mut owner);
    assert_eq!(answer["ok"], true);
    println!("OWNER_LEASE {}", answer["lease"].as_str().unwrap());
    std::io::stdout().flush().unwrap();
    // Parent terminates this process with the connection still open.
    std::io::stdin().read_line(&mut line).unwrap();
}

#[test]
fn dropping_the_claim_socket_before_a_delayed_reply_discloses_no_page_content() {
    let mut chrome = Port::start();
    let (code, path) = chrome.offer();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "disposable_claim_owner", "--ignored", "--nocapture"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.as_mut().unwrap(), "{}", json!({"path":path,"code":code})).unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let lease = output.lines().map_while(Result::ok).find_map(|line| line.split_once("OWNER_LEASE ").map(|(_, lease)| lease.to_owned())).unwrap();
    assert_eq!(chrome.next()["type"], "attached");
    let mut waiting = request(&path, read_action(&lease));
    let action = chrome.next();
    child.kill().unwrap();
    child.wait().unwrap();
    chrome.send(json!({"type":"reply","id":action["id"],"ok":true,"result":"sensitive late answer"}));
    let response = reply(&mut waiting);
    assert_eq!(response["ok"], false);
    assert!(!response.to_string().contains("sensitive"));
    chrome.exited();
    assert!(!path.exists());
}

#[test]
fn lost_chrome_or_wrong_reply_id_revokes_outstanding_work() {
    for mode in ["eof", "disconnect", "wrong-id"] {
        let mut chrome = Port::start();
        let (code, path) = chrome.offer();
        let (_owner, lease) = chrome.claim(&path, &code);
        let mut pending = request(&path, read_action(&lease));
        let _ = chrome.next();
        match mode {
            "eof" => {
                chrome.input.take();
            }
            "disconnect" => chrome.send(json!({"type":"disconnect"})),
            _ => chrome.send(json!({"type":"reply","id":999,"ok":true,"result":"stale"})),
        }
        let response = reply(&mut pending);
        assert_eq!(response["ok"], false);
        assert!(response.get("result").is_none());
        chrome.exited();
        assert!(!path.exists());
    }
}

#[test]
fn only_the_registered_extension_can_offer_its_chrome_profile() {
    for origin in ["", "chrome-extension://hecenaaoaagpildnabfcooodpdogbbad.evil/", "chrome-extension://hecenaaoaagpildnabfcooodpdogbbae/"] {
        let status = Command::new(BIN).arg(origin).stdin(Stdio::null()).stdout(Stdio::null()).status().unwrap();
        assert!(!status.success());
    }
    // The old per-tab offer, and anything else that isn't the profile's own offer.
    for offer in [json!({"type":"offer","origin":"https://site.example","tab":8}), json!({"type":"claim"}), json!("offer")] {
        let mut chrome = Port::start();
        chrome.send(offer);
        chrome.exited();
        assert!(chrome.replies.try_recv().is_err());
    }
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
fn sockets_prove_the_pairing_or_lease_before_accepting_requests() {
    let mut chrome = Port::start();
    let (code, path) = chrome.offer();
    let verify = |secret: &str| {
        let mut stream = UnixStream::connect(&path).unwrap();
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        let nonce = "1234567890abcdef1234567890abcdef";
        writeln!(stream, "{}", json!({"type":"challenge","nonce":nonce})).unwrap();
        let reply = reply(&mut stream);
        let mac = reply["proof"].as_str().unwrap();
        assert_eq!(mac.len(), 64);
        let bytes: Vec<u8> = (0..64).step_by(2).map(|i| u8::from_str_radix(&mac[i..i + 2], 16).unwrap()).collect();
        ring::hmac::verify(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes()), nonce.as_bytes(), &bytes).is_ok()
    };
    let pairing = code.split_once('.').unwrap().1;
    assert!(verify(pairing));
    assert!(!verify("unrelated"));
    let mut unchallenged = UnixStream::connect(&path).unwrap();
    unchallenged.set_read_timeout(Some(LIMIT)).unwrap();
    writeln!(unchallenged, "{}", json!({"type":"claim","chat":"wrong","code":code})).unwrap();
    assert_eq!(unchallenged.read(&mut [0u8; 1]).unwrap(), 0);
    let (owner, lease) = chrome.claim(&path, &code);
    assert!(verify(&lease));
    assert!(!verify(pairing));
    drop(owner);
    chrome.exited();
}

#[test]
fn abandoning_an_in_flight_action_revokes_the_tab_without_replaying_it() {
    let mut chrome = Port::start();
    let (code, path) = chrome.offer();
    let (_owner, lease) = chrome.claim(&path, &code);
    let action = request(&path, read_action(&lease));
    assert_eq!(chrome.next()["type"], "action");
    drop(action);
    assert_eq!(chrome.next()["type"], "disconnected");
    chrome.exited();
    assert!(!path.exists());
}

#[test]
fn a_moved_connection_is_renamed_and_tab_lists_and_new_tabs_pass_through_with_their_policy() {
    let mut chrome = Port::start();
    let (code, path) = chrome.offer();
    let (_owner, lease) = chrome.claim(&path, &code);
    let mut renamed = request(&path, json!({"type":"label","lease":lease,"chat":"Another sample chat"}));
    assert_eq!(chrome.next(), json!({"type":"attached","chat":"Another sample chat"}));
    assert_eq!(reply(&mut renamed)["ok"], true);
    assert_eq!(reply(&mut request(&path, json!({"type":"label","lease":"wrong","chat":"Taken"})))["ok"], false);
    let mut listing = read_action(&lease);
    listing["op"] = json!({"op":"list_tabs"});
    listing["blocked"] = json!(["blocked.example"]);
    let mut list = request(&path, listing);
    let asked = chrome.next();
    assert_eq!((asked["op"].clone(), asked["blocked"].clone()), (json!({"op":"list_tabs"}), json!(["blocked.example"])));
    let tabs = json!([{"tab":17,"host":SITE,"title":"Local fixture","active":true}]);
    chrome.send(json!({"type":"reply","id":asked["id"],"ok":true,"result":tabs}));
    assert_eq!(reply(&mut list)["result"], tabs);
    let mut opening = read_action(&lease);
    opening["op"] = json!({"op":"open_tab","url":"https://site.example/start"});
    let mut open = request(&path, opening);
    let asked = chrome.next();
    assert_eq!(asked["op"], json!({"op":"open_tab","url":"https://site.example/start"}));
    chrome.send(json!({"type":"reply","id":asked["id"],"ok":true,"result":{"tab":18,"host":SITE}}));
    assert_eq!(reply(&mut open)["result"]["tab"], 18);
    let mut blocked = read_action(&lease);
    blocked["op"] = json!({"op":"open_tab","url":"https://www.blocked.example/"});
    blocked["blocked"] = json!(["blocked.example"]);
    assert_eq!(reply(&mut request(&path, blocked))["ok"], false);
}
