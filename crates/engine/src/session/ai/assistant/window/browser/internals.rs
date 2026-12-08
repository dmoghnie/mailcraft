//! What a page's internals panel shows: the browser actions scripts took on it and, while the
//! panel is open, the page's requests and console. All of it is held in memory, bounded, and
//! goes when the page closes: none of it is given to a model, logged or saved. What the
//! browser reports comes from the page, so every field is capped again here.
use mailcraft_model::{ScriptHttp, job::BrowserAction};
use serde_json::Value;
use std::collections::VecDeque;

/// The most script steps kept for a page.
pub const STEPS_KEPT: usize = 100;
/// The most requests, and the most console messages, kept for a page.
pub const ENTRIES_KEPT: usize = 200;
/// The longest name, selector, method, host or path kept, in characters.
const FIELD_MOST: usize = 512;
/// The longest console message or failure kept, in characters.
const TEXT_MOST: usize = 2_000;
/// The most outcome names a wait lists.
const OUTCOMES_MOST: usize = 12;

/// What a browser action acted on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepTarget {
    Nothing,
    /// An accessible role and name: `button`, `Approve proof`.
    Role {
        role: String,
        name: String,
    },
    /// A field's accessible label.
    Label(String),
    /// A CSS selector.
    Selector(String),
    /// Where a navigation went: its host and path, never its query.
    Address(String),
    Key(String),
    /// The outcomes a wait looks for, by name.
    Outcomes(Vec<String>),
}

/// What a step waits for before it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepWait {
    /// Its target to be on the page.
    Appear,
    /// Its target to take a click.
    Clickable,
    /// One of its outcomes.
    Outcome,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepOutcome {
    Running,
    Done,
    /// The script handed the page to the person.
    HandedOver,
    Failed(String),
}

/// One browser action a script took.
#[derive(Clone, Debug)]
pub struct ScriptStep {
    id: u64,
    /// Its place among the browser actions of the run that took it, from 1.
    pub index: u32,
    pub script: String,
    /// The action, as scripts name it (`click_role`).
    pub kind: &'static str,
    pub target: StepTarget,
    pub wait: Option<StepWait>,
    /// When it began, in the session clock's seconds.
    pub started: i64,
    /// When its time runs out, in the same seconds.
    pub until: i64,
    /// How long it took, in whole seconds, once done.
    pub took: Option<i64>,
    pub outcome: StepOutcome,
}

/// One request the page made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetworkEntry {
    seq: u64,
    pub method: String,
    pub status: Option<u16>,
    pub host: String,
    pub path: String,
    /// Bytes received.
    pub size: Option<u64>,
    pub failed: bool,
    /// Refused by the browser or by the sites a script may use.
    pub blocked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleEntry {
    /// As the page gave it: `log`, `warning`, `error`…
    pub level: String,
    pub text: String,
}

/// Whether the page's requests and console are being watched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Capture {
    #[default]
    Off,
    Starting,
    On,
    /// The browser can't give them.
    Unavailable,
}

#[derive(Default)]
pub struct PageInternals {
    steps: VecDeque<ScriptStep>,
    network: VecDeque<NetworkEntry>,
    console: VecDeque<ConsoleEntry>,
    capture: Capture,
    asked: Option<u64>,
}

impl PageInternals {
    /// Oldest first.
    pub fn steps(&self) -> impl DoubleEndedIterator<Item = &ScriptStep> + ExactSizeIterator {
        self.steps.iter()
    }

    pub fn network(&self) -> impl DoubleEndedIterator<Item = &NetworkEntry> + ExactSizeIterator {
        self.network.iter()
    }

    pub fn console(&self) -> impl DoubleEndedIterator<Item = &ConsoleEntry> + ExactSizeIterator {
        self.console.iter()
    }

    pub fn capture(&self) -> Capture {
        self.capture
    }

    /// The step the script is in now.
    pub fn current(&self) -> Option<&ScriptStep> {
        self.steps.back().filter(|step| step.outcome == StepOutcome::Running)
    }

