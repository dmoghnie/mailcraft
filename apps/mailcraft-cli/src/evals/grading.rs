//! How a question's run is graded: checks on the tools the model called, what they gave back,
//! the changes it proposed and its answer, read from the chat as `assistant.chat` shows it;
//! and, when a judge is given, a model's verdict against the question's rubric.

use serde_json::Value;

/// The most of an answer and a rubric a judge is given, in characters.
const JUDGED_MOST: usize = 8_000;

/// What a run is checked for. Words are matched without regard to case.
#[derive(Debug, Default)]
pub(super) struct Checks {
    /// Tools it must call, and tools it mustn't.
    called: Vec<String>,
    not_called: Vec<String>,
    /// For each group, one of its words in what the tools gave back (the right mail was found).
    found: Vec<Vec<String>>,
    /// For each group, one of its words in the answer; and words it mustn't say.
    says: Vec<Vec<String>>,
    not_says: Vec<String>,
    /// A change it must propose: its tool, and a word its card says.
    proposes: Option<(String, String)>,
    /// The most steps (answers calling tools) it may take.
    max_steps: Option<usize>,
}

fn words(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_lowercase).collect()).unwrap_or_default()
}

fn groups(v: &Value) -> Vec<Vec<String>> {
    v.as_array().map(|a| a.iter().map(words).collect()).unwrap_or_default()
}

impl Checks {
    /// The checks a question set gives (`checks`): what isn't a check is an error, so a typo
    /// doesn't pass unchecked.
    pub(super) fn of(v: &Value) -> Result<Checks, String> {
        let known = ["called", "notCalled", "found", "says", "notSays", "proposes", "maxSteps"];
        if let Some(bad) = v.as_object().and_then(|m| m.keys().find(|k| !known.contains(&k.as_str()))) {
            return Err(format!("no check `{bad}`: {}", known.join(", ")));
        }
        let proposes = v.get("proposes").map(|p| {
            let tool = p.get("tool").and_then(Value::as_str).unwrap_or_default().to_string();
            (tool, p.get("says").and_then(Value::as_str).unwrap_or_default().to_lowercase())
        });
        if proposes.as_ref().is_some_and(|(tool, _)| tool.is_empty()) {
            return Err("`proposes` names no tool".into());
        }
        Ok(Checks {
            called: words(&v["called"]),
            not_called: words(&v["notCalled"]),
            found: groups(&v["found"]),
            says: groups(&v["says"]),
            not_says: words(&v["notSays"]),
            proposes,
            max_steps: v.get("maxSteps").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()),
        })
    }

    /// The checks `chat` (as `assistant.chat` shows it) fails, each said; none: it passed.
    pub(super) fn failed(&self, chat: &Value) -> Vec<String> {
        let runs = chat["runs"].as_array().cloned().unwrap_or_default();
        let tools: Vec<String> = runs.iter().filter_map(|r| r["tool"].as_str()).map(str::to_lowercase).collect();
        let gave = runs.iter().filter_map(|r| r["result"].as_str()).collect::<Vec<_>>().join("\n").to_lowercase();
        let answer = answer_of(chat).to_lowercase();
        let mut failed = Vec::new();
        for t in self.called.iter().filter(|t| !tools.contains(t)) {
            failed.push(format!("didn't call {t}"));
        }
        for t in self.not_called.iter().filter(|t| tools.contains(t)) {
            failed.push(format!("called {t}"));
        }
        for g in self.found.iter().filter(|g| !g.iter().any(|w| gave.contains(w))) {
            failed.push(format!("the tools found none of {g:?}"));
        }
        for g in self.says.iter().filter(|g| !g.iter().any(|w| answer.contains(w))) {
            failed.push(format!("the answer says none of {g:?}"));
        }
        for w in self.not_says.iter().filter(|w| answer.contains(w.as_str())) {
            failed.push(format!("the answer says {w}"));
        }
        if let Some((tool, says)) = &self.proposes {
            let proposed = runs.iter().any(|r| {
                r["state"] == "proposed" && r["tool"].as_str() == Some(tool) && r["what"].as_str().is_some_and(|w| w.to_lowercase().contains(says))
            });
            if !proposed {
                failed.push(format!("didn't propose {tool} saying {says:?}"));
            }
        }
        let steps = chat["turns"].as_array().map_or(0, |t| t.iter().filter(|t| t["calls"].as_array().is_some_and(|c| !c.is_empty())).count());
        if let Some(most) = self.max_steps.filter(|m| steps > *m) {
            failed.push(format!("{steps} steps, past {most}"));
        }
        if let Some(e) = chat["error"].as_str() {
            failed.push(format!("error: {e}"));
        }
        failed
    }
}

/// The model's last answer with text in `chat`.
pub(super) fn answer_of(chat: &Value) -> String {
    chat["turns"]
        .as_array()
        .and_then(|turns| turns.iter().rev().find(|t| t["role"] == "assistant" && t["text"].as_str().is_some_and(|x| !x.trim().is_empty())))
        .and_then(|t| t["text"].as_str())
        .unwrap_or_default()
        .to_string()
}

/// What a judge is told.
pub(super) const JUDGE_SYSTEM: &str = "You grade an email assistant's answer against a rubric. Reply with PASS if the answer meets the rubric, else FAIL, then a short reason on the same line.";

/// What a judge is asked about `answer`, against `rubric`.
pub(super) fn judge_question(rubric: &str, question: &str, answer: &str) -> String {
    let cut = |s: &str| s.chars().take(JUDGED_MOST).collect::<String>();
    format!("Rubric: {}\n\nThe person asked: {}\n\nThe assistant answered:\n{}", cut(rubric), cut(question), cut(answer))
}

/// A judge's verdict: passed, or why not (what it said).
pub(super) fn verdict(said: &str) -> Result<(), String> {
    let first = said.split_whitespace().next().unwrap_or_default().trim_matches(|c: char| !c.is_ascii_alphabetic());
    if first.eq_ignore_ascii_case("pass") { Ok(()) } else { Err(format!("the judge: {}", said.trim().chars().take(200).collect::<String>())) }
}
