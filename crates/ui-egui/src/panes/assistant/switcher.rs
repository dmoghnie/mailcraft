//! Switch conversations without leaving the composer, grouped by how each stands: those that
//! need the person (with what they ask), those running (with what they're doing now), then the
//! earlier ones (a failed one in red, with why). Older conversations remain in history. The
//! chats of open loops aren't among them: Open loops opens each from its loop.
use super::*;
use mailcraft_engine::{AutomationOrigin, ChatHead, RunState, TraceEnd};

#[derive(Default)]
pub(super) struct Switcher {
    open: bool,
    page: usize,
    order: Vec<(usize, Group)>,
}

const PAGE: usize = 4;

/// How a conversation stands, as the switcher groups them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    NeedsYou,
    Running,
    Earlier,
}

impl Group {
    fn heading(self) -> &'static str {
        match self {
            Group::NeedsYou => tl!("Needs you"),
            Group::Running => tl!("Running"),
            Group::Earlier => tl!("Earlier"),
        }
    }
}

/// What a chat is called in its lists: a locked one's name is sealed in it (gap 41).
pub(super) fn chat_name(head: &ChatHead) -> String {
    match head.title.trim() {
        "" if head.locked => tl!("Locked chat").to_string(),
        "" => tl!("New chat").to_string(),
        _ => head.title.clone(),
    }
}

/// Why a locked chat doesn't open.
pub(super) fn locked_why() -> &'static str {
    tl!("This chat is encrypted with a key this computer's keychain doesn't have. It opens only on the computer it was kept on. You can delete it.")
}

fn waits(s: &Session, head: &ChatHead) -> bool {
    head.waits_on_you.unwrap_or_else(|| s.ai.assistant.chat(&head.id).is_some_and(Chat::waits_on_person))
}

/// How a conversation stands: the one reading of it the switcher and the Agents view share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Standing {
    /// A change waits for the person's approval.
    Approval,
    /// A script of it handed the person a page to finish on.
    Handoff,
    Running,
    Stopped,
    NotFinished,
    Failed,
    Completed,
    /// Nothing known: a conversation not read yet, or never asked.
    Quiet,
}

impl Standing {
    /// How conversation `head` stands; `handoff`: a script of it handed the person a page.
    pub(super) fn of(s: &Session, head: &ChatHead, handoff: bool) -> Standing {
        if waits(s, head) {
            return Standing::Approval;
        }
        if handoff {
            return Standing::Handoff;
        }
        if s.assistant_busy(&head.id) {
            return Standing::Running;
        }
        match s.latest_chat_trace(&head.id).map(|trace| trace.end) {
            Some(TraceEnd::Stopped) => Standing::Stopped,
            Some(TraceEnd::Left | TraceEnd::Limit) => Standing::NotFinished,
            Some(TraceEnd::Failed | TraceEnd::ContextFull | TraceEnd::ProviderContextFull) => Standing::Failed,
            Some(TraceEnd::Answered) => Standing::Completed,
            _ if s.ai.assistant.chat(&head.id).is_some_and(|c| c.error.is_some()) => Standing::Failed,
            _ => Standing::Quiet,
        }
    }

    /// How it stands, in words (none: nothing to say).
    pub(super) fn said(self) -> Option<&'static str> {
        Some(match self {
            Standing::Approval => tl!("Needs your approval"),
            Standing::Handoff => tl!("The script is waiting for you to finish on this page."),
            Standing::Running => tl!("Still going"),
            Standing::Stopped => tl!("Stopped"),
            Standing::NotFinished => tl!("Not finished"),
            Standing::Failed => tl!("Failed"),
            Standing::Completed => tl!("Completed"),
            Standing::Quiet => return None,
        })
    }

    fn group(self) -> Group {
        match self {
            Standing::Approval | Standing::Handoff => Group::NeedsYou,
            Standing::Running => Group::Running,
            Standing::Stopped | Standing::NotFinished | Standing::Failed | Standing::Completed | Standing::Quiet => Group::Earlier,
        }
    }
}

