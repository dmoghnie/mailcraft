//! The check on its own: every habit it knows is found where it's written and told with what to
//! write instead, a script that compiles is never said to have an error, and it never panics.

use proptest::prelude::*;

use super::scan::{Habit, scan};
use super::{Checked, check, refused};

/// The place said of `habit` in `source`: its line and column.
fn place(source: &str, habit: Habit) -> Option<(usize, usize)> {
    scan(source).into_iter().find(|f| f.habit == habit).map(|f| (f.line, f.column))
}

/// What the check says of `source`, which doesn't compile.
fn said(source: &str) -> String {
    let checked = check(source, false);
    assert!(!checked.compiles(), "{source} compiles");
    checked.said()
}

/// The four habits a live chat lost its steps to, each told where it is and what to write.
#[test]
fn null_the_ternary_arrows_and_named_arguments_are_hinted() {
    let null = said("let found = null;\nfound");
    assert!(null.contains("- line 1, column 13: `null`: Rhai has no null: nothing is ()"), "{null}");
    let ternary = said("let n = 3;\nlet size = n > 2 ? \"big\" : \"small\";\nsize");
    assert!(ternary.contains("- line 2, column 18: `?`: Rhai has no ?: operator: if is an expression"), "{ternary}");
    let arrow = said("let ids = [1, 2].map(m => m + 1);\nids");
    assert!(arrow.contains("- line 1, column 24: `=>`: A function is |x| x + 1"), "{arrow}");
    let arrow = said("let add = (a, b) => a + b;\nadd");
    assert!(arrow.contains("line 1, column 18: `=>`"), "{arrow}");
    let named = said("find_messages(query: \"is:unread\", limit: 5)");
    assert!(named.contains("- line 1, column 15: `query`: Rhai has no named arguments: a tool takes ONE map"), "{named}");
    assert!(named.contains("line 1, column 35: `limit`"), "every one of them: {named}");
    let python = said("find_messages(query=\"is:unread\")");
    assert!(python.contains("line 1, column 15: `query`: Rhai has no named arguments"), "{python}");
}

/// Every error at once, not the compiler's first alone: each habit through the whole script,
/// and the first error past them.
#[test]
fn every_place_is_said_at_once() {
    let source = "let a = null;\nlet b = None;\nlet c = a === b;\nlet text = \"\\d+\";\nlet d = [1, 2\nd";
    let checked = check(source, false);
    let lines: Vec<usize> = checked.errors.iter().map(|e| e.line).collect();
    assert_eq!(lines, [1, 2, 3, 4, 6], "{}", checked.said());
    let said = checked.said();
    assert!(said.contains("line 4, column 13: `\\d`: In a \"string\" only"), "{said}");
    // Past the habits, what the compiler stops at: said as Rhai says it.
    assert!(said.contains("- line 6, column 1: Expecting ',' to separate the items of this array literal"), "{said}");
}

/// Each habit is found where it's written.
#[test]
fn each_habit_is_found_where_it_is() {
    for (source, habit, at) in [
        ("let x: int = 1;", Habit::Type, (1, 6)),
        ("fn f(a: int) { a }", Habit::Type, (1, 6)),
        ("fn f(a) -> int { a }", Habit::Type, (1, 9)),
        ("let s = 'storyboard';", Habit::Quotes, (1, 9)),
        ("let s = \"a\\/b\";", Habit::Escape, (1, 11)),
        ("let s = \"it\\'s\";", Habit::Escape, (1, 12)),
        ("let s = \"two\nlines\";", Habit::LineInString, (1, 9)),
        ("function f(a) { a }", Habit::Function, (1, 1)),
        ("def f(a):", Habit::Function, (1, 1)),
        ("var x = 1;", Habit::Var, (1, 1)),
        ("if a and b { }", Habit::Logic, (1, 6)),
        ("if not a { }", Habit::Logic, (1, 4)),
        ("let t = True;", Habit::Bool, (1, 9)),
        ("if a { } elif b { }", Habit::ElseIf, (1, 10)),
        ("a !== b", Habit::StrictEquals, (1, 3)),
        ("i++;", Habit::Increment, (1, 2)),
        ("let x = 1;\n  # a note\nx", Habit::HashComment, (2, 3)),
        ("let m = {subject: \"Hi\"};", Habit::MapLiteral, (1, 9)),
        ("let m = {\"subject\": \"Hi\"};", Habit::MapLiteral, (1, 9)),
        ("for (let i = 0; i < 3; i++) { }", Habit::CFor, (1, 5)),
        ("let v = Vec::new();", Habit::Path, (1, 12)),
        ("list.length", Habit::Length, (1, 6)),
        ("m.len > 2", Habit::Len, (1, 3)),
        ("m?.subject", Habit::Guard, (1, 2)),
        ("m.subject ?? \"\"", Habit::Guard, (1, 11)),
    ] {
        assert_eq!(place(source, habit), Some(at), "{source}");
        assert!(!habit.hint().is_empty());
    }
}

