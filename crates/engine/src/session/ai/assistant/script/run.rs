//! A script's run (Rhai), pure as the engine is: no clock, files, network, modules or `eval`.
//! It runs against a log of what its calls were answered: the first call not answered yet
//! stops the run, for the session to answer (at once, or once a message came or the model
//! answered), and the script runs again from its start with that answer in the log. Each run is
//! bounded (operations, call depth, sizes, calls) and guarded against panics.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use rhai::{AST, Dynamic, Engine, EvalAltResult, Map, Position, Scope};
use serde_json::{Value, json};

use super::strings;
use super::values::{to_json, to_script};

/// Rhai as models get it wrong, writing it as Rust or Python: told with the tool, and again
/// when a script doesn't compile.
pub(crate) const RHAI: &str = "Rhai is neither Rust nor Python: it has no named arguments (find_messages(query: \"x\") doesn't compile), no iter(), collect(), :: or types. An array has map, filter, len, push and contains; for x in array { … } loops; let declares; `${x}` in backticks is a value in a string.";

/// The most calls a script makes, in all.
pub(crate) const CALLS_MOST: usize = 100;
/// The most operations one run takes, and all of a script's runs together.
const OPS_RUN: u64 = 1_000_000;
pub(crate) const OPS_ALL: u64 = 5_000_000;
/// The most a script prints, in characters: past it, the rest is left out.
pub(crate) const PRINTED_MOST: usize = 16_000;
/// Rhai's own bounds: how deep calls, expressions and values go, how large a string, array or
/// map is, how many variables and functions. Each is a bound on the native stack too: a script
/// at all of them at once ends in an error, never an overflow, on a stack of 1 MiB (a Windows
/// program's main thread), a debug build's deeper frames taking half the calls.
const CALL_LEVELS: usize = if cfg!(debug_assertions) { 16 } else { 32 };
const EXPR_DEPTH: usize = 64;
const FN_EXPR_DEPTH: usize = 32;
const DATA_DEPTH: usize = 32;
const STRING_MOST: usize = 1 << 20;
const ARRAY_MOST: usize = 10_000;
const MAP_MOST: usize = 10_000;
const VARIABLES_MOST: usize = 1_000;
const FUNCTIONS_MOST: usize = 200;

/// A call the script made: a tool's name (or `ask`, `find_tools`, `mcp`, `agents`) and what it
/// gave it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Call {
    pub name: String,
    pub input: Value,
}

/// What a call was answered: what it gave, or why it couldn't (an error the script can catch).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Answer {
    Gave(Value),
    Failed(String),
    /// A web request exceeded its limits or was refused. A Rhai catch cannot continue the run.
    Stopped(String),
}

/// How a run went.
#[derive(Debug, PartialEq)]
pub(crate) enum Ran {
    /// To its end: what it printed, and what it came to.
    Done { printed: String, value: Value },
    /// Stopped at a call not answered yet: the log's next.
    Needs(Call),
    /// Stopped: why, for the model.
    Failed(String),
}

/// What a run printed, and how many characters that is.
#[derive(Default)]
struct Printed {
    text: String,
    chars: usize,
}

/// The log a run replays, and where it is in it.
#[derive(Default)]
struct Replay {
    log: Vec<(Call, Answer)>,
    at: usize,
    /// The call not answered yet, once the run came to it.
    needs: Option<Call>,
    /// Why the run must stop, when a call did something it may not.
    stopped: Option<String>,
}

impl Replay {
    fn call(&mut self, call: Call) -> Result<Dynamic, Box<EvalAltResult>> {
        if self.needs.is_some() || self.stopped.is_some() {
            return Err(stop());
        }
        match self.log.get(self.at) {
            Some((logged, answer)) if *logged == call => {
                self.at += 1;
                match answer {
                    Answer::Stopped(why) => {
                        self.stopped = Some(why.clone());
                        Err(stop())
                    }
                    Answer::Gave(v) => Ok(to_script(v)),
                    Answer::Failed(why) => Err(Box::new(EvalAltResult::ErrorRuntime(why.as_str().into(), Position::NONE))),
                }
            }
            Some(_) => {
                self.stopped = Some("run again, the script made other calls than before".into());
                Err(stop())
            }
            None if self.at >= CALLS_MOST => {
                self.stopped = Some(format!("stopped: a script makes at most {CALLS_MOST} calls"));
                Err(stop())
            }
            None => {
                self.needs = Some(call);
                Err(stop())
            }
        }
    }
}