    /// Step `index` (from 1) of a run of `script` begins. The run counts its own steps: a page
    /// kept for the chat holds the steps of its earlier runs too.
    pub(in crate::session::ai::assistant) fn begin(
        &mut self,
        id: u64,
        index: u32,
        script: &str,
        action: &BrowserAction,
        now: i64,
        remaining_ms: u64,
    ) {
        let Some((target, wait)) = described(action) else { return };
        let script = clean(script, FIELD_MOST);
        let limit = match action {
            BrowserAction::WaitOutcome { timeout_ms, .. } => remaining_ms.min(u64::from(*timeout_ms)),
            _ => remaining_ms,
        };
        let until = now.saturating_add(i64::try_from(limit.div_ceil(1000)).unwrap_or(i64::MAX));
        if self.steps.len() >= STEPS_KEPT {
            self.steps.pop_front();
        }
        let kind = action.name();
        self.steps.push_back(ScriptStep { id, index, script, kind, target, wait, started: now, until, took: None, outcome: StepOutcome::Running });
    }

    /// Settle step `id`; false when this page has no such step.
    pub(in crate::session::ai::assistant) fn settle(&mut self, id: u64, result: Result<(), &str>, now: i64) -> bool {
        let Some(step) = self.steps.iter_mut().rev().find(|s| s.id == id && s.outcome == StepOutcome::Running) else { return false };
        step.took = Some(now.saturating_sub(step.started).max(0));
        step.outcome = match result {
            Ok(()) => StepOutcome::Done,
            Err(why) => StepOutcome::Failed(clean(why, TEXT_MOST)),
        };
        true
    }

    pub(in crate::session::ai::assistant) fn hand_over(&mut self, id: u64, now: i64) -> bool {
        let Some(step) = self.steps.iter_mut().rev().find(|s| s.id == id && s.outcome == StepOutcome::Running) else { return false };
        step.took = Some(now.saturating_sub(step.started).max(0));
        step.outcome = StepOutcome::HandedOver;
        true
    }

    /// The person opened or closed the panel. Closing forgets what was watched.
    pub(in crate::session::ai::assistant) fn want(&mut self, on: bool) {
        if on {
            self.capture = Capture::Starting;
        } else {
            self.capture = Capture::Off;
            self.network.clear();
            self.console.clear();
        }
        self.asked = None;
    }

    pub(in crate::session::ai::assistant) fn asking(&mut self, id: u64) {
        self.asked = Some(id);
    }

    /// Take what the browser watched out of a frame of the page, so the frame keeps none of it.
    pub(in crate::session::ai::assistant) fn came(&mut self, id: u64, frame: Option<&mut Value>) {
        let inspect = frame.and_then(Value::as_object_mut).and_then(|f| f.remove("inspect"));
        let answered = self.asked == Some(id);
        if answered {
            self.asked = None;
        }
        match inspect {
            Some(delta) if delta["on"] == true && matches!(self.capture, Capture::Starting | Capture::On) => {
                self.capture = Capture::On;
                self.ingest(&delta);
            }
            // Only the answer to turning it on can say the browser has none to give.
            None if answered && self.capture == Capture::Starting => self.capture = Capture::Unavailable,
            _ => {}
        }
    }

    fn ingest(&mut self, delta: &Value) {
        let empty = Vec::new();
        for entry in delta["network"].as_array().unwrap_or(&empty).iter().take(ENTRIES_KEPT) {
            let Some(seq) = entry["seq"].as_u64() else { continue };
            let read = NetworkEntry {
                seq,
                method: clean(entry["method"].as_str().unwrap_or_default(), FIELD_MOST),
                status: entry["status"].as_u64().filter(|n| *n <= 999).and_then(|n| u16::try_from(n).ok()),
                host: clean(entry["host"].as_str().unwrap_or_default(), FIELD_MOST),
                path: clean(entry["path"].as_str().unwrap_or_default(), FIELD_MOST),
                size: entry["size"].as_u64(),
                failed: entry["failed"].as_bool().unwrap_or(false),
                blocked: entry["blocked"].as_bool().unwrap_or(false),
            };
            if let Some(known) = self.network.iter_mut().rev().find(|e| e.seq == seq) {
                *known = read;
                continue;
            }
            if self.network.len() >= ENTRIES_KEPT {
                self.network.pop_front();
            }
            self.network.push_back(read);
        }
        for entry in delta["console"].as_array().unwrap_or(&empty).iter().take(ENTRIES_KEPT) {
            if self.console.len() >= ENTRIES_KEPT {
                self.console.pop_front();
            }
            self.console.push_back(ConsoleEntry {
                level: clean(entry["level"].as_str().unwrap_or("log"), FIELD_MOST),
                text: clean(entry["text"].as_str().unwrap_or_default(), TEXT_MOST),
            });
        }
    }
}

