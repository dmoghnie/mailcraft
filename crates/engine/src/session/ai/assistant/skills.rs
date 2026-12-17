//! Skills: what the assistant is to do in a chat, said once and kept: instructions for the
//! model, which of its tools it may use (every one, or only those that read), and the model
//! profile it asks, if one. A chat begun with a skill has its instructions told the model with
//! the rest of what it's told, and only its tools. They're kept in the data folder
//! (`ai-skills.json`), which starts with MailCraft's own, copies the person can change, turn
//! off or delete, as the kept scripts are.

use mailcraft_model::AiTool;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::tools::reads;
use crate::{CmdError, CommandSpec, Session, p};

mod switch;

pub(super) use switch::{USE_SKILL, use_tool};
/// The most skills kept.
pub const SKILLS_MOST: usize = 40;
/// The longest name, and what it does, in characters.
const NAME_MOST: usize = 60;
const ABOUT_MOST: usize = 300;
/// The longest instructions, in characters.
pub const INSTRUCTIONS_MOST: usize = 8000;
/// Where the commands are.
const WHERE: &str = "AI assistant";

/// Which of the assistant's tools a skill may use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SkillTools {
    /// Every tool: those that read, and those that propose changes.
    #[default]
    All,
    /// Only those that read: nothing is proposed.
    Reads,
}

/// A skill kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Skill {
    /// What it's called: once each.
    pub name: String,
    /// What it does, in a line, for the person.
    pub about: String,
    /// What the model is told to do.
    pub instructions: String,
    pub tools: SkillTools,
    /// The model profile a chat begun with it asks, by id; none: the one chat work goes to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Turned off: kept, but not offered.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

/// MailCraft's own skills, the ones kept until the person changes them.
pub(super) fn shipped() -> Vec<Skill> {
    let skill = |name: &str, about: &str, tools: SkillTools, instructions: &str| Skill {
        name: name.into(),
        about: about.into(),
        instructions: instructions.trim().into(),
        tools,
        profile: None,
        off: false,
    };
    vec![
        skill(
            "Catch up",
            "What came in since you last looked: who wrote, what they want, and what waits on you",
            SkillTools::Reads,
            "Find the mail that came in since the person last looked: the unread mail in their Inboxes, and the last two days'. Read what matters, then sum it up: who wrote, what they want, and what waits on the person, the most pressing first. Link each message you mention. Change nothing.",
        ),
        skill(
            "Tidy my Inbox",
            "Newsletters, notifications and old mail moved or archived, each change for you to approve",
            SkillTools::All,
            "Look through the person's Inboxes for what can leave them: newsletters and notifications already read, and mail more than a month old that was answered or needs nothing. Propose moving each group to the folder it belongs in, or to Archive, all at once, saying why for each. Never delete, and leave flagged and pinned mail, and mail from people that waits on an answer, where it is.",
        ),
        skill(
            "Answer what waits on me",
            "Replies written for the mail that waits on you, opened for you to send",
            SkillTools::All,
            "Find the mail from people that waits on an answer from the person: unanswered, asking something of them, from the last two weeks. Read each, then write a reply as the person would, short and to the point; where you'd have to guess at something (a date, a price, a yes or no), leave it out and say what's missing. Each message you write is opened for the person to send: never send.",
        ),
    ]
}

/// `s` as it's kept (trimmed), or why it can't be.
pub(super) fn checked(s: Skill) -> Result<Skill, String> {
    let name = s.name.trim().to_string();
    if name.is_empty() || name.chars().count() > NAME_MOST || name.chars().any(char::is_control) {
        return Err(format!("a skill's name is 1 to {NAME_MOST} characters, on one line"));
    }
    let about = s.about.trim().to_string();
    if about.chars().count() > ABOUT_MOST || about.chars().any(char::is_control) {
        return Err(format!("what a skill does is at most {ABOUT_MOST} characters, on one line"));
    }
    let instructions = s.instructions.trim().to_string();
    if instructions.is_empty() || instructions.chars().count() > INSTRUCTIONS_MOST {
        return Err(format!("a skill's instructions are 1 to {INSTRUCTIONS_MOST} characters"));
    }
    let profile = s.profile.filter(|p| !p.trim().is_empty());
    Ok(Skill { name, about, instructions, tools: s.tools, profile, off: s.off })
}

/// What a model asked with `skill` is told besides the rest: the one the chat began with, or
/// one it `switched` to.
pub(super) fn told(skill: &Skill, switched: bool) -> String {
    let how = if switched { "This chat follows the skill" } else { "The person began this chat with the skill" };
    format!("\n\n{how} “{}”. Do as it says:\n{}", skill.name, skill.instructions)
}

/// `all`, as `skill` lets the model have them.
pub(super) fn tools_of(skill: Option<&Skill>, all: Vec<AiTool>) -> Vec<AiTool> {
    match skill.map(|s| s.tools) {
        Some(SkillTools::Reads) => all.into_iter().filter(|t| reads(&t.name)).collect(),
        _ => all,
    }
}

impl Session {
    /// The skills read from the data folder, the first time they're wanted (MailCraft's own
    /// when none were ever kept, or the file was damaged: then it isn't written over until the
    /// person changes one).
    pub(crate) fn skills_load(&mut self) {
        if self.ai.assistant.skills.is_some() {
            return;
        }
        let read = self.store.as_ref().map(|s| mailcraft_store::plugins::Resources::Skills.load::<Skill>(s, shipped));
        let skills = match read {
            Some(Ok(Some(skills))) => skills,
            Some(Err(e)) => {
                log::warn!("the skills MailCraft's AI keeps couldn't be read: {e}");
                shipped()
            }
            _ => shipped(),
        };
        self.ai.assistant.skills = Some(skills);
    }