/// The run stops, as the script can't catch: a call waits for its answer, or may not be made.
/// (Inside a closure a built-in calls, the script could; the replay knows either way.)
fn stop() -> Box<EvalAltResult> {
    Box::new(EvalAltResult::ErrorTerminated(Dynamic::UNIT, Position::NONE))
}

/// What a script runs with besides its own code.
#[derive(Clone, Copy, Default)]
pub(crate) struct With<'a> {
    /// The saved definitions available as functions.
    pub library: &'a [super::kept::KeptScript],
    /// What a kept script was called with: the constant `params`.
    pub params: Option<&'a Value>,
}

/// A script compiled, with the engine that runs it again and again.
pub(crate) struct Runner {
    pub(super) entries: Rc<RefCell<BTreeMap<String, u64>>>,
    engine: Engine,
    ast: AST,
    params: Option<Value>,
    replay: Rc<RefCell<Replay>>,
    printed: Rc<RefCell<Printed>>,
    ops: Rc<Cell<u64>>,
}

impl Runner {
    /// `source` compiled, its calls made to `tools` (each a function taking a map, or nothing,
    /// as the tool takes its input) and `ask`; `now` is what `now()` gives (Unix seconds). Why
    /// it can't be, for the model.
    pub(crate) fn new(source: &str, tools: &[&str], now: i64) -> Result<Runner, String> {
        Runner::with(source, With::default(), tools, now)
    }

