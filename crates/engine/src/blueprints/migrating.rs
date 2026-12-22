//! Each automation gets an agent of its name, with it as the agent's one trigger: the first time
//! agents are read (the migration), and again for any automation found without one since (kept
//! by an older MailCraft, brought by a plugin, or whose agent's record was lost).
//!
//! Why an agent each, and not every automation a trigger of the Assistant: what an automation
//! is always allowed to do is said per automation, and one agent for all would merge those.
//!
//! What an adopted automation's agent may use:
//! - One that never had an agent gets what automations always had ([`Grants::open`]), so it
//!   runs exactly as before.
//! - One whose agent is gone (it names an id no agent has), and every one when the agents' file
//!   was lost (`reset`), gets an agent with nothing granted: the person may have narrowed the one
//!   lost, and making it again wide would widen it silently.
//! - One an older MailCraft dropped the id of is given back the agent made for its name, as that
//!   agent is.

use super::{AGENTS_MOST, Agent, NAME_MOST, id_ok, name_taken, number_of};

/// An automation, as far as adopting it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    /// The automation's name: each one's own.
    pub name: String,
    /// The agent it names, by id.
    pub agent: Option<String>,
    /// The plugin that brought it, by id; none: the person's own.
    pub plugin: Option<String>,
}

/// What adopting came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adopted {
    /// Every agent, those there before first, as they were.
    pub agents: Vec<Agent>,
    /// The number the next agent made takes: past every one given so far.
    pub next: u32,
    /// The automations given an agent, by name, and its id: to be kept with them.
    pub links: Vec<(String, String)>,
    /// How many agents were made.
    pub made: usize,
    /// How many of those were made with nothing granted, in place of one lost.
    pub narrowed: usize,
    /// How many automations got none: there are [`AGENTS_MOST`] agents already.
    pub left: usize,
}

/// What an agent made for an automation named `name` is called: the name, or the name and
/// "(automation)" where an agent has it already (the Assistant's own too), so two boxes never
/// read the same.
fn called(agents: &[Agent], name: &str) -> String {
    if !name_taken(agents, name, None) {
        return name.to_string();
    }
    let fitted = |tail: &str| {
        let room = NAME_MOST.saturating_sub(tail.chars().count());
        format!("{}{tail}", name.chars().take(room).collect::<String>().trim_end())
    };
    let first = fitted(" (automation)");
    if !name_taken(agents, &first, None) {
        return first;
    }
    (2..=AGENTS_MOST + 2).map(|n| fitted(&format!(" (automation {n})"))).find(|c| !name_taken(agents, c, None)).unwrap_or(first)
}

/// `agents` and every one of `triggers` that has none given one: the module's words say which.
/// `next` is the number the file kept for the next agent; `reset`, the agents' file was lost
/// after agents were first made. Doing it again changes nothing.
pub fn adopt(agents: Vec<Agent>, next: u32, triggers: &[Trigger], reset: bool, now: i64) -> Adopted {
    let named = triggers.iter().filter_map(|t| t.agent.as_deref()).filter_map(number_of);
    let kept = agents.iter().filter_map(|a| number_of(&a.id));
    let next = named.chain(kept).map(|n| n.saturating_add(1)).fold(next.max(1), u32::max);
    let mut out = Adopted { agents, next, ..Adopted::default() };
    for t in triggers {
        if t.agent.as_ref().is_some_and(|id| out.agents.iter().any(|a| &a.id == id)) {
            continue;
        }
        // The agent made for its name that no other automation holds: an older MailCraft kept
        // the automation without its agent's id.
        let held = |id: &str| triggers.iter().any(|o| o.name != t.name && o.agent.as_deref() == Some(id));
        let linked = |id: &str| out.links.iter().any(|(_, to)| to == id);
        let own = out.agents.iter().find(|a| a.origin.automation() == Some(t.name.as_str()) && !held(&a.id) && !linked(&a.id));
        if let Some(a) = own {
            out.links.push((t.name.clone(), a.id.clone()));
            continue;
        }
        if out.agents.len() >= AGENTS_MOST {
            out.left += 1;
            continue;
        }
        // Its id kept where it named one, so what points at it still does.
        let lost = t.agent.as_ref().filter(|id| id_ok(id));
        let id = match lost {
            Some(id) => id.clone(),
            None => {
                let id = format!("a{}", out.next);
                out.next = out.next.saturating_add(1);
                id
            }
        };
        let open = !reset && t.agent.is_none();
        let name = called(&out.agents, &t.name);
        out.agents.push(Agent::for_automation(id.clone(), name, &t.name, t.plugin.as_deref(), open, now));
        out.made += 1;
        out.narrowed += usize::from(!open);
        if t.agent.as_deref() != Some(id.as_str()) {
            out.links.push((t.name.clone(), id));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprints::ASSISTANT_NAME;

    #[test]
    fn an_agent_named_as_the_assistant_says_it_is_an_automations() {
        assert_eq!(called(&[], "Morning digest"), "Morning digest");
        assert_eq!(called(&[], ASSISTANT_NAME), "Assistant (automation)");
        assert_eq!(called(&[], "assistant"), "assistant (automation)", "whatever its capitals");
        let long = "x".repeat(NAME_MOST);
        let one = Agent::for_automation("a1".into(), long.clone(), &long, None, true, 0);
        let again = called(&[one], &long);
        assert_eq!(again.chars().count(), NAME_MOST, "within the longest name: {again}");
        assert!(again.ends_with(" (automation)"), "{again}");
    }
}