/// What reads as a habit but is Rhai's own is left alone: a switch's cases, a map's keys, a
/// field's name, a loop with its index, what a string or a comment holds, a raw string.
#[test]
fn rhais_own_is_not_taken_for_a_habit() {
    for source in [
        "switch 1 { 1 => \"a\", _ => \"b\" }",
        "let m = #{not: 1, and: 2, or: 3, length: 4}; m.not + m.and",
        "for (x, i) in [1, 2] { print(i); }",
        "let s = \"null ? a => b :: c\"; let t = `'two' === \\d ${s}`; // var x = None\n/* def f(): # */ s",
        "let s = #\"a \\d \"quoted\" 'x'\"#; s",
        "let c = 'x'; let n = '\\n'; c",
        "let a = [1, 2]; a.len() + a.filter(|n| n > 1).len()",
        "let s = \"a \"\"quoted\"\" word\"; s",
        "let f = |a, b| a - -b; f.call(1, 2)",
    ] {
        let found: Vec<Habit> = scan(source).into_iter().map(|f| f.habit).collect();
        assert!(found.is_empty(), "{source}: {found:?}");
        assert_eq!(check(source, false), Checked::default(), "{source}");
    }
}

/// A script that compiles is never said to have an error, whatever reads as a habit in it; what
/// compiles but fails as it runs is said as worth a look.
#[test]
fn what_compiles_has_no_errors_only_notes() {
    let checked = check("let list = [1, 2];\nlet n = list.length;\nlet m = #{a: 1};\nm.len", false);
    assert!(checked.compiles());
    let said = checked.said();
    assert!(said.starts_with("It compiles: nothing was run.\nWorth a look, though they compile:"), "{said}");
    assert!(said.contains("- line 2, column 14: `length`: Rhai counts with .len()"), "{said}");
    assert!(said.contains("- line 4, column 3: `len`: Write .len() with its ()"), "{said}");
    // A name that reads as a habit, declared: it compiles, and nothing is said of it.
    assert_eq!(check("let None = 1; let or = 2; None + or", false), Checked::default());
}

/// A kept script's code is a function's body: it reads `params`, and its places are counted by
/// its own lines. Checked as a script to run, `params` is told as a kept script's.
#[test]
fn a_kept_scripts_code_is_checked_as_a_functions_body() {
    let code = "let days = params.days;\nlet old = null;\ndays";
    let checked = check(code, true);
    assert_eq!(checked.errors.iter().map(|e| (e.line, e.column)).collect::<Vec<_>>(), [(2, 11)], "{}", checked.said());
    assert!(check("let days = if \"days\" in params { params.days } else { 3 };\nreturn days;", true).compiles());
    let top = said("params.days");
    assert!(top.contains("line 1, column 1: Undefined variable: params. `params` is what a kept script is called with"), "{top}");
}

/// What the compiler stops at beyond the habits is told with what usually causes it.
#[test]
fn a_compilers_stop_is_told_with_its_usual_cause() {
    let outer = said("let limit = 5;\nfn over(n) { n > limit }\nover(6)");
    assert!(
        outer.contains("line 2, column 18: Undefined variable: limit. Declare it with let") && outer.contains("A fn sees only its own parameters"),
        "{outer}"
    );
    let semicolon = said("let x = 1\nlet y = 2;\nx + y");
    assert!(semicolon.contains("line 2, column 1: Expecting ';' to terminate this statement. Each statement ends with ;"), "{semicolon}");
}

/// A script that doesn't compile as it's run is told every place too, then how Rhai differs.
#[test]
fn a_run_refused_says_every_place() {
    let why = refused("let a = null;\nlet b = a ? 1 : 2;", "as Rhai said it");
    assert!(why.starts_with("the script doesn't compile:\n- line 1, column 9: `null`"), "{why}");
    assert!(why.contains("- line 2, column 11: `?`") && why.contains("Rhai is neither Rust nor Python"), "{why}");
}

proptest! {
    /// Whatever it's given, the check ends without a panic, its places inside the script.
    #[test]
    fn the_check_survives_anything(source in "(?s).{0,200}", body in any::<bool>()) {
        let checked = check(&source, body);
        let lines = source.lines().count().max(1) + 2;
        for place in checked.errors.iter().chain(&checked.notes) {
            prop_assert!(place.line <= lines, "{place:?}");
        }
    }

    /// Made of the marks the scan reads by, too.
    #[test]
    fn the_check_survives_its_own_marks(source in "[\"'`#\\\\{}()\\[\\]?=>:.,;a-z0-9 \n/*!+-]{0,80}") {
        let _ = check(&source, false);
        let _ = check(&source, true);
    }
}
