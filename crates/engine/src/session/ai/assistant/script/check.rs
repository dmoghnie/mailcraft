//! A script checked without running it (issue #227): whether it compiles, and where it
//! doesn't, each place with its line, its column and what to write instead. A model that
//! writes Rhai as JavaScript or Python spent its steps finding one error a run: Rhai's compiler
//! stops at its first. So the check also reads the whole script for the habits it knows
//! ([`scan`]), and compiles it once more with those mended, for the first error past them.
//! `check_script` gives the model that; a script that doesn't compile as it's run or kept is
//! told the same.

mod scan;
#[cfg(test)]
mod tests;

use mailcraft_model::{AiTool, AiToolCall};
use serde_json::{Value, json};

use self::scan::{Spotted, mended, scan};
use super::run::{RHAI, Stop, compile_stop};
use super::*;

/// The tool's name.
pub(in crate::session::ai::assistant) const CHECK_SCRIPT: &str = "check_script";
/// The most places said: the first to fix.
const PLACES_MOST: usize = 20;

/// A place to fix: its line and column, from 1 (0: Rhai gave none), and what's wrong there
/// with what to write instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) what: String,
}

impl Place {
    fn said(&self) -> String {
        match (self.line, self.column) {
            (0, _) => format!("- {}", self.what),
            (line, 0) => format!("- line {line}: {}", self.what),
            (line, column) => format!("- line {line}, column {column}: {}", self.what),
        }
    }

    fn data(&self) -> Value {
        json!({"line": self.line, "column": self.column, "what": self.what})
    }
}

/// How a script checked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Checked {
    /// Where it doesn't compile: none, it compiles.
    pub(super) errors: Vec<Place>,
    /// What compiles but is worth a look.
    pub(super) notes: Vec<Place>,
}

impl Checked {
    pub(super) fn compiles(&self) -> bool {
        self.errors.is_empty()
    }

    /// The places to fix, a line each.
    fn listed(places: &[Place]) -> String {
        places.iter().map(Place::said).collect::<Vec<_>>().join("\n")
    }

    /// What the model is told of it.
    pub(super) fn said(&self) -> String {
        let mut out = if self.compiles() {
            "It compiles: nothing was run.".to_string()
        } else {
            format!("It doesn't compile. Fix each place, then check again:\n{}", Checked::listed(&self.errors))
        };
        if !self.notes.is_empty() {
            out.push_str(&format!("\nWorth a look, though they compile:\n{}", Checked::listed(&self.notes)));
        }
        out
    }
}

/// What a compiler's stop no habit explains is told besides, by what Rhai said.
fn hint_for(why: &str) -> &'static str {
    if why.contains("Undefined variable: params") {
        " `params` is what a kept script is called with: only keep_script's code reads it (check with kept: true)."
    } else if why.contains("Undefined variable") {
        " Declare it with let before it's used. A fn sees only its own parameters, never the script's variables: pass them in, or use a closure |x| { … }."
    } else if why.contains("Expecting ';'") {
        " Each statement ends with ; (after the } of let x = if … { … } else { … }; too)."
    } else if why.contains("reserved") {
        " Rhai keeps that word or mark for itself: it can't be used here."
    } else {
        ""
    }
}

fn place_of(f: &Spotted) -> Place {
    let what = if f.text.is_empty() { f.habit.hint().to_string() } else { format!("`{}`: {}", f.text, f.habit.hint()) };
    Place { line: f.line, column: f.column, what }
}

/// `source` checked: compiled, never run. `body`: it's a kept script's code, a function's body
/// taking `params`.
pub(super) fn check(source: &str, body: bool) -> Checked {
    let found = scan(source);
    let notes: Vec<Place> = found.iter().filter(|f| f.habit.compiles()).map(place_of).take(PLACES_MOST).collect();
    let Some(first) = compile_stop(source, body) else { return Checked { errors: Vec::new(), notes } };
    // It doesn't compile: every habit found is a place to fix.
    let habits: Vec<&Spotted> = found.iter().filter(|f| !f.habit.compiles()).collect();
    let mut errors: Vec<Place> = habits.iter().map(|f| place_of(f)).collect();
    // The compiler's own stop, and its next with the habits mended: said where no habit on
    // that line says it already.
    let again = mended(source, &habits);
    let next = if again == source { None } else { compile_stop(&again, body) };
    for stop in [Some(first), next].into_iter().flatten() {
        let Stop { line, column, why } = stop;
        let (line, column) = (line.unwrap_or(0), column.unwrap_or(0));
        if !errors.iter().any(|e| e.line == line) {
            errors.push(Place { line, column, what: format!("{why}.{}", hint_for(&why)) });
        }
    }
    errors.sort_by_key(|e| (e.line, e.column));
    errors.truncate(PLACES_MOST);
    Checked { errors, notes }
}

/// Why a script that doesn't compile isn't run, for the model: each place to fix, as the check
/// finds them; `why`, as Rhai said it, where the check finds nothing more to say.
pub(super) fn refused(source: &str, why: &str) -> String {
    let checked = check(source, false);
    if checked.compiles() {
        return format!("the script doesn't compile: {why}. {RHAI}");
    }
    format!("the script doesn't compile:\n{}\n{RHAI}", Checked::listed(&checked.errors))
}

/// Why a kept script's `code` doesn't compile, each place to fix; none: it compiles.
pub(super) fn body_refused(code: &str) -> Option<String> {
    let checked = check(code, true);
    (!checked.compiles()).then(|| format!("it doesn't compile:\n{}", Checked::listed(&checked.errors)))
}

/// `check_script`, as the model is told it.
pub(in crate::session::ai::assistant) fn check_tool() -> AiTool {
    AiTool {
        name: CHECK_SCRIPT.into(),
        description: "Check a script without running it: whether it compiles, and each place it doesn't, with its line, its column and what to write instead (null, ?:, =>, named arguments, types, string escapes). Nothing runs and nothing is proposed. Use it before run_script or keep_script when a script is long or failed to compile.".into(),
        schema: json!({"type": "object", "properties": {
            "script": {"type": "string", "description": "The script, in Rhai"},
            "kept": {"type": "boolean", "description": "It's keep_script's code: a function's body that reads `params` (false when not said)"}},
            "required": ["script"], "additionalProperties": false}),
    }
}

impl Session {
    /// `check_script`: the script compiled, never run.
    pub(in crate::session::ai::assistant) fn tool_check_script(&self, profile: &AiProfile, call: &AiToolCall) -> Outcome {
        let what = Phrase::plain(CHECK_SCRIPT);
        if !profile.scripts {
            return Outcome::failed(&what, format!("{} may not run scripts: the person decides that in AI settings", profile.name));
        }
        let source = call.input.get("script").and_then(Value::as_str).unwrap_or_default();
        if source.trim().is_empty() {
            return Outcome::failed(&what, "`script` is the script to check".into());
        }
        if source.chars().count() > SOURCE_MOST {
            return Outcome::failed(&what, format!("a script is at most {SOURCE_MOST} characters"));
        }
        let body = call.input.get("kept").and_then(Value::as_bool).unwrap_or(false);
        let checked = check(source, body);
        let places = |all: &[Place]| all.iter().map(Place::data).collect::<Vec<_>>();
        let data = json!({"compiles": checked.compiles(), "errors": places(&checked.errors), "notes": places(&checked.notes)});
        let what = if checked.compiles() { phrase!("It compiles") } else { phrase!("It doesn't compile") };
        Outcome::ran(what, Vec::new(), checked.said(), data)
    }
}
