//! The reading tools' answers against their output schemas, and what design G added to them:
//! a conversation read whole, a file read, long lists a page at a time. Each leaves out an account kept from
//! agents, and takes hostile arguments without failing more than saying so.

use mailcraft_model::MessageKey;
use serde_json::{Value, json};

use crate::Session;
use crate::agents::AGENT_TOOLS;
use crate::tests::{NOW, file_in, sample_session};

fn is(t: &str, v: &Value) -> bool {
    match t {
        "string" => v.is_string(),
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        "boolean" => v.is_boolean(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "null" => v.is_null(),
        _ => false,
    }
}

/// Whether `v` is what `schema` says, as far as it says: its type, its required keys, no key it
/// doesn't list where it says so, its list's items and enums. Why not, else.
fn conforms(schema: &Value, v: &Value, at: &str) -> Result<(), String> {
    let types: Vec<&str> = match &schema["type"] {
        Value::String(t) => vec![t.as_str()],
        Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if !types.is_empty() && !types.iter().any(|t| is(t, v)) {
        return Err(format!("{at}: {v} isn't {types:?}"));
    }
    if let Some(allowed) = schema["enum"].as_array()
        && !allowed.contains(v)
    {
        return Err(format!("{at}: {v} isn't one of {allowed:?}"));
    }
    if let Some(o) = v.as_object() {
        for r in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !o.contains_key(r) {
                return Err(format!("{at}: `{r}` missing"));
            }
        }
        for (k, x) in o {
            match schema["properties"].get(k) {
                Some(p) => conforms(p, x, &format!("{at}.{k}"))?,
                None if schema["additionalProperties"] == json!(false) => return Err(format!("{at}: `{k}` isn't in the schema")),
                None => {}
            }
        }
    }
    if let (Some(items), Some(list)) = (schema.get("items"), v.as_array()) {
        for (i, x) in list.iter().enumerate() {
            conforms(items, x, &format!("{at}[{i}]"))?;
        }
    }
    Ok(())
}

fn day(s: &Session, t: i64) -> String {
    let (y, m, d) = mailcraft_model::dates::civil_from_days(s.clock.local_day(t));
    format!("{y:04}-{m:02}-{d:02}")
}

/// A message come into the sample's Inbox, `raw` its source.
fn arrive(s: &mut Session, raw: &[u8]) -> MessageKey {
    let store = s.store.clone().unwrap();
    let st = store.load_folder("sample", "INBOX").unwrap();
    let uid = st.messages.iter().map(|m| m.key.uid).max().unwrap_or(0) + 1;
    let key = MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: st.validity, uid };
    let summary = mailcraft_mime::summary_from_full(raw, key, mailcraft_model::Flags::default(), 0, NOW);
    file_in(s, summary, Some(raw))
}