    /// As [`Runner::new`], with the kept scripts' functions and what a kept one was called with.
    pub(crate) fn with(source: &str, with: With<'_>, tools: &[&str], now: i64) -> Result<Runner, String> {
        let replay = Rc::new(RefCell::new(Replay::default()));
        let printed = Rc::new(RefCell::new(Printed::default()));
        let ops = Rc::new(Cell::new(0));
        let mut engine = bounded();
        let out = printed.clone();
        engine.on_print(move |s| say(&out, s));
        let out = printed.clone();
        engine.on_debug(move |s, _, _| say(&out, s));
        let counted = ops.clone();
        engine.on_progress(move |n| {
            counted.set(n);
            None
        });
        for name in tools.iter().map(|t| (*t).to_string()) {
            let (r, called) = (replay.clone(), name.clone());
            engine.register_fn(&name, move |m: Map| r.borrow_mut().call(Call { name: called.clone(), input: to_json(&Dynamic::from_map(m)) }));
            let (r, called) = (replay.clone(), name.clone());
            engine.register_fn(&name, move || r.borrow_mut().call(Call { name: called.clone(), input: json!({}) }));
        }
        let r = replay.clone();
        engine.register_fn("script_review_facts", move |name: &str| {
            r.borrow_mut().call(Call { name: "script_review_facts".into(), input: json!({"name":name}) })
        });
        let r = replay.clone();
        engine.register_fn(super::secrets::SECRET, move |name: &str| {
            r.borrow_mut().call(Call { name: super::secrets::SECRET.into(), input: json!({"name": name}) })
        });
        let r = replay.clone();
        engine.register_fn("http", move |m: Map| r.borrow_mut().call(Call { name: "http".into(), input: to_json(&Dynamic::from_map(m)) }));
        let r = replay.clone();
        engine.register_fn("browser", move |m: Map| {
            let input = to_json(&Dynamic::from_map(m));
            let mut replay = r.borrow_mut();
            // A page name, and a tab's number, are judged by the session, which knows the
            // route: Chrome takes a tab and no page, and says so rather than asking for
            // session: chat. Elsewhere it's parsed there as here.
            if input.get("page").is_none()
                && input.get("tab").is_none()
                && let Err(why) = mailcraft_model::job::BrowserAction::parse_request(&input)
            {
                replay.stopped = Some(why.into());
                return Err(stop());
            }
            replay.call(Call { name: "browser".into(), input })
        });
        let r = replay.clone();
        engine.register_fn("read_message", move |id: &str| r.borrow_mut().call(Call { name: "read_message".into(), input: json!({"id": id}) }));
        let r = replay.clone();
        engine.register_fn("ask", move |q: &str| r.borrow_mut().call(Call { name: "ask".into(), input: json!({"question": q}) }));
        let r = replay.clone();
        // About any value: a string as it is, `()` as none, data as JSON.
        engine.register_fn("ask", move |q: &str, about: Dynamic| {
            let text = match about.clone().into_string() {
                Ok(s) => s,
                Err(_) if about.is_unit() => String::new(),
                Err(_) => to_json(&about).to_string(),
            };
            r.borrow_mut().call(Call { name: "ask".into(), input: json!({"question": q, "text": text}) })
        });
        let r = replay.clone();
        // With a JSON Schema: the answer as data kept to it.
        engine.register_fn("ask", move |q: &str, about: Dynamic, schema: Map| {
            let text = match about.clone().into_string() {
                Ok(s) => s,
                Err(_) if about.is_unit() => String::new(),
                Err(_) => to_json(&about).to_string(),
            };
            let schema = to_json(&Dynamic::from_map(schema));
            r.borrow_mut().call(Call { name: "ask".into(), input: json!({"question": q, "text": text, "schema": schema}) })
        });
        let r = replay.clone();
        engine.register_fn("find_tools", move |q: &str| r.borrow_mut().call(Call { name: "find_tools".into(), input: json!({"query": q}) }));
        let r = replay.clone();
        engine.register_fn("find_tools", move || r.borrow_mut().call(Call { name: "find_tools".into(), input: json!({"query": ""}) }));
        let r = replay.clone();
        engine.register_fn("mcp", move |server: &str, tool: &str, args: Map| {
            r.borrow_mut()
                .call(Call { name: "mcp".into(), input: json!({"server": server, "tool": tool, "args": to_json(&Dynamic::from_map(args))}) })
        });
        let r = replay.clone();
        engine.register_fn("mcp", move |server: &str, tool: &str| {
            r.borrow_mut().call(Call { name: "mcp".into(), input: json!({"server": server, "tool": tool, "args": {}}) })
        });
        let r = replay.clone();
        engine.register_fn("agents", move |method: &str, args: Map| {
            r.borrow_mut().call(Call { name: "agents".into(), input: json!({"method": method, "args": to_json(&Dynamic::from_map(args))}) })
        });
        let r = replay.clone();
        engine.register_fn("agents", move |method: &str| {
            r.borrow_mut().call(Call { name: "agents".into(), input: json!({"method": method, "args": {}}) })
        });
        engine.register_fn("now", move || now);
        strings::register(&mut engine, STRING_MOST);
        super::values::register_json(&mut engine);
        let params = with.params.cloned();
        let own = engine.compile_with_scope(&scope_of(params.as_ref()), source).map_err(|e| super::check::refused(source, &e.to_string()))?;
        // Their functions alone: what's outside one never runs.
        let entries = Rc::new(RefCell::new(BTreeMap::<String, u64>::new()));
        // The merged AST shares its source label. Keep generated entry positions outside
        // the caller's line range so a call in user code cannot impersonate a saved entry.
        let prefix_lines = source.bytes().filter(|c| *c == b'\n').count() + 1;
        let mut library = "\n".repeat(prefix_lines);
        let mut sites = BTreeMap::new();
        let mut line = prefix_lines + 1;
        // Not one named as a tool (kept before the tool came): it would take the tool's place.
        for k in super::kept::told_kept(with.library) {
            sites.insert(line + 1, k.name.clone());
            let definition = format!("fn {}(params) {{\n__mailcraft_entry();\n{}\n}}\n", k.name, k.code);
            line += definition.bytes().filter(|c| *c == b'\n').count();
            library.push_str(&definition);
        }
        let ast = if sites.is_empty() {
            own
        } else {
            let counted = entries.clone();
            engine.register_fn("__mailcraft_entry", move |ctx: rhai::NativeCallContext| {
                if ctx.call_source() == Some("saved scripts")
                    && let Some(name) = ctx.call_position().line().and_then(|line| sites.get(&line))
                {
                    let mut counts = counted.borrow_mut();
                    *counts.entry(name.clone()).or_default() += 1;
                }
            });
            let mut functions = engine.compile(&library).map_err(|e| format!("a kept script doesn't compile: {e}"))?.clone_functions_only();
            functions.set_source("saved scripts");
            functions.merge(&own)
        };
        Ok(Runner { engine, ast, params, replay, printed, ops, entries })
    }

    /// Run the script from its start against `log`, within `ops_left` operations: how it went,
    /// and the operations it took.
    pub(crate) fn run(&mut self, log: &[(Call, Answer)], ops_left: u64) -> (Ran, u64) {
        *self.replay.borrow_mut() = Replay { log: log.to_vec(), ..Replay::default() };
        *self.printed.borrow_mut() = Printed::default();
        self.entries.borrow_mut().clear();
        self.ops.set(0);
        self.engine.set_max_operations(ops_left.clamp(1, OPS_RUN));
        let (engine, ast) = (&self.engine, &self.ast);
        let mut scope = scope_of(self.params.as_ref());
        let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.eval_ast_with_scope::<Dynamic>(&mut scope, ast)));
        let ops = self.ops.get();
        let replay = std::mem::take(&mut *self.replay.borrow_mut());
        let ran = if let Some(why) = replay.stopped {
            Ran::Failed(why)
        } else if let Some(call) = replay.needs {
            Ran::Needs(call)
        } else {
            match went {
                Ok(Ok(v)) => Ran::Done { printed: std::mem::take(&mut self.printed.borrow_mut().text), value: to_json(&v) },
                Ok(Err(e)) => Ran::Failed(with_printed(failed(&e, ops_left), &self.printed.borrow().text)),
                Err(_) => Ran::Failed("the script stopped unexpectedly".into()),
            }
        };
        (ran, ops)
    }
}

