//! Switch conversations without leaving the composer. Older conversations remain in history.
use super::*;
use mailcraft_engine::{AutomationOrigin, ChatHead, TraceEnd};

#[derive(Default)]
pub(super) struct Switcher {
    open: bool,
    page: usize,
    order: Vec<usize>,
}

const PAGE: usize = 4;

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
        // A background approval should be discoverable without opening history or reading chat text.
        if !a.switcher.open {
            let waiting = s.ai.assistant.heads().filter(|h| Some(h.id.as_str()) != a.chat.as_deref() && waits(s, h)).count();
            let browsers = handoffs.iter().filter(|id| a.chat.as_deref() != Some(**id)).count();
            let approvals_clicked = waiting > 0 && ui.link(format!("{} ({waiting})", tl!("Needs your approval"))).clicked();
            let browsers_clicked = browsers > 0
                && ui
                    .link(format!("{} · {} ({browsers})", tl!("Browser"), tl!("Waiting")))
                    .on_hover_text(tl!("The script is waiting for you to finish on this page."))
                    .clicked();
            if approvals_clicked || browsers_clicked {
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
        let mut waiting = Vec::new();
        let mut running = Vec::new();
        let mut rest = Vec::new();
        for (index, head) in s.ai.assistant.heads().enumerate() {
            if waits(s, head) || handoffs.contains(head.id.as_str()) {
                waiting.push(index);
            } else if s.assistant_busy(&head.id) {
                running.push(index);
            } else {
                rest.push(index);
            }
        }
        waiting.append(&mut running);
        waiting.append(&mut rest);
        a.switcher.order = waiting;
    }
    let last = count.saturating_sub(1) / PAGE;
    a.switcher.page = a.switcher.page.min(last);
    let mut picked = None;
    for index in a.switcher.order.iter().skip(a.switcher.page * PAGE).take(PAGE) {
        let Some(head) = s.ai.assistant.heads().nth(*index) else { continue };
        let mut label = head.title.clone();
        if head.automation_origin == Some(AutomationOrigin::Schedule) {
            label.push_str(&format!(" · {}", tl!("Schedule")));
        }
        if let Some(status) = state(s, head, handoffs.contains(head.id.as_str())) {
            label.push_str(&format!(" · {status}"));
        }
        let selected = a.chat.as_deref() == Some(head.id.as_str());
        let row = ui.push_id(&head.id, |ui| ui.add(egui::Button::selectable(selected, &label).truncate())).inner;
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