/// What a conversation standing as `standing` asks of the person, or is doing now, or why it
/// failed (`true`), as far as the window knows: a conversation not read yet says nothing more.
pub(super) fn said_of(s: &Session, head: &ChatHead, standing: Standing) -> Option<(String, bool)> {
    detail(s, head, standing.group())
}

/// What a conversation asks of the person, or is doing now, or why it failed (`true`), as far
/// as the window knows: a conversation not read yet says nothing more.
fn detail(s: &Session, head: &ChatHead, group: Group) -> Option<(String, bool)> {
    let chat = s.ai.assistant.chat(&head.id)?;
    match group {
        Group::NeedsYou => {
            let proposed: Vec<_> = chat.runs.iter().filter(|r| r.state == RunState::Proposed).collect();
            let first = proposed.first()?;
            let what = if first.what.is_empty() { turns::tool_title(&first.tool).to_string() } else { turns::run_line(first) };
            let more = proposed.len().saturating_sub(1);
            Some((if more > 0 { format!("{what} · {}", tf!("{n} more waiting", n = more)) } else { what }, false))
        }
        Group::Running => doing(s, chat).map(|d| (d, false)),
        Group::Earlier => chat.error.as_ref().filter(|_| failed(s, chat)).map(|e| (widgets::shorten(e, 120), true)),
    }
}

/// Whether a conversation's latest reply failed, as [`state`] says it.
fn failed(s: &Session, chat: &Chat) -> bool {
    match s.latest_chat_trace(&chat.id).map(|trace| trace.end) {
        Some(TraceEnd::Failed | TraceEnd::ContextFull | TraceEnd::ProviderContextFull) => true,
        Some(TraceEnd::Stopped | TraceEnd::Left | TraceEnd::Limit | TraceEnd::Answered) => false,
        Some(TraceEnd::Going) | None => chat.error.is_some(),
    }
}

/// What a running conversation is doing now: waiting for a download, an answer or a server;
/// answering or thinking; else the step it took last.
fn doing(s: &Session, chat: &Chat) -> Option<String> {
    if let Some(run) = chat.runs.iter().rev().find(|r| r.state == RunState::Waiting) {
        return Some(turns::waiting_for(chat, run).to_string());
    }
    if let Some((text, thinking)) = s.ai.assistant.asking(&chat.id).and_then(|q| s.ai.part(q)) {
        if !text.trim().is_empty() {
            return Some(tl!("Answering…").to_string());
        }
        if !thinking.trim().is_empty() {
            return Some(tl!("Thinking…").to_string());
        }
    }
    trail::latest_step(chat).map(|run| tf!("Last step: {step}", step = turns::tool_title(&run.tool)))
}

