//! A script's runs on their own: replayed against what its calls were answered, bounded, and
//! never let out of the box they run in.

use proptest::prelude::*;
use serde_json::{Value, json};

use super::run::{Answer, CALLS_MOST, Call, OPS_ALL, PRINTED_MOST, Ran, Runner, With};
use super::strings::replaced_len;
use super::values::{to_json, to_script};
use super::{EXAMPLE, EXAMPLE_ERROR, EXAMPLE_HTTP, EXAMPLE_JSON, EXAMPLE_LOOP};

const TOOLS: [&str; 3] = ["find_messages", "read_message", "move_messages"];

fn runner(source: &str) -> Runner {
    Runner::new(source, &TOOLS, 1_791_979_200).unwrap()
}

fn run(source: &str, log: &[(Call, Answer)]) -> Ran {
    runner(source).run(log, OPS_ALL).0
}

fn call(name: &str, input: Value) -> Call {
    Call { name: name.into(), input }
}

fn failed(ran: Ran) -> String {
    match ran {
        Ran::Failed(why) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_script_runs_to_its_end_with_what_it_printed_and_came_to() {
    let ran = run(r#"print("hello"); let n = now(); #{sum: 1 + 2, now: n}"#, &[]);
    assert_eq!(ran, Ran::Done { printed: "hello\n".into(), value: json!({"sum": 3, "now": 1_791_979_200}) });
}

#[test]
fn a_call_not_answered_stops_the_run_and_its_answer_goes_on_from_the_start() {
    let source = r#"print("once"); let f = find_messages(#{query: "invoice"}); let m = read_message(f.messages[0].id); m.text"#;
    let first = call("find_messages", json!({"query": "invoice"}));
    assert_eq!(run(source, &[]), Ran::Needs(first.clone()));
    let found = Answer::Gave(json!({"messages": [{"id": "m0123456789"}], "total": 1}));
    let mut log = vec![(first, found)];
    let read = call("read_message", json!({"id": "m0123456789"}));
    assert_eq!(run(source, &log), Ran::Needs(read.clone()));
    log.push((read, Answer::Gave(json!({"text": "Due Friday"}))));
    // Printed once: only the run that ends is heard.
    assert_eq!(run(source, &log), Ran::Done { printed: "once\n".into(), value: json!("Due Friday") });
}

#[test]
fn a_call_that_failed_is_an_error_the_script_can_catch() {
    let log = [(call("find_messages", json!({})), Answer::Failed("no account's mail may go to this model".into()))];
    let ran = run(r#"try { find_messages() } catch (e) { print(`caught: ${e}`); 0 }"#, &log);
    let Ran::Done { printed, .. } = ran else { panic!("{ran:?}") };
    assert!(printed.contains("caught: no account's mail may go to this model"), "{printed}");
    assert!(failed(run("find_messages()", &log)).contains("no account's mail"));
}

/// A call waiting for its answer stops the run however the script catches errors, even in a
/// closure a built-in calls (whose error Rhai lets a `try` catch).
#[test]
fn a_call_waiting_stops_the_run_whatever_the_script_catches() {
    let source = r#"let r = []; try { r = [1, 2].map(|n| find_messages(#{n: n})); } catch { r = ["caught"]; } r"#;
    assert_eq!(run(source, &[]), Ran::Needs(call("find_messages", json!({"n": 1}))));
    let source = r#"try { find_messages() } catch { "caught" }"#;
    assert_eq!(run(source, &[]), Ran::Needs(call("find_messages", json!({}))));
}

#[test]
fn a_script_that_calls_otherwise_when_run_again_stops() {
    let log = [(call("find_messages", json!({"query": "a"})), Answer::Gave(json!({})))];
    assert!(failed(run(r#"find_messages(#{query: "b"})"#, &log)).contains("other calls than before"));
}

#[test]
fn a_script_makes_so_many_calls_at_most() {
    let log: Vec<(Call, Answer)> = (0..CALLS_MOST).map(|i| (call("find_messages", json!({"i": i})), Answer::Gave(json!({})))).collect();
    let why = failed(run("for i in 0..1000 { find_messages(#{i: i}); }", &log));
    assert!(why.contains(&format!("at most {CALLS_MOST} calls")), "{why}");
}

#[test]
fn a_script_that_goes_on_and_on_is_stopped() {
    let why = failed(run("let n = 0; loop { n += 1; }", &[]));
    assert!(why.contains("operations"), "{why}");
    // What all its runs took together is bounded too.
    let (ran, _) = runner("let n = 0; for i in 0..1000 { n += i; } n").run(&[], 50);
    assert!(failed(ran).contains("in all"));
}

/// Deep values, deep calls and large ones end in an error, never a crash.
#[test]
fn what_runs_out_of_bounds_fails() {
    for source in [
        "let a = []; for i in 0..100000 { a = [a]; } 1",
        "let m = #{}; for i in 0..100000 { m = #{a: m}; } 1",
        "let s = \"x\"; for i in 0..64 { s += s; } 1",
        "fn f(x) { f(x + 1) } f(0)",
        "let a = []; for i in 0..100000 { a.push(i); } 1",
    ] {
        assert!(matches!(run(source, &[]), Ran::Failed(_)), "{source}");
    }
}

#[test]
fn what_a_script_prints_is_bounded() {
    let Ran::Done { printed, .. } = run(r#"for i in 0..5000 { print("0123456789"); }"#, &[]) else { panic!() };
    assert!(printed.chars().count() < PRINTED_MOST + 100, "{}", printed.len());
    assert!(printed.ends_with("is left out.)\n"));
}

/// No `eval`, clock, modules or undeclared names: the script doesn't compile, and says why.
#[test]
fn what_a_script_may_not_use_is_not_there() {
    assert!(Runner::new(r#"eval("1")"#, &TOOLS, 0).is_err());
    assert!(Runner::new(r#"import "x" as y;"#, &TOOLS, 0).is_err());
    assert!(Runner::new("print(nothing_declared)", &TOOLS, 0).is_err_and(|e| e.contains("nothing_declared")));
    assert!(matches!(run("timestamp()", &[]), Ran::Failed(_)));
}

/// A script written as Rust or Python is told how Rhai differs, with why it doesn't compile.
#[test]
fn a_script_that_doesnt_compile_is_told_how_rhai_differs() {
    for source in [r#"move_messages(ids: ["m1"], folder: "archive")"#, "let ids = [1, 2].iter().map(|n| n).collect::<Vec<_>>();"] {
        let why = Runner::new(source, &TOOLS, 0).err().unwrap_or_default();
        assert!(why.contains("doesn't compile") && why.contains("no named arguments"), "{why}");
    }
}

/// The example the model is shown runs: its finding, then its proposal, then its end.
#[test]
fn the_example_the_model_is_shown_runs() {
    let found = json!({"messages": [
        {"id": "m1", "unread": true, "when": "Mon 09:00", "subject": "Invoice"},
        {"id": "m2", "unread": false, "when": "Sun 10:00", "subject": "Receipt"}], "total": 2});
    let find = call("find_messages", json!({"query": "from:acme.example", "limit": 50}));
    let mut log = vec![(find, Answer::Gave(found))];
    let Ran::Needs(propose) = run(EXAMPLE, &log) else { panic!("{:?}", run(EXAMPLE, &log)) };
    assert_eq!(propose, call("move_messages", json!({"ids": ["m1"], "folder": "archive"})));
    log.push((propose, Answer::Gave(json!({"proposed": "Move 1 message to Archive"}))));
    assert_eq!(run(EXAMPLE, &log), Ran::Done { printed: "Mon 09:00: Invoice\nMove 1 message to Archive\n".into(), value: json!(1) });
}

/// `source` run to its end against `answers`, its calls' in turn: each call it makes, and what
/// it came to. `params`: what a kept script was called with.
fn run_through(source: &str, params: Option<&Value>, answers: &[Answer]) -> (Vec<Call>, Ran) {
    let mut runner = Runner::with(source, With { library: &[], params }, &TOOLS, 0).unwrap_or_else(|why| panic!("{why}"));
    let mut log: Vec<(Call, Answer)> = Vec::new();
    loop {
        match runner.run(&log, OPS_ALL).0 {
            Ran::Needs(call) => {
                let answer = answers.get(log.len()).cloned().unwrap_or_else(|| panic!("no answer for {call:?}"));
                log.push((call, answer));
            }
            ended => return (log.into_iter().map(|(call, _)| call).collect(), ended),
        }
    }
}

/// The loop the model is shown runs: a list gone through, a map built, a key tested with `in`.
#[test]
fn the_loop_the_model_is_shown_runs() {
    let from = |email: &str| json!({"from": {"name": "", "email": email}});
    let found = json!({"messages": [from("zoe@studio.example"), from("sam@studio.example"), from("zoe@studio.example")], "total": 3});
    let (calls, ran) = run_through(EXAMPLE_LOOP, None, &[Answer::Gave(found)]);
    assert_eq!(calls, [call("find_messages", json!({"query": "is:unread", "limit": 50}))]);
    assert_eq!(ran, Ran::Done { printed: String::new(), value: json!({"zoe@studio.example": 2, "sam@studio.example": 1}) });
}

/// JSON read and written as the model is shown: a JSON null is `()`, and a map goes out as JSON.
#[test]
fn the_json_the_model_is_shown_runs() {
    let (calls, ran) = run_through(EXAMPLE_JSON, None, &[]);
    assert!(calls.is_empty());
    assert_eq!(ran, Ran::Done { printed: String::new(), value: json!(r#"{"id":7,"note":"none"}"#) });
}

/// The error caught as the model is shown: the read that fails is skipped, the script goes on.
#[test]
fn the_error_the_model_is_shown_is_caught() {
    let source = format!("let ids = [\"m1\", \"m2\"];\n{EXAMPLE_ERROR}");
    let answers = [Answer::Failed("the message couldn't be downloaded".into()), Answer::Gave(json!({"text": "Due Friday"}))];
    let (calls, ran) = run_through(&source, None, &answers);
    assert_eq!(calls, [call("read_message", json!({"id": "m1"})), call("read_message", json!({"id": "m2"}))]);
    assert_eq!(ran, Ran::Done { printed: "skipped m1: the message couldn't be downloaded\n".into(), value: json!(1) });
}

/// The request the model is shown for a kept script runs: its header holds the secret's
/// placeholder, its body is JSON, and the answer's JSON is read; another status is an error.
#[test]
fn the_request_the_model_is_shown_runs() {
    let params = json!({"since": "2026-12-01"});
    let key = mailcraft_model::ScriptSecret::placeholder("orders_key");
    let answered = |status: u16, body: &str| Answer::Gave(json!({"status": status, "headers": {}, "body": body, "evidence": "responseBody"}));
    let answers = [Answer::Gave(json!(key)), answered(200, r#"{"orders": [{"id": 41}, {"id": 42}]}"#)];
    let (calls, ran) = run_through(EXAMPLE_HTTP, Some(&params), &answers);
    let request = json!({"url": "https://api.example.com/orders", "method": "POST",
        "headers": {"Authorization": format!("Bearer {key}"), "Content-Type": "application/json"}, "body": r#"{"since":"2026-12-01"}"#});
    assert_eq!(calls, [call("secret", json!({"name": "orders_key"})), call("http", request)]);
    assert_eq!(ran, Ran::Done { printed: String::new(), value: json!([41, 42]) });
    let (_, ran) = run_through(EXAMPLE_HTTP, Some(&params), &[Answer::Gave(json!(key)), answered(503, "")]);
    assert!(failed(ran).contains("orders: HTTP 503"));
}

/// Every example the model is shown passes the check it's told to use, and is in what it's told.
#[test]
fn every_example_checks_and_is_told() {
    let reach = super::Reach { http: true, browser: false };
    let told = super::tool(&[], &[], reach).description;
    for (example, body) in [(EXAMPLE, false), (EXAMPLE_LOOP, false), (EXAMPLE_JSON, false), (EXAMPLE_HTTP, true)] {
        assert_eq!(super::check::check(example, body), super::check::Checked::default(), "{example}");
        assert!(told.contains(example), "{example}");
    }
    assert!(told.contains(EXAMPLE_ERROR));
    assert!(!super::tool(&[], &[], super::Reach::default()).description.contains(EXAMPLE_HTTP), "a request is shown only where one may be made");
}

/// `ask` takes its text as any value: a string, data (as JSON), or `()` (a field a map
/// hasn't got) as none.
#[test]
fn ask_takes_any_value_as_its_text() {
    let asked = |about: &str| match run(&format!(r#"ask("Urgent?", {about})"#), &[]) {
        Ran::Needs(c) => c.input["text"].clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(asked(r#""Due Friday""#), json!("Due Friday"));
    assert_eq!(asked("#{subject: \"Invoice\"}"), json!(r#"{"subject":"Invoice"}"#));
    assert_eq!(asked("()"), json!(""));
}

#[test]
fn what_it_printed_before_it_failed_comes_with_why() {
    let why = failed(run(r#"print("got here"); throw "no more""#, &[]));
    assert!(why.contains("no more") && why.contains("got here"), "{why}");
}

#[test]
fn values_nested_past_the_depth_taken_across_are_left_out() {
    let deep = (0..100).fold(json!(1), |v, _| json!([v]));
    let back = to_json(&to_script(&deep));
    let mut depth = 0;
    let mut v = &back;
    while let Some(inner) = v.as_array().and_then(|a| a.first()) {
        depth += 1;
        v = inner;
    }
    assert!(depth < 40, "{depth}");
}

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| json!(n)),
        (-1e12f64..1e12).prop_filter("not whole", |f| f.fract() != 0.0).prop_map(|f| json!(f)),
        ".{0,12}".prop_map(Value::String),
    ];
    leaf.prop_recursive(4, 32, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::btree_map("[a-z]{1,6}", inner, 0..6).prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

/// A replace that would make a string longer than a script may hold fails before it's built:
/// Rhai's own builds it, then finds it too long, and `s.replace("", s)` of a string at the
/// limit would ask for a million times the limit.
#[test]
fn a_replace_too_long_fails_before_its_string_is_built() {
    for replace in [r#"s.replace("", s)"#, "s.replace('x', s)"] {
        let source = format!(r#"let s = "x"; for i in 0..11 {{ s += s; }} {replace}"#);
        let why = failed(run(&source, &[]));
        assert!(why.contains("replace would make a string of") && why.contains("more than the 1048576"), "{why}");
    }
}

/// A replace within the limit replaces as Rhai's does, an empty string found between each
/// character and at both ends.
#[test]
fn a_replace_within_the_limit_replaces() {
    let source = r#"let a = "a-b"; a.replace("-", "--"); let b = "ab"; b.replace("", "-"); let c = "a-b"; c.replace('-', "+"); [a, b, c]"#;
    assert_eq!(run(source, &[]), Ran::Done { printed: String::new(), value: json!(["a--b", "-a-b-", "a+b"]) });
}

/// trim and replace give the string they made, as models take them to, and still change the
/// string they're called on, as Rhai's do.
#[test]
fn trim_and_replace_give_the_string_they_made() {
    let source = r#"let s = "  YES "; let t = s.trim(); let a = "a-b"; let r = a.replace("-", "+");
        [t, s, r, a, "a-b".replace('-', '+'), "a-b".replace("-", '+'), "a-b".replace('-', "+"), "".replace("", "x")]"#;
    let made = json!(["YES", "YES", "a+b", "a+b", "a+b", "a+b", "a+b", ""]);
    assert_eq!(run(source, &[]), Ran::Done { printed: String::new(), value: made });
}

/// A field a map hasn't got is an error that says so and how to look, where Rhai gives `()`,
/// passed on without a word; a field written is there to read.
#[test]
fn a_field_a_map_hasnt_got_is_an_error_that_says_so() {
    for (source, field) in [(r#"let m = #{subject: "Hi"}; m.snippet"#, "snippet"), ("[#{a: 1}].map(|m| m.b)", "b")] {
        let why = failed(run(source, &[]));
        assert!(why.contains(&format!("Property not found: {field}")) && why.contains("print(x) shows"), "{why}");
    }
    let source = r#"let m = #{a: 1}; m.b = 2; m["c"] = 3; [m.b, m.c, "d" in m]"#;
    assert_eq!(run(source, &[]), Ran::Done { printed: String::new(), value: json!([2, 3, false]) });
}

proptest! {
    /// What a tool gives comes back to JSON as it was, through a script's values.
    #[test]
    fn json_round_trips_through_a_scripts_values(v in json_value()) {
        prop_assert_eq!(to_json(&to_script(&v)), v);
    }

    /// A script run again against the same answers comes to the same end.
    #[test]
    fn a_script_run_again_comes_to_the_same_end(v in json_value()) {
        let log = [(call("find_messages", json!({})), Answer::Gave(v))];
        let source = "let f = find_messages(); print(`${f}`); f";
        prop_assert_eq!(run(source, &log), run(source, &log));
    }

    /// The length a replace is checked against is never less than the string it makes.
    #[test]
    fn a_replace_is_never_longer_than_its_check(s in ".{0,40}", find in ".{0,3}", with in ".{0,6}") {
        prop_assert!(replaced_len(&s, &find, &with) >= s.replace(&find, &with).len());
    }
}

#[test]
fn a_script_cannot_catch_an_http_limit_and_continue() {
    let source = r#"try { http(#{url: "https://api.example"}) } catch { 42 }"#;
    let call = call("http", json!({"url":"https://api.example"}));
    let log = [(call, Answer::Stopped("script limit reached".into()))];
    assert_eq!(run(source, &log), Ran::Failed("script limit reached".into()));
}

#[test]
fn a_browser_script_waits_for_each_action_and_returns_the_page_result() {
    let source = r#"browser(#{action:"navigate", url:"https://example.test/"}); browser(#{action:"evaluate", expression:"document.title"})"#;
    let visit = call("browser", json!({"action":"navigate","url":"https://example.test/"}));
    let title = call("browser", json!({"action":"evaluate","expression":"document.title"}));
    assert_eq!(run(source, &[]), Ran::Needs(visit.clone()));
    let mut log = vec![(visit, Answer::Gave(Value::Null))];
    assert_eq!(run(source, &log), Ran::Needs(title.clone()));
    log.push((title, Answer::Gave(json!("Fixture title"))));
    assert_eq!(run(source, &log), Ran::Done { printed: String::new(), value: json!("Fixture title") });
    assert!(failed(run(r#"try { browser(#{action:"unknown"}) } catch { 1 }"#, &[])).contains("unknown browser action"));
}

#[test]
fn kept_browser_script_can_wait_for_a_clickable_result_and_then_click() {
    let source = r##"browser(#{action:"wait_actionable",selector:"#results"}); browser(#{action:"click",selector:"#results"})"##;
    let ready = call("browser", json!({"action":"wait_actionable","selector":"#results"}));
    let click = call("browser", json!({"action":"click","selector":"#results"}));
    assert_eq!(run(source, &[]), Ran::Needs(ready.clone()));
    assert_eq!(run(source, &[(ready.clone(), Answer::Gave(Value::Null))]), Ran::Needs(click.clone()));
    assert_eq!(
        run(source, &[(ready, Answer::Gave(Value::Null)), (click, Answer::Gave(Value::Null))]),
        Ran::Done { printed: String::new(), value: Value::Null }
    );
}

#[test]
fn browser_script_types_a_query_then_presses_enter_once() {
    let source = r##"
        browser(#{action:"click",selector:"#query"});
        browser(#{action:"type",selector:"#query",text:"fixture query"});
        browser(#{action:"press_key",key:"Enter"})
    "##;
    let mut log = Vec::new();
    for args in [
        json!({"action":"click","selector":"#query"}),
        json!({"action":"type","selector":"#query","text":"fixture query"}),
        json!({"action":"press_key","key":"Enter"}),
    ] {
        let next = call("browser", args);
        assert_eq!(run(source, &log), Ran::Needs(next.clone()));
        log.push((next, Answer::Gave(Value::Null)));
    }
    assert_eq!(run(source, &log), Ran::Done { printed: String::new(), value: Value::Null });
}

/// A plugin granted changes may propose follow-up flags and reminders, as it may marks; one
/// granted none may not.
#[test]
fn a_plugin_granted_changes_proposes_follow_ups() {
    let follow_up = call("follow_up_messages", json!({"ids": ["m0123456789"], "due": "tomorrow"}));
    let granted = mailcraft_store::plugins::Permissions { propose_changes: true, ..Default::default() };
    assert_eq!(super::permissions::allows(Some(&granted), &follow_up), Ok(()));
    let reads_only = mailcraft_store::plugins::Permissions::default();
    assert!(super::permissions::allows(Some(&reads_only), &follow_up).is_err());
}