    /// The skills, as read so far (none before [`Session::skills_load`]).
    pub fn skills(&self) -> &[Skill] {
        self.ai.assistant.skills.as_deref().unwrap_or_default()
    }

    /// The skill named `name` that's on.
    pub(super) fn skill_on(&self, name: &str) -> Option<&Skill> {
        self.skills().iter().find(|s| s.name == name && !s.off)
    }

    /// The skills as they are now, kept in the data folder.
    fn skills_put(&mut self, skills: Vec<Skill>) -> Result<(), CmdError> {
        if let Some(store) = &self.store {
            mailcraft_store::plugins::Resources::Skills
                .save(store, &skills)
                .map_err(|e| CmdError::Failed(format!("the skills couldn't be kept: {e}")))?;
        }
        self.ai.assistant.skills = Some(skills);
        Ok(())
    }

    /// `s` kept, in place of the one named `was` (or its own name), checked first; its model
    /// must be one set up.
    fn skill_save(&mut self, s: Skill, was: Option<&str>) -> Result<Skill, CmdError> {
        let s = checked(s).map_err(CmdError::Params)?;
        if let Some(p) = &s.profile
            && self.prefs.ai.profile(p).is_none()
        {
            return Err(CmdError::Params(format!("no model profile {p}")));
        }
        self.skills_load();
        let was = was.unwrap_or(&s.name);
        let others: Vec<Skill> = self.skills().iter().filter(|k| k.name != was).cloned().collect();
        if others.iter().any(|k| k.name == s.name) {
            return Err(CmdError::Params(format!("a skill named {} is kept already", s.name)));
        }
        if others.len() >= SKILLS_MOST {
            return Err(CmdError::Failed(format!("at most {SKILLS_MOST} skills are kept: delete one first")));
        }
        // In its old place, renamed or changed; a new one last.
        let at = self.skills().iter().position(|k| k.name == was).unwrap_or(others.len());
        let mut skills = others;
        skills.insert(at.min(skills.len()), s.clone());
        self.skills_put(skills)?;
        Ok(s)
    }

    /// The skill named `name` changed by `change`, or none such.
    fn skill_change(&mut self, name: &str, change: impl Fn(&Skill) -> Option<Skill>) -> Result<(), CmdError> {
        self.skills_load();
        if !self.skills().iter().any(|k| k.name == name) {
            return Err(CmdError::Params(format!("no skill named {name} is kept")));
        }
        let skills = self.skills().iter().filter_map(|k| if k.name == name { change(k) } else { Some(k.clone()) }).collect();
        self.skills_put(skills)
    }
}

/// A skill as `skill.save` was called with.
fn skill_input(v: &Value) -> Result<Skill, CmdError> {
    let tools = match p::str(v, "tools") {
        None | Some("all") => SkillTools::All,
        Some("reads") => SkillTools::Reads,
        Some(other) => return Err(CmdError::Params(format!("`tools` is \"all\" or \"reads\", not {other}"))),
    };
    let profile = match v.get("profile") {
        None | Some(Value::Null) => None,
        Some(Value::String(p)) => Some(p.clone()),
        Some(_) => return Err(CmdError::Params("`profile` is a model profile's id, or null".into())),
    };
    Ok(Skill {
        name: p::req_str(v, "name")?.to_string(),
        about: p::str(v, "about").unwrap_or_default().to_string(),
        instructions: p::req_str(v, "instructions")?.to_string(),
        tools,
        profile,
        off: p::bool(v, "off").unwrap_or(false),
    })
}

/// The skills' commands: listed, saved, turned on or off, deleted.
pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("skill.list", "List the skills of MailCraft's AI", WHERE, |s, _| {
            s.skills_load();
            Ok(json!({"skills": s.skills()}))
        }),
        CommandSpec::new("skill.save", "Keep a skill for MailCraft's AI", WHERE, |s, v| {
            let skill = skill_input(v)?;
            let saved = s.skill_save(skill, p::str(v, "was"))?;
            Ok(json!({"skill": saved}))
        })
        .params(r#"{"name": string, "about"?: string (what it does, in a line), "instructions": string (what the model is told to do), "tools"?: "all"|"reads" (every tool, or only those that read), "profile"?: string|null (the model a chat begun with it asks; null: the one chat work goes to), "off"?: bool, "was"?: string (the name it had, to rename it)}"#),
        CommandSpec::new("skill.turn", "Turn a skill on or off", WHERE, |s, v| {
            let name = p::req_str(v, "name")?.to_string();
            let on = p::bool(v, "on").ok_or_else(|| CmdError::Params("`on` (bool) is required".into()))?;
            s.skill_change(&name, |k| Some(Skill { off: !on, ..k.clone() }))?;
            Ok(json!({"name": name, "on": on}))
        })
        .params(r#"{"name": string, "on": bool}"#),
        CommandSpec::new("skill.delete", "Delete a skill", WHERE, |s, v| {
            let name = p::req_str(v, "name")?.to_string();
            s.skill_change(&name, |_| None)?;
            Ok(json!({"deleted": name}))
        })
        .params(r#"{"name": string}"#),
    ]
}
