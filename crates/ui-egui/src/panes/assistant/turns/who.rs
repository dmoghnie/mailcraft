//! Who is behind a decision, said the same wherever one is made (fork issue 193): who asks for
//! it (**Requested by**), on whose behalf that one works (**Working for**) and who decides
//! (**Decision owner**). A change MailCraft's AI proposes says them on its card, a command an
//! outside AI agent asks for in the asking window.
//!
//! What MailCraft knows is apart from what the requester says of itself: an outside agent is
//! named by the request's own number, MailCraft's, and the name its app gives itself follows
//! as its own say, never taken as proof of who it is.

use egui::{RichText, Ui};
use mailcraft_engine::{Chat, ReviewItem, Session, ToolRun};

use super::helpers;
use crate::theme::Tokens;

/// Who is behind a decision.
pub(crate) struct Who {
    /// Who asks, as MailCraft names it.
    pub(crate) requested_by: String,
    /// What the requester says of itself, and how its request came: a line each.
    pub(crate) said: Vec<String>,
    /// On whose behalf it works.
    pub(crate) working_for: String,
}

impl Who {
    /// A line each: who asks, what it says of itself, whom it works for, and who decides
    /// (the person at this computer: nothing is decided for them).
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut out = vec![tf!("Requested by: {who}", who = self.requested_by)];
        out.extend(self.said.iter().cloned());
        out.push(tf!("Working for: {who}", who = self.working_for));
        out.push(tf!("Decision owner: {who}", who = tl!("You")));
        out
    }

    /// Who is behind what an outside AI agent asks under `ticket`; `said`: the name its app
    /// gives itself, and that arriving mail woke it. MailCraft can't check whom it works for.
    pub(crate) fn outside(ticket: u64, said: Vec<String>) -> Who {
        Who {
            requested_by: tf!("An outside AI agent (request {n})", n = ticket),
            said,
            working_for: tl!("Not known: MailCraft can't check whom an outside agent works for").to_string(),
        }
    }
}

/// The lines, small, each wrapped.
pub(crate) fn show(ui: &mut Ui, t: &Tokens, who: &Who) {
    for line in who.lines() {
        ui.add(egui::Label::new(RichText::new(line).small().color(t.dim)).wrap());
    }
}

/// The agent chat `chat` is a conversation of, by its name: the Assistant, or one the person
/// made.
fn agent_named(s: &Session, chat: &Chat) -> String {
    match s.agent(&s.agent_of_chat(&chat.id)) {
        Some(agent) if !agent.built_in() => agent.name,
        _ => tl!("Assistant").to_string(),
    }
}

/// Who is behind the change `run` of chat `chat` (`item`: as the review inbox lists it): its
/// agent, or the helper whose work proposed it; working for the person, or for the automation
/// or open loop that started the chat.
pub(in crate::panes::assistant) fn of_change(s: &Session, chat: &Chat, run: &ToolRun, item: Option<&ReviewItem>) -> Who {
    let agent = agent_named(s, chat);
    // A helper's change is lifted into the chat that started it: the helper asks, for that
    // chat's agent.
    let delegated = run.part_of.as_deref().and_then(|owner| {
        chat.turns.iter().flat_map(|t| &t.turn.calls).find(|c| c.id == owner && c.name == helpers::DELEGATE).map(helpers::title_of)
    });
    let mut said = Vec::new();
    if let Some(from) = item.and_then(|i| i.from_mail.as_deref()).filter(|f| !f.is_empty()) {
        said.push(tf!("Started by mail from {sender}", sender = from));
    }
    let started = match (&chat.automation, &chat.loop_id) {
        (Some(name), _) => tf!("Automation “{name}”", name = name),
        (None, Some(_)) => tl!("Open loop").to_string(),
        (None, None) => tl!("You").to_string(),
    };
    match delegated {
        Some(title) => Who { requested_by: tf!("Helper: {title}", title = title), said, working_for: agent },
        None => Who { requested_by: agent, said, working_for: started },
    }
}