pub(super) fn show(s: &mut Session, a: &mut AssistantUi, ui: &mut Ui) {
    // The expanded assistant's Agents tab lists the conversations inside their agents: a
    // "Conversations" heading over its tabs said the same again (issue #235).
    if a.expanded && a.agents_open {
        a.switcher.open = false;
        return;
    }
    // Keep the toolbar height when another chat starts so the transcript retains its scroll anchor.
    let count = s.assistant_history().listed().count();
    let multiple = count > 1;
    let was_open = a.switcher.open;
    let handoffs: std::collections::HashSet<_> = s.browser_handoff_chats().collect();
    ui.horizontal_wrapped(|ui| {
        if ui.add_enabled(multiple, egui::Button::selectable(a.switcher.open, tl!("Conversations"))).clicked() {
            a.switcher.open = !a.switcher.open;
            a.switcher.page = 0;
        }
        // The narrow pane has no room for the views' tabs: the Agents view is reached here.
        if !a.expanded && ui.add(egui::Button::selectable(a.agents_open, tl!("Agents"))).clicked() {
            a.agents_open = !a.agents_open;
            a.switcher.open = false;
        }
        // A browser waiting on the person in the background is found without reading the chat;
        // approvals waiting elsewhere are listed in the Waiting for you banner or rail.
        if !a.switcher.open {
            let browsers = handoffs.iter().filter(|id| a.chat.as_deref() != Some(**id)).count();
            let browsers_clicked = browsers > 0
                && ui
                    .link(format!("{} · {} ({browsers})", tl!("Browser"), tl!("Waiting")))
                    .on_hover_text(tl!("The script is waiting for you to finish on this page."))
                    .clicked();
            if browsers_clicked {
                a.switcher.open = true;
                a.switcher.page = 0;
            }
        }
    });
    if !multiple || !a.switcher.open {
        return;
    }
    // Keep keyboard targets in place while work finishes. Reopening or adding a chat refreshes
    // the ordering. The engine exposes a reverse slice iterator, so nth reads one header directly.
    if !was_open || a.switcher.order.len() != count {
        let mut groups: [Vec<(usize, Group)>; 3] = Default::default();
        for (index, head) in s.ai.assistant.listed().enumerate() {
            let group = Standing::of(s, head, handoffs.contains(head.id.as_str())).group();
            let slot = match group {
                Group::NeedsYou => 0,
                Group::Running => 1,
                Group::Earlier => 2,
            };
            if let Some(g) = groups.get_mut(slot) {
                g.push((index, group));
            }
        }
        a.switcher.order = groups.into_iter().flatten().collect();
    }
    let last = count.saturating_sub(1) / PAGE;
    a.switcher.page = a.switcher.page.min(last);
    let t = Tokens::of(ui);
    let mut picked = None;
    let mut heading = None;
    for (index, group) in a.switcher.order.iter().skip(a.switcher.page * PAGE).take(PAGE) {
        let Some(head) = s.ai.assistant.listed().nth(*index) else { continue };
        if heading != Some(*group) {
            heading = Some(*group);
            ui.add_space(2.0);
            let said = ui.label(RichText::new(group.heading()).small().strong().color(t.dim));
            ui.ctx().accesskit_node_builder(said.id, |node| node.set_role(egui::accesskit::Role::Heading));
        }
        let mut label = chat_name(head);
        if head.locked {
            label.push_str(&format!(" · {}", tl!("Locked")));
        }
        if head.automation_origin == Some(AutomationOrigin::Schedule) {
            label.push_str(&format!(" · {}", tl!("Schedule")));
        }
        if let Some(status) = Standing::of(s, head, handoffs.contains(head.id.as_str())).said() {
            label.push_str(&format!(" · {status}"));
        }
        let detail = detail(s, head, *group);
        let failed = detail.as_ref().is_some_and(|(_, failed)| *failed);
        let selected = a.chat.as_deref() == Some(head.id.as_str());
        let text = if failed { RichText::new(&label).color(t.danger) } else { RichText::new(&label) };
        let row = ui.push_id(&head.id, |ui| ui.add(egui::Button::selectable(selected, text).truncate())).inner;
        if let Some((said, _)) = &detail {
            ui.ctx().accesskit_node_builder(row.id, |node| node.set_description(said.as_str()));
            ui.add(egui::Label::new(RichText::new(said).small().color(if failed { t.danger } else { t.dim })).wrap());
        }
        let hover = if head.locked { locked_why().to_string() } else { label };
        if row.on_hover_text(hover).clicked() && !head.locked {
            picked = Some(head.id.clone());
        }
    }
    if let Some(id) = picked {
        a.show_chat(Some(id));
        a.switcher.open = false;
        a.focus = true;
    }
    if last > 0 {
        ui.horizontal(|ui| {
            if ui.add_enabled(a.switcher.page > 0, egui::Button::new(tl!("Previous"))).clicked() {
                a.switcher.page -= 1;
            }
            ui.label(tf!("Page {n}", n = a.switcher.page + 1));
            if ui.add_enabled(a.switcher.page < last, egui::Button::new(tl!("Next"))).clicked() {
                a.switcher.page += 1;
            }
        });
    }
}