/// What an action acts on and waits for. `None` for the pane's own input, never a step.
fn described(action: &BrowserAction) -> Option<(StepTarget, Option<StepWait>)> {
    use BrowserAction as A;
    let role = |role: &str, name: &str| StepTarget::Role { role: clean(role, FIELD_MOST), name: clean(name, FIELD_MOST) };
    let selector = |s: &str| StepTarget::Selector(clean(s, FIELD_MOST));
    let label = |s: &str| StepTarget::Label(clean(s, FIELD_MOST));
    Some(match action {
        A::Pane { .. } => return None,
        A::Navigate { url } => (StepTarget::Address(address(url)), None),
        A::Click { selector: s } | A::WaitActionable { selector: s } => (selector(s), Some(StepWait::Clickable)),
        A::WaitFor { selector: s } => (selector(s), Some(StepWait::Appear)),
        A::Type { selector: s, .. } | A::ReadText { selector: s } | A::ReadValue { selector: s } => (selector(s), None),
        A::ClickRole { role: r, name } => (role(r, name), Some(StepWait::Clickable)),
        A::ReplaceRole { role: r, name, .. } => (role(r, name), None),
        A::ClickLabel { label: l } => (label(l), Some(StepWait::Clickable)),
        A::ReplaceLabel { label: l, .. } => (label(l), None),
        A::PressKey { key } => (StepTarget::Key(clean(key, FIELD_MOST)), None),
        A::WaitOutcome { outcomes, .. } => {
            (StepTarget::Outcomes(outcomes.keys().take(OUTCOMES_MOST).map(|n| clean(n, FIELD_MOST)).collect()), Some(StepWait::Outcome))
        }
        A::Evaluate { .. }
        | A::RequestHandoff {}
        | A::CheckVerification {}
        | A::Snapshot {}
        | A::ReadTitle {}
        | A::ReadUrl {}
        | A::Screenshot {}
        | A::Tabs {}
        | A::Close {} => (StepTarget::Nothing, None),
    })
}

/// A navigation's host and path, without its query or fragment.
fn address(url: &str) -> String {
    let Some(host) = ScriptHttp::https_host(url) else { return String::new() };
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let path = rest.find('/').map_or("/", |at| rest.get(at..).unwrap_or("/"));
    clean(&format!("{}{path}", host.to_ascii_lowercase()), FIELD_MOST)
}

