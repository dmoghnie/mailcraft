//! Skills the model finds and follows by itself (`use_skill`): each one that's on is named, with
//! what it does in a line, in the tool's description, and its instructions are told the model
//! only once it switches to it (they're then said with the rest of what it's told, as a skill a
//! chat began with is). A chat that follows a skill that only reads never gets the tools that
//! change by itself: switching from it to one that may propose changes is a proposal the person
//! approves, as a change is. A skill's model is the one a chat begun with it asks; switching
//! keeps the chat's.

use mailcraft_model::{AiTool, AiToolCall, Phrase, phrase};
use serde_json::{Value, json};

use super::super::tools::Outcome;
use super::super::{Chat, RunState};
use super::{Skill, SkillTools};
use crate::Session;

/// The tool's name.
pub(in crate::session::ai::assistant) const USE_SKILL: &str = "use_skill";

/// `use_skill`, naming the skills that are on but `current`; none when there's none to switch to.
pub(in crate::session::ai::assistant) fn use_tool(skills: &[Skill], current: Option<&str>) -> Option<AiTool> {
    let offered: Vec<&Skill> = skills.iter().filter(|s| !s.off && Some(s.name.as_str()) != current).collect();
    if offered.is_empty() {
        return None;
    }
    let listed: Vec<String> = offered
        .iter()
        .map(|s| {
            let reads = if s.tools == SkillTools::Reads { " (reads only)" } else { "" };
            format!("- {}{reads}: {}", s.name, s.about)
        })
        .collect();
    let names: Vec<&str> = offered.iter().map(|s| s.name.as_str()).collect();
    Some(AiTool {
        name: USE_SKILL.into(),
        description: format!(
            "Follow one of the person's skills: instructions they keep for a kind of task. When what they ask is that kind of task, switch to it: its instructions are then told you with the rest, for the rest of this chat. From a skill that only reads, switching to one that may propose changes is itself proposed, for the person to approve. Example: {{\"name\": \"{}\"}}. The skills:\n{}",
            names.first().copied().unwrap_or_default(),
            listed.join("\n")
        ),
        schema: json!({"type": "object", "properties": {"name": {"type": "string", "enum": names, "description": "The skill's name, as listed"}}, "required": ["name"], "additionalProperties": false}),
    })
}

/// What switching to `skill` says it does, on its card.
fn what_of(skill: &str) -> Phrase {
    phrase!("Follow the skill “{skill}”", skill = skill.chars().take(60).collect::<String>())
}

impl Session {
    /// `use_skill`: chat `chat` follows the skill named, at once; or, from a skill that only
    /// reads to one that may propose changes, the switch proposed.
    pub(in crate::session::ai::assistant) fn tool_use_skill(&mut self, chat: &mut Chat, input: &Value) -> Outcome {
        let name = input.get("name").and_then(Value::as_str).map(str::trim).unwrap_or_default();
        let what = what_of(name);
        if chat.plugin_scope.is_some() {
            return Outcome::failed(&what, "a plugin's chat keeps the skill it began with".into());
        }
        self.skills_load();
        let Some(skill) = self.skill_on(name).cloned() else {
            return Outcome::failed(&what, format!("no skill named {} is on", name.chars().take(60).collect::<String>()));
        };
        if chat.skill.as_deref() == Some(skill.name.as_str()) {
            return Outcome::ran(&what, Vec::new(), "This chat follows it already.".into(), json!({"skill": skill.name}));
        }
        let reads_now = chat.skill.as_deref().and_then(|s| self.skill_on(s)).is_some_and(|s| s.tools == SkillTools::Reads);
        if reads_now && skill.tools == SkillTools::All {
            return Outcome::Proposed { what: phrase!("{switch}, which may propose changes", switch = what), messages: Vec::new() };
        }
        switched(chat, &skill);
        Outcome::ran(&what, Vec::new(), followed(&skill), json!({"skill": skill.name}))
    }

    /// The person approved `call`, a switch to a skill that may propose changes: made, if the
    /// skill is still on.
    pub(in crate::session::ai::assistant) fn skill_switch_approved(&mut self, chat: &mut Chat, call: &AiToolCall) -> (RunState, String) {
        self.skills_load();
        let name = call.input.get("name").and_then(Value::as_str).map(str::trim).unwrap_or_default();
        match self.skill_on(name).cloned() {
            Some(skill) if chat.plugin_scope.is_none() => {
                switched(chat, &skill);
                (RunState::Done, followed(&skill))
            }
            Some(_) => (RunState::Failed, "a plugin's chat keeps the skill it began with".into()),
            None => (RunState::Failed, format!("no skill named {} is on any more", name.chars().take(60).collect::<String>())),
        }
    }
}

/// `chat` follows `skill` from now on.
fn switched(chat: &mut Chat, skill: &Skill) {
    chat.skill = Some(skill.name.clone());
    chat.skill_switched = true;
}

/// What the model hears of a switch made.
fn followed(skill: &Skill) -> String {
    let tools = if skill.tools == SkillTools::Reads { " Its tools only read: nothing is proposed while it's followed." } else { "" };
    format!("This chat follows the skill “{}” now: its instructions are told you with the rest, from your next step.{tools}", skill.name)
}
