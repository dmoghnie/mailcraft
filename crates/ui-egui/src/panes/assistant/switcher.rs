//! Switch conversations without leaving the composer, grouped by how each stands: those that
//! need the person (with what they ask), those running (with what they're doing now), then the
//! earlier ones (a failed one in red, with why). Older conversations remain in history.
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

fn waits(s: &Session, head: &ChatHead) -> bool {
    head.waits_on_you.unwrap_or_else(|| s.ai.assistant.chat(&head.id).is_some_and(Chat::waits_on_person))
}

fn state(s: &Session, head: &ChatHead, handoff: bool) -> Option<&'static str> {
    if waits(s, head) {
        return Some(tl!("Needs your approval"));
    }
    if handoff {
        return Some(tl!("The script is waiting for you to finish on this page."));
    }
    if s.assistant_busy(&head.id) {
        return Some(tl!("Still going"));
    }
    let label = match s.latest_chat_trace(&head.id).map(|trace| trace.end) {
        Some(TraceEnd::Stopped) => tl!("Stopped"),
        Some(TraceEnd::Left | TraceEnd::Limit) => tl!("Not finished"),
        Some(TraceEnd::Failed | TraceEnd::ContextFull | TraceEnd::ProviderContextFull) => tl!("Failed"),
        Some(TraceEnd::Answered) => tl!("Completed"),
        _ if s.ai.assistant.chat(&head.id)?.error.is_some() => tl!("Failed"),
        _ => return None,
    };
    Some(label)
}

/// What a conversation asks of the person, or is doing now, or why it failed (`true`), as far
/// as the window knows: a conversation not read yet says nothing more.
fn detail(s: &Session, head: &ChatHead, group: Group) -> Option<(String, bool)> {
    let chat = s.ai.assistant.chat(&head.id)?;
    match group {
        Group::NeedsYou => {
            let proposed: Vec<_> = chat.runs.iter().filter(|r| r.state == RunState::Proposed).collect();
            let first = proposed.first()?;
            let what = if first.what.is_empty() { turns::tool_title(&first.tool).to_string() } else { first.what.clone() };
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
    // Keep the toolbar height when another chat starts so the transcript retains its scroll anchor.
    let count = s.assistant_history().heads().count();
    let multiple = count > 1;
    let was_open = a.switcher.open;
    let handoffs: std::collections::HashSet<_> = s.browser_handoff_chats().collect();
    ui.horizontal_wrapped(|ui| {
        if ui.add_enabled(multiple, egui::Button::selectable(a.switcher.open, tl!("Conversations"))).clicked() {
            a.switcher.open = !a.switcher.open;
            a.switcher.page = 0;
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
        for (index, head) in s.ai.assistant.heads().enumerate() {
            let (slot, group) = if waits(s, head) || handoffs.contains(head.id.as_str()) {
                (0, Group::NeedsYou)
            } else if s.assistant_busy(&head.id) {
                (1, Group::Running)
            } else {
                (2, Group::Earlier)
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
        let Some(head) = s.ai.assistant.heads().nth(*index) else { continue };
        if heading != Some(*group) {
            heading = Some(*group);
            ui.add_space(2.0);
            let said = ui.label(RichText::new(group.heading()).small().strong().color(t.dim));
            ui.ctx().accesskit_node_builder(said.id, |node| node.set_role(egui::accesskit::Role::Heading));
        }
        let mut label = head.title.clone();
        if head.automation_origin == Some(AutomationOrigin::Schedule) {
            label.push_str(&format!(" · {}", tl!("Schedule")));
        }
        if let Some(status) = state(s, head, handoffs.contains(head.id.as_str())) {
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
        if row.on_hover_text(&label).clicked() {
            picked = Some(head.id.clone());
        }
    }
    if let Some(id) = picked {
        a.select_chat(Some(id));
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