/// At most `most` characters, with control characters as spaces.
fn clean(text: &str, most: usize) -> String {
    text.chars().take(most).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn action(v: Value) -> BrowserAction {
        BrowserAction::parse(&v).unwrap()
    }

    #[test]
    fn steps_say_their_wait_and_settle_once() {
        let mut page = PageInternals::default();
        page.begin(1, 1, "check_proof", &action(json!({"action":"navigate","url":"https://Proofs.example/list?token=private#x"})), 100, 30_000);
        page.begin(2, 2, "check_proof", &action(json!({"action":"click_role","role":"button","name":"Approve proof"})), 101, 60_000);
        let current = page.current().unwrap();
        assert_eq!((current.index, current.kind, current.wait, current.until), (2, "click_role", Some(StepWait::Clickable), 161));
        assert_eq!(current.target, StepTarget::Role { role: "button".into(), name: "Approve proof".into() });
        assert_eq!(page.steps().next().unwrap().target, StepTarget::Address("proofs.example/list".into()));
        assert!(page.settle(2, Err("missing element"), 104));
        assert!(!page.settle(2, Ok(()), 105));
        assert!(page.current().is_none());
        let last = page.steps().last().unwrap();
        assert_eq!((last.took, &last.outcome), (Some(3), &StepOutcome::Failed("missing element".into())));
        page.begin(3, 1, "other", &action(json!({"action":"wait_outcome","outcomes":{"done":"main"},"timeout_ms":5000})), 200, 60_000);
        let wait = page.current().unwrap();
        assert_eq!((wait.index, wait.until, wait.target.clone()), (1, 205, StepTarget::Outcomes(vec!["done".into()])));
        assert!(page.hand_over(3, 201));
        page.begin(4, 2, "other", &BrowserAction::Pane { input: mailcraft_model::job::BrowserPaneAction::Frame }, 202, 1000);
        assert_eq!(page.steps().len(), 3);
    }

    #[test]
    fn steps_are_bounded_and_hostile_names_capped() {
        let mut page = PageInternals::default();
        let long = "n\u{7}".repeat(400);
        for id in 0..(STEPS_KEPT as u64 + 30) {
            page.begin(id, u32::try_from(id + 1).unwrap(), &long, &action(json!({"action":"click_label","label":"Go"})), 0, 1000);
            page.settle(id, Err(&"e".repeat(10_000)), 1);
        }
        assert_eq!(page.steps().len(), STEPS_KEPT);
        let step = page.steps().last().unwrap();
        assert_eq!(step.index as usize, STEPS_KEPT + 30);
        assert!(step.script.chars().count() <= FIELD_MOST && !step.script.contains('\u{7}'));
        assert!(matches!(&step.outcome, StepOutcome::Failed(why) if why.chars().count() <= TEXT_MOST));
    }

    #[test]
    fn watched_entries_leave_the_frame_are_bounded_and_go_when_the_panel_closes() {
        let mut page = PageInternals::default();
        let mut frame = json!({"image":"", "inspect":{"on":true,"network":[{"seq":1,"method":"GET","host":"a.example","path":"/"}]}});
        page.came(7, Some(&mut frame));
        assert!(page.network().next().is_none(), "nothing is kept until the panel asks");
        assert!(frame.get("inspect").is_none());
        page.want(true);
        page.asking(8);
        let long = "p".repeat(10_000);
        let network: Vec<Value> = (0..ENTRIES_KEPT as u64 + 20)
            .map(|seq| json!({"seq":seq,"method":"GET","host":"a.example","path":long,"status":200,"size":10}))
            .chain([json!({"method":"no seq"}), json!("junk")])
            .collect();
        let console: Vec<Value> = (0..ENTRIES_KEPT + 5).map(|i| json!({"level":"log","text":format!("{i}{long}")})).collect();
        let mut frame = json!({"image":"", "inspect":{"on":true,"network":network,"console":console}});
        page.came(8, Some(&mut frame));
        assert_eq!(page.capture(), Capture::On);
        assert!(frame.get("inspect").is_none());
        assert_eq!((page.network().len(), page.console().len()), (ENTRIES_KEPT, ENTRIES_KEPT));
        assert!(page.network().all(|e| e.path.chars().count() <= FIELD_MOST));
        assert!(page.console().all(|e| e.text.chars().count() <= TEXT_MOST));
        let mut update = json!({"inspect":{"on":true,"network":[{"seq":5,"method":"GET","host":"a.example","path":"/","status":404,"failed":true,"blocked":true}],"console":"junk"}});
        page.came(9, Some(&mut update));
        assert_eq!(page.network().len(), ENTRIES_KEPT);
        assert!(page.network().any(|e| e.status == Some(404) && e.blocked));
        page.want(false);
        assert_eq!((page.network().len(), page.console().len(), page.capture()), (0, 0, Capture::Off));
    }

    #[test]
    fn a_browser_that_gives_nothing_is_said_to_be_unable() {
        let mut page = PageInternals::default();
        page.want(true);
        page.asking(3);
        page.came(2, Some(&mut json!({"image":""})));
        assert_eq!(page.capture(), Capture::Starting);
        page.came(3, Some(&mut json!({"image":""})));
        assert_eq!(page.capture(), Capture::Unavailable);
        page.want(true);
        page.asking(4);
        page.came(4, None);
        assert_eq!(page.capture(), Capture::Unavailable);
    }
}
