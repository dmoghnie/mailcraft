use super::*;
use crate::mail;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Outcome = Result<(), Box<dyn std::error::Error>>;

const MODEL: &str = "http://localhost:11434 nomic-embed-text";

fn encoded(parts: &[i8]) -> String {
    STANDARD.encode(parts.iter().map(|p| p.to_ne_bytes()[0]).collect::<Vec<u8>>())
}

/// The next `reply <id> <answer>` line on the notice stream, skipping the blank lines `publish`
/// puts first.
fn next_reply(lines: &mut BufReader<UnixStream>) -> Result<(u64, Value), Box<dyn std::error::Error>> {
    loop {
        let mut line = String::new();
        if lines.read_line(&mut line)? == 0 {
            return Err("the notice stream ended".into());
        }
        if let Some((id, reply)) = super::super::answer_line(line.trim_end()) {
            return Ok((id, reply));
        }
    }
}

#[test]
fn requests_are_answered_in_order_on_the_notice_stream() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = crate::open(dir.path()).await?;
        let (ours, theirs) = UnixStream::pair()?;
        theirs.set_read_timeout(Some(Duration::from_secs(60)))?;
        let thread = Meanings::start(db.clone(), Arc::new(Mutex::new(ours)))?;
        let vector = encoded(&[3, -4, 5]);
        let added = json!({"account":"a","model":MODEL,"vectors":[[7, vector], [u64::MAX, encoded(&[1, 1, 1])]]});
        assert_eq!(thread.offer(1, "local.meaningAdd", added), json!({"value":{"queued":1}}));
        let asked = json!({"account":"a","model":MODEL,"query":vector,"most":5,"least":-100_000});
        assert_eq!(thread.offer(2, "local.meaningNearest", asked), json!({"value":{"queued":2}}));
        assert_eq!(thread.offer(3, "local.meaningAdd", json!({"account":"a","model":MODEL,"vectors":[[1, "!"]]})), json!({"value":{"queued":3}}));
        let mut lines = BufReader::new(theirs);
        assert_eq!(next_reply(&mut lines)?, (1, json!({"value":{"added":2}})));
        // The search after the addition finds it: likest first, the identity's top bit kept.
        assert_eq!(next_reply(&mut lines)?, (2, json!({"value":{"count":2,"hits":[[7, 50], [u64::MAX, 4]]}})));
        let (id, refused) = next_reply(&mut lines)?;
        assert_eq!((id, &refused["error"]), (3, &json!("refused")));
        assert_eq!(super::super::outcome(refused).map_err(|e| e.to_string()), Err("Invalid vector encoding".to_owned()));
        drop(thread);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_stopped_thread_is_unavailable_at_once() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = crate::open(dir.path()).await?;
        let (ours, theirs) = UnixStream::pair()?;
        let thread = Meanings::start(db.clone(), Arc::new(Mutex::new(ours)))?;
        // The window is gone: the thread's first answer can't be written, and it stops.
        drop(theirs);
        let _ = thread.offer(1, "local.meaningState", json!({"account":"a"}));
        let mut answer = json!(null);
        for id in 2..200 {
            answer = thread.offer(id, "local.meaningState", json!({"account":"a"}));
            if answer["error"] == "unavailable" {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(answer, json!({"error":"unavailable"}));
        let kind = super::super::outcome(answer).err().map(|e| e.kind());
        assert_eq!(kind, Some(io::ErrorKind::ResourceBusy));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn the_largest_requests_and_answers_fit_on_a_line() {
    let limit = super::super::LIMIT;
    let widest = encoded(&vec![-127i8; mail::DIMS_MOST]);
    let line = |value: &Value| value.to_string().len();
    let added: Vec<Value> = (0..meanings::ADD_MOST).map(|_| json!([u64::MAX, widest])).collect();
    let account = "\u{1}".repeat(mail::ACCOUNT_MOST);
    let model = "\u{1}".repeat(mail::MODEL_MOST);
    let most_ids = |n: usize| vec![u64::MAX; n];
    let requests = [
        json!({"method":"local.meaningAdd","id":u64::MAX,"args":{"account":account,"model":model,"vectors":added}}),
        json!({"method":"local.meaningNearest","id":u64::MAX,"args":{"account":account,"model":model,"query":widest,"most":mail::NEAREST_MOST,"least":i32::MIN,"among":most_ids(mail::AMONG_MOST)}}),
        json!({"method":"local.meaningDrop","id":u64::MAX,"args":{"account":account,"ids":most_ids(mail::DROP_MOST)}}),
        json!({"method":"local.meaningForget","id":u64::MAX,"args":{"except":vec![account.clone(); mail::KEPT_MOST]}}),
    ];
    for request in &requests {
        assert!(line(request) < limit, "{} bytes", line(request));
    }
    let answers = [
        reply(Ok(json!({"ids":most_ids(mail::KNOWN_MOST)}))),
        reply(Ok(json!({"count":u64::MAX,"hits":vec![json!([u64::MAX, i32::MIN]); mail::NEAREST_MOST]}))),
        reply(Ok(json!({"model":model,"dims":mail::DIMS_MOST,"count":u64::MAX}))),
    ];
    for answer in &answers {
        let sent = reply_line(u64::MAX, answer);
        assert!(sent.len() < limit && sent.contains("value"), "{} bytes", sent.len());
    }
    // Were one ever too long, it goes as a failure rather than a line the window refuses.
    let too_long = reply_line(1, &json!({"value":"x".repeat(limit)}));
    assert_eq!(super::super::answer_line(&too_long), Some((1, json!({"error":true}))));
}