/// A message from Ana with these files attached (name, type, contents).
fn with_files(s: &mut Session, files: &[(&str, &str, &[u8])]) -> MessageKey {
    let d = mailcraft_mime::Draft {
        to: vec![mailcraft_model::EmailAddress::new("Riley", "riley@studio.example")],
        subject: "The files".into(),
        body: "Attached.".into(),
        attachments: files
            .iter()
            .map(|(name, mime, data)| mailcraft_mime::OutAttachment {
                name: (*name).into(),
                mime: (*mime).into(),
                data: data.to_vec(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let raw =
        mailcraft_mime::build(&d, &mailcraft_model::EmailAddress::new("Ana Lima", "ana@friends.example"), NOW, "<files@friends.example>").unwrap();
    arrive(s, &raw)
}

/// The key of the first message a search finds.
fn key_of(s: &mut Session, query: &str) -> String {
    let found = s.agent_read("search_mail", &json!({"query": query})).unwrap();
    found["messages"][0]["key"].as_str().unwrap_or_else(|| panic!("{query}: {found}")).to_string()
}

#[test]
fn every_reading_tool_answers_as_its_output_schema_says() {
    let mut s = sample_session("agents-outputs");
    let files = with_files(&mut s, &[("notes.txt", "text/plain", b"Bring the rushes."), ("dot.png", "image/png", b"\x89PNG\r\n\x1a\n")]);
    let mix = key_of(&mut s, "ambience");
    let (from, to) = (day(&s, NOW), day(&s, NOW + 3 * 86_400));
    let calls: Vec<(&str, Value)> = vec![
        ("list_accounts", json!({})),
        ("list_messages", json!({"limit": 2})),
        ("search_mail", json!({"query": "ambience"})),
        ("search_mail", json!({"query": "to:riley", "limit": 1})),
        ("read_message", json!({"key": mix})),
        // One read, one that isn't a key, one that isn't text: each an item of its own.
        ("read_messages", json!({"keys": [mix, "nonsense", 7]})),
        ("list_events", json!({"from": from, "to": to})),
        ("list_tasks", json!({"done": true})),
        // More than asked for: each says where it goes on.
        ("list_tasks", json!({"done": true, "limit": 1})),
        ("find_people", json!({"query": "zo"})),
        ("everything_with", json!({"email": "zoe@studio.example"})),
        ("open_loops", json!({"state": "all"})),
        ("read_thread", json!({"key": mix})),
        ("read_attachment", json!({"key": files.to_id(), "index": 0})),
        ("read_attachment", json!({"key": files.to_id(), "index": 1})),
    ];
    for t in AGENT_TOOLS {
        assert!(calls.iter().any(|(name, _)| *name == t.name), "{} is checked here", t.name);
        let schema = (t.output)();
        assert_eq!((&schema["type"], &schema["additionalProperties"]), (&json!("object"), &json!(false)), "{}", t.name);
    }
    for (name, args) in calls {
        let tool = AGENT_TOOLS.iter().find(|t| t.name == name).unwrap();
        let v = s.agent_read(name, &args).unwrap_or_else(|e| panic!("{name}: {e}"));
        conforms(&(tool.output)(), &v, name).unwrap_or_else(|e| panic!("{e}\n{v}"));
    }
}

#[test]
fn a_conversation_is_read_whole_oldest_first_within_its_room() {
    let mut s = sample_session("agents-thread");
    let mix = key_of(&mut s, "ambience");
    let thread = s.agent_read("read_thread", &json!({"key": mix})).unwrap();
    let messages = thread["messages"].as_array().unwrap();
    assert!(messages.iter().any(|m| m["key"] == json!(mix)), "{thread}");
    assert!(messages.iter().any(|m| m["text"].as_str().is_some_and(|t| t.contains("rain ambience"))), "{thread}");
    let dates: Vec<i64> = messages.iter().map(|m| m["date"].as_i64().unwrap()).collect();
    assert!(dates.windows(2).all(|w| w[0] <= w[1]), "oldest first: {dates:?}");
    assert_eq!(thread["total"].as_u64(), Some(messages.len() as u64 + thread["leftOut"].as_u64().unwrap()));
    // Asked for less than the least, the least is given: the newest message, cut.
    let small = s.agent_read("read_thread", &json!({"key": mix, "maxChars": 1})).unwrap();
    assert!(!small["messages"].as_array().unwrap().is_empty(), "{small}");
    for junk in [json!({}), json!({"key": "nope"}), json!({"key": "sample:1:999999:INBOX"}), json!({"key": mix, "maxChars": "lots"})] {
        let _ = s.agent_read("read_thread", &junk);
    }
    assert!(s.agent_read("read_thread", &json!({"key": "sample:1:999999:INBOX"})).is_err());
}

#[test]
fn a_file_is_read_as_text_a_picture_or_said_to_be_a_scan() {
    let mut s = sample_session("agents-files");
    let scan: &[u8] = b"%PDF-1.4\n1 0 obj << /Type /Catalog >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n";
    let key = with_files(
        &mut s,
        &[
            ("notes.txt", "text/plain", b"Bring the rushes."),
            ("dot.png", "image/png", b"\x89PNG\r\n\x1a\n"),
            ("scan.pdf", "application/pdf", scan),
            ("frames.zip", "application/zip", b"PK\x03\x04"),
        ],
    )
    .to_id();
    let read = |s: &mut Session, index: usize| s.agent_read("read_attachment", &json!({"key": key, "index": index}));
    let text = read(&mut s, 0).unwrap();
    assert_eq!((text["text"].as_str(), &text["truncated"]), (Some("Bring the rushes."), &json!(false)), "{text}");
    let picture = read(&mut s, 1).unwrap();
    assert_eq!(picture["picture"]["mimeType"], "image/png", "{picture}");
    assert_eq!(mailcraft_mime::decode_base64(picture["picture"]["data"].as_str().unwrap()).as_deref(), Some(&b"\x89PNG\r\n\x1a\n"[..]));
    let pdf = read(&mut s, 2).unwrap();
    assert_eq!((&pdf["scan"], pdf.get("text")), (&json!(true), None), "{pdf}");
    assert!(read(&mut s, 3).is_err(), "a kind it doesn't read");
    assert!(read(&mut s, 9).is_err(), "no such file");
    for junk in [json!({"key": key}), json!({"key": key, "index": -1}), json!({"key": key, "index": "0"}), json!({"index": 0})] {
        assert!(s.agent_read("read_attachment", &junk).is_err(), "{junk}");
    }

    // An account kept from agents: neither its conversations nor its files.
    s.prefs.agents_hidden.push("sample".into());
    assert!(read(&mut s, 0).is_err());
    assert!(s.agent_read("read_thread", &json!({"key": key})).is_err());
    let files = s.agent_read("everything_with", &json!({"email": "ana@friends.example"})).unwrap();
    assert!(files["files"].as_array().unwrap().is_empty(), "{files}");
}

/// A picture goes as the type its bytes are, whatever its name or type says (a client's model
/// refuses one told of as another type), and a file named as a picture that isn't one is refused.
#[test]
fn a_picture_is_given_as_the_type_it_is() {
    let mut s = sample_session("agents-picture-type");
    let jpeg: &[u8] = b"\xFF\xD8\xFF\xE0\0\x10JFIF\0";
    let key = with_files(&mut s, &[("photo.png", "image/png", jpeg), ("fake.png", "image/png", b"<script>not a picture</script>")]).to_id();
    let photo = s.agent_read("read_attachment", &json!({"key": key, "index": 0})).unwrap();
    assert_eq!(photo["picture"]["mimeType"], "image/jpeg", "{photo}");
    let fake = s.agent_read("read_attachment", &json!({"key": key, "index": 1}));
    assert!(fake.as_ref().is_err_and(|e| e.contains("isn't a PNG")), "{fake:?}");
}

#[test]
fn a_files_readability_is_said_with_it() {
    let mut s = sample_session("agents-readable");
    with_files(&mut s, &[("notes.txt", "text/plain", b"Bring the rushes."), ("frames.zip", "application/zip", b"PK\x03\x04")]);
    let ana = s.agent_read("everything_with", &json!({"email": "ana@friends.example"})).unwrap();
    let readable = |name: &str| ana["files"].as_array().unwrap().iter().find(|f| f["name"] == name).map(|f| f["readable"].clone());
    assert_eq!((readable("notes.txt"), readable("frames.zip")), (Some(json!(true)), Some(json!(false))), "{ana}");
}

/// A folder's mail, a search, the calendar and the tasks go on by `limit` and `offset`
/// (`tests/agents/reading/paging.rs` has the last three); `everything_with` and `open_loops`,
/// which page several lists together, by the cursor their last answer gave, as a folder's mail,
/// a search and the tasks do too ([`a_folder_a_search_and_the_tasks_go_on_by_cursor_too`]).
#[test]
fn long_lists_come_a_page_at_a_time() {
    let mut s = sample_session("agents-pages");
    let all = s.agent_read("list_messages", &json!({"limit": 200})).unwrap();
    let total = all["messages"].as_array().unwrap().len();
    assert!(total > 2 && all["total"] == json!(total) && all.get("nextCursor").is_none(), "{all}");
    let mut keys = Vec::new();
    // Bounded: a tool that ignored `offset` would give the first page for ever.
    for _ in 0..=total {
        let page = s.agent_read("list_messages", &json!({"limit": 2, "offset": keys.len()})).unwrap();
        let got = page["messages"].as_array().unwrap();
        assert_eq!(page["total"], json!(total), "{page}");
        keys.extend(got.iter().map(|m| m["key"].clone()));
        if got.len() < 2 {
            break;
        }
    }
    assert_eq!(keys, all["messages"].as_array().unwrap().iter().map(|m| m["key"].clone()).collect::<Vec<_>>());

    let first = s.agent_read("search_mail", &json!({"query": "to:riley", "limit": 1})).unwrap();
    assert!(first["found"].as_u64().is_some_and(|n| n > 1), "{first}");
    let second = s.agent_read("search_mail", &json!({"query": "to:riley", "limit": 1, "offset": 1})).unwrap();
    assert_ne!(first["messages"][0]["key"], second["messages"][0]["key"], "{second}");

    // A cursor is its tool's own.
    assert!(s.agent_read("everything_with", &json!({"email": "zoe@studio.example", "cursor": "open_loops:1"})).is_err());
    for (tool, args) in [
        ("list_messages", json!({})),
        ("search_mail", json!({"query": "ana"})),
        ("everything_with", json!({"email": "zoe@studio.example"})),
        ("list_tasks", json!({})),
        ("open_loops", json!({})),
    ] {
        let long = format!("{tool}:{}", "9".repeat(10_000));
        for junk in [json!(1), json!(""), json!(":"), json!("x:1"), json!(format!("{tool}:-1")), json!(format!("{tool}:one")), json!(long), json!([])]
        {
            let mut a = args.clone();
            a["cursor"] = junk.clone();
            assert!(s.agent_read(tool, &a).is_err(), "{tool} {junk}");
        }
        // Past the end: an empty page, the last.
        let mut a = args.clone();
        a["cursor"] = json!(format!("{tool}:{}", usize::MAX));
        let past = s.agent_read(tool, &a).unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert!(past.get("nextCursor").is_none(), "{tool}: {past}");
    }
}

/// What `tool` lists under `field` as `args` ask, each one's `id`, and the answer's `nextCursor`.
fn listed(s: &mut Session, tool: &str, (field, id): (&str, &str), args: &Value) -> (Vec<Value>, Option<Value>) {
    let page = s.agent_read(tool, args).unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
    (page[field].as_array().unwrap().iter().map(|x| x[id].clone()).collect(), page.get("nextCursor").cloned())
}

/// A folder's mail, a search and the tasks take upstream's `limit` and `offset`, and the cursor
/// of the answer before as well: an answer has a `nextCursor` while more remain, however it was
/// asked for, so a caller needs no `offset` at all. Both at once is refused: one or the other.
#[test]
fn a_folder_a_search_and_the_tasks_go_on_by_cursor_too() {
    let mut s = sample_session("agents-cursors");
    for n in 0..5 {
        s.run("task.create", &json!({"title": format!("Chore {n}"), "due": "2026-12-05"})).unwrap();
    }
    let tools = [
        ("list_messages", ("messages", "key"), json!({})),
        ("search_mail", ("messages", "key"), json!({"query": "to:riley"})),
        ("list_tasks", ("tasks", "uid"), json!({})),
    ];
    for (tool, list, args) in &tools {
        let with = |more: Value| {
            let mut a = args.clone();
            for (k, v) in more.as_object().unwrap() {
                a[k.as_str()] = v.clone();
            }
            a
        };
        let (whole, end) = listed(&mut s, tool, *list, args);
        assert!(whole.len() > 4 && end.is_none(), "{tool}: all of them, and nothing after: {whole:?} {end:?}");
        // By the cursor alone, the first call with none: the pages make the whole.
        let (mut all, mut cursor) = (Vec::new(), Value::Null);
        // Bounded: a tool that ignored `cursor` would give the first page for ever.
        for _ in 0..=whole.len() {
            let (got, next) = listed(&mut s, tool, *list, &with(json!({"limit": 2, "cursor": cursor})));
            all.extend(got);
            match next {
                Some(c) => cursor = c,
                None => break,
            }
        }
        assert_eq!(all, whole, "{tool}: none twice or missing");
        // Asked by `offset`, the answer says where it goes on all the same, and the last has none.
        let (first, next) = listed(&mut s, tool, *list, &with(json!({"limit": 2, "offset": 1})));
        let next = next.unwrap_or_else(|| panic!("{tool}: more remain"));
        assert_eq!(first, whole[1..3], "{tool}");
        assert_eq!(listed(&mut s, tool, *list, &with(json!({"limit": 2, "cursor": next}))).0, whole[3..5], "{tool}");
        for last in [whole.len() - 2, whole.len() - 1, whole.len()] {
            let (_, next) = listed(&mut s, tool, *list, &with(json!({"limit": 2, "offset": last})));
            assert!(next.is_none(), "{tool} from {last}: {next:?}");
        }
        // Both: which was meant isn't known, so neither is taken.
        for offset in [json!(0), json!(2), json!("two")] {
            let both = s.agent_read(tool, &with(json!({"cursor": next, "offset": offset})));
            assert!(both.as_ref().is_err_and(|e| e.contains("`cursor` or `offset`, not both")), "{tool} {offset}: {both:?}");
        }
        // A cursor is its tool's own.
        for (other, ..) in tools.iter().filter(|(other, ..)| other != tool) {
            assert!(s.agent_read(tool, &with(json!({"cursor": format!("{other}:2")}))).is_err(), "{tool} given {other}'s");
        }
    }
}