/// An engine within a script's bounds, with nothing of MailCraft's registered: what compiles
/// with it compiles for a run.
fn bounded() -> Engine {
    let mut engine = Engine::new();
    engine.disable_symbol("eval");
    engine
        .set_max_operations(OPS_RUN)
        .set_max_call_levels(CALL_LEVELS)
        .set_max_expr_depths(EXPR_DEPTH, FN_EXPR_DEPTH)
        .set_max_string_size(STRING_MOST)
        .set_max_array_size(ARRAY_MOST)
        .set_max_map_size(MAP_MOST)
        .set_max_data_depth(DATA_DEPTH)
        .set_max_variables(VARIABLES_MOST)
        .set_max_functions(FUNCTIONS_MOST)
        .set_strict_variables(true)
        .set_fail_on_invalid_map_property(true);
    engine
}

/// Where a script stops compiling, and why, as Rhai says it: its line and column, from 1
/// (none: Rhai gave no place).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stop {
    pub(super) line: Option<usize>,
    pub(super) column: Option<usize>,
    pub(super) why: String,
}

/// What starts a kept script's code when it's compiled alone: the function it's the body of.
const BODY_OPENS: &str = "fn kept(params) {\n";

/// Where `source` stops compiling, without running any of it; none: it compiles. `body`: it's
/// a kept script's code, a function's body taking `params`. Rhai's compiler stops at its first
/// error: there is never a second.
pub(super) fn compile_stop(source: &str, body: bool) -> Option<Stop> {
    let engine = bounded();
    let compiled = if body { engine.compile(format!("{BODY_OPENS}{source}\n}}")) } else { engine.compile_with_scope(&scope_of(None), source) };
    let e = compiled.err()?;
    // A body's lines are counted from its own first, not the function's.
    let line = e.1.line().map(|l| if body { l.saturating_sub(1) } else { l });
    Some(Stop { line: line.filter(|l| *l > 0), column: e.1.position(), why: e.0.to_string() })
}

/// What a script starts with: `params`, when a kept script was called with them.
fn scope_of(params: Option<&Value>) -> Scope<'static> {
    let mut scope = Scope::new();
    if let Some(p) = params {
        scope.push_constant("params", to_script(p));
    }
    scope
}

/// Why a run failed, and what it printed before.
fn with_printed(why: String, printed: &str) -> String {
    if printed.trim().is_empty() { why } else { format!("{why}\nWhat it printed before:\n{}", printed.trim_end()) }
}

/// Said with a field a map hasn't got: Rhai would give `()`, passed on without a word (to `ask`
/// as no text, compared as false), so it's an error, and the model is told how to look.
const NO_FIELD: &str = "A field a map hasn't got can't be read: print(x) shows the fields of x, and \"name\" in x says whether it has one.";

/// What a run that failed says, for the model.
fn failed(e: &EvalAltResult, ops_left: u64) -> String {
    match e {
        EvalAltResult::ErrorTooManyOperations(_) if ops_left < OPS_RUN => {
            format!("stopped: the script's runs took more than {OPS_ALL} operations in all")
        }
        EvalAltResult::ErrorTooManyOperations(_) => format!("stopped: the script took more than {OPS_RUN} operations"),
        e if matches!(e.unwrap_inner(), EvalAltResult::ErrorPropertyNotFound(..)) => {
            format!("the script failed: {e}. {NO_FIELD}")
        }
        e => format!("the script failed: {e}"),
    }
}

/// `s` printed, on a line of its own, while the output has room; once it's full, a line says
/// the rest was left out.
fn say(out: &RefCell<Printed>, s: &str) {
    let mut out = out.borrow_mut();
    let room = PRINTED_MOST.saturating_sub(out.chars);
    if room == 0 {
        return;
    }
    let line: String = s.chars().take(room).collect();
    let chars = line.chars().count();
    out.text.push_str(&line);
    out.text.push('\n');
    out.chars = out.chars.saturating_add(chars).saturating_add(1);
    if out.chars >= PRINTED_MOST {
        out.text.push_str(&format!("(What it printed past {PRINTED_MOST} characters is left out.)\n"));
    }
}
