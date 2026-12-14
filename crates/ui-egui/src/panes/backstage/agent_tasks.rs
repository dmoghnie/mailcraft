//! The agents' task board in File › Info: the tasks in one state at a time, of the session
//! selected when there is one. The person withdraws a task (asked first: it can't be undone) or
//! offers it to one session instead, and ends a session (asked first too). These are the person's
//! own actions, so no agent approval is asked.
use super::*;
use crate::app::agent_directory::tasks::Acting;
use crate::app::agent_directory::{Directory, DirectoryRow, DirectoryView, TaskAction, TaskState};

/// The board's tabs: back to the sessions, and one tab for each state.
pub(super) fn header(d: &mut Directory, state: TaskState, ui: &mut Ui) {
    ui.label(tl!("Agent tasks"));
    // The board follows the session selected: its title says whose tasks these are.
    if let Some((_, title)) = d.selected.clone() {
        ui.horizontal_wrapped(|ui| {
            ui.small(title);
            if ui.button(tl!("All tasks")).clicked() {
                d.selected = None;
                d.open(DirectoryView::Tasks(state));
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button(tl!("Agent sessions")).clicked() {
            d.selected = None;
            d.open(DirectoryView::Runs);
        }
        for tab in TaskState::ALL {
            if ui.selectable_label(tab == state, tl!(tab.label())).clicked() && tab != state {
                d.open(DirectoryView::Tasks(tab));
            }
        }
    });
}

/// One task of the board, and what the person may do to it.
pub(super) fn row(d: &mut Directory, state: TaskState, task: &DirectoryRow, ui: &mut Ui) {
    let DirectoryRow::Task { id, title, offerer, agent, for_session, for_conversation, claimer, result } = task else { return };
    let whom = match (for_session, for_conversation) {
        (Some(session), _) => format!("#{session}"),
        (None, Some(conversation)) => format!("{} #{conversation}", tl!("Conversation")),
        (None, None) => tl!("Anyone").to_string(),
    };
    ui.label(format!("#{id} {title}"));
    ui.horizontal_wrapped(|ui| {
        ui.small(format!("{} #{offerer} {agent} → {whom}", tl!("From")));
        if let Some(claimer) = claimer {
            ui.small(format!("{} #{claimer}", tl!("Claimed by")));
        }
    });
    if let Some(result) = result {
        ui.label(result);
    }
    if !state.open() {
        return;
    }
    let t = Tokens::of(ui);
    match d.acting.clone() {
        Acting::Withdrawing(task) if task == *id => {
            ui.label(tl!("This task will be withdrawn, and no one can claim it again."));
            ui.horizontal(|ui| {
                if ui.button(tl!("Cancel")).clicked() {
                    d.acting = Acting::Nothing;
                }
                if widgets::dialog_button(ui, widgets::ButtonKind::Danger, "Withdraw", &t, true).clicked() {
                    d.act(TaskAction::Withdraw(*id));
                }
            });
        }
        Acting::Reassigning(task, mut number) if task == *id => {
            let (mut chosen, mut cancelled) = (None, false);
            ui.horizontal(|ui| {
                ui.add(widgets::line_edit(&mut number).hint_text(tl!("Session number")).char_limit(19));
                let session = number.trim().parse::<i64>().ok().filter(|n| *n > 0);
                if ui.add_enabled(session.is_some(), egui::Button::new(tl!("Reassign"))).clicked() {
                    chosen = session;
                }
                cancelled = ui.button(tl!("Cancel")).clicked();
            });
            d.acting = if cancelled { Acting::Nothing } else { Acting::Reassigning(task, number) };
            if let Some(session) = chosen {
                d.act(TaskAction::Reassign { task, session });
            }
        }
        _ => {
            ui.horizontal(|ui| {
                if ui.button(tl!("Withdraw…")).clicked() {
                    d.acting = Acting::Withdrawing(*id);
                }
                if ui.button(tl!("Reassign…")).clicked() {
                    d.acting = Acting::Reassigning(*id, String::new());
                }
            });
        }
    }
}

/// Ending a session, asked first in red: it can't be undone. Cancel leaves it as it was.
pub(super) fn confirm_end(d: &mut Directory, session: i64, ui: &mut Ui) {
    let t = Tokens::of(ui);
    ui.label(tl!("This session will end: the tasks it holds are given back, those it offered that no one claimed are withdrawn, it leaves its conversations and channels, and its agent can't use it any more."));
    ui.horizontal(|ui| {
        if ui.button(tl!("Cancel")).clicked() {
            d.acting = Acting::Nothing;
        }
        if widgets::dialog_button(ui, widgets::ButtonKind::Danger, "End session", &t, true).clicked() {
            d.end_session(session);
        }
    });
}
