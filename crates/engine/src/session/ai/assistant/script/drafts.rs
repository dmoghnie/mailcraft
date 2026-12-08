//! Scripts outside agents wrote and reviewed in the agents' store, kept once the person approves
//! one in the window. The store holds drafts and reviews; the plugin library stays the one home
//! of kept scripts, and a draft kept there carries who wrote it and who reviewed it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::kept::{KeptScript, ScriptCreator, ScriptParam};
use crate::{CmdError, Session};

/// The most reviews kept with a script.
const REVIEWS_KEPT: usize = 64;
/// The longest names and notes kept, as the agents' store bounds them.
const AGENT_MOST: usize = 80;
const RUN_MOST: usize = 160;
const NOTES_MOST: usize = 8192;

/// An agent session, as it named itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScriptAgent {
    pub session: i64,
    pub agent: String,
    pub run: String,
}

/// Another session's review of a draft.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScriptReview {
    pub reviewer: ScriptAgent,
    /// `keep`, `change` or `reject`.
    pub verdict: String,
    pub notes: String,
}

/// Who wrote the draft a script was kept from, and who reviewed it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScriptAuthorship {
    /// The draft's number in the agents' store.
    pub draft: i64,
    pub author: ScriptAgent,
    pub reviews: Vec<ScriptReview>,
    /// Its text came from a message's content.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_mail: bool,
}

/// A proposed draft, as the agents' store gives it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Proposed {
    id: i64,
    author: ScriptAgent,
    name: String,
    about: String,
    #[serde(default)]
    params: Vec<ScriptParam>,
    source: String,
    #[serde(default)]
    base_script: Option<String>,
    /// The revision of `base_script` the draft was written against.
    #[serde(default)]
    base_revision: Option<String>,
    from_mail: bool,
    state: String,
    #[serde(default)]
    reviews: Vec<ScriptReview>,
}

fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

fn agent(a: ScriptAgent) -> ScriptAgent {
    ScriptAgent { session: a.session, agent: cut(&a.agent, AGENT_MOST), run: cut(&a.run, RUN_MOST) }
}

fn review(r: ScriptReview) -> ScriptReview {
    let verdict = if ["keep", "change", "reject"].contains(&r.verdict.as_str()) { r.verdict } else { String::new() };
    let mut notes = r.notes;
    if notes.len() > NOTES_MOST {
        let end = (0..=NOTES_MOST).rev().find(|i| notes.is_char_boundary(*i)).unwrap_or(0);
        notes.truncate(end);
    }
    ScriptReview { reviewer: agent(r.reviewer), verdict, notes }
}

impl Session {
    /// The revision of the kept script `name`, as a draft that changes it records it: `None` when
    /// none is kept by that name.
    pub fn kept_script_revision(&mut self, name: &str) -> Option<String> {
        self.script_base(&serde_json::json!({ "name": name }))
    }

    /// Keep a draft agents proposed, the person having approved it in the window: a kept script
    /// in the plugin library, checked as any is, with its author and reviews recorded alongside.
    /// A draft that changes a kept script replaces it, and only as it was when the draft was
    /// written; one that changes none never takes a kept script's name. Its name, as kept.
    pub fn keep_agent_draft(&mut self, draft: &Value) -> Result<String, CmdError> {
        let d: Proposed = serde_json::from_value(draft.clone()).map_err(|_| CmdError::Params("not a proposed agent script".into()))?;
        if d.state != "proposed" || d.id <= 0 || d.author.session <= 0 {
            return Err(CmdError::Params("the agent script isn't waiting for your answer".into()));
        }
        // As the assistant's own proposals (`keep_of`): a kept script is replaced only by a draft
        // that names it, written against it as it is now (the stale-edit check).
        match d.base_script.as_deref() {
            None if self.kept_script_revision(&d.name).is_some() => {
                return Err(CmdError::Params(format!("{} is kept already: an agent's draft replaces a kept script only by naming it", d.name)));
            }
            None => {}
            Some(base) => match self.kept_script_revision(base) {
                None => return Err(CmdError::Params("the original script is no longer available".into())),
                Some(now) if d.base_revision.as_deref() != Some(now.as_str()) => {
                    return Err(CmdError::Params(format!("{base} changed after the agent wrote the draft: nothing was kept")));
                }
                Some(_) => {}
            },
        }
        let authorship = ScriptAuthorship {
            draft: d.id,
            author: agent(d.author),
            reviews: d.reviews.into_iter().take(REVIEWS_KEPT).map(review).collect(),
            from_mail: d.from_mail,
        };
        let script = KeptScript {
            name: d.name,
            about: d.about,
            params: d.params,
            code: d.source,
            creator: ScriptCreator::Agent,
            agent_created: true,
            authorship: Some(authorship),
            ..Default::default()
        };
        self.kept_save(script, d.base_script.as_deref()).map(|kept| kept.name)
    }
}
