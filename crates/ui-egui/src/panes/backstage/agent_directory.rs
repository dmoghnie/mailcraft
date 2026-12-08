//! Browse local agent runs, their committed events, and their conversations.
use super::*;
use crate::app::agent_directory::tasks::Acting;
use crate::app::agent_directory::{Directory, DirectoryRow, DirectoryView, TaskState};

pub(super) fn show(s: &Session, d: &mut Directory, ui: &mut Ui) {
    // Opened from the assistant's Agents view (fork issue 143): at the session it was asked for.
    let reveal = std::mem::take(&mut d.reveal).then_some(true);
    let section = egui::CollapsingHeader::new(tl!("Agent sessions")).open(reveal).show(ui, |ui| {
        if !d.opened {
            d.opened = true;
            d.load();
        }
        if let DirectoryView::Tasks(state) = d.view {
            super::agent_tasks::header(d, state, ui);
        } else if let Some((id, title)) = d.selected.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(title);
                if d.selected_ended {
                    ui.small(tl!("Ended"));
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button(tl!("Agent sessions")).clicked() {
                    d.selected = None;
                    d.open(DirectoryView::Runs);
                }
                if ui.selectable_label(d.view == DirectoryView::Events(id), tl!("Activity")).clicked() {
                    d.open(DirectoryView::Events(id));
                }
                if ui.selectable_label(matches!(d.view, DirectoryView::Conversations(_)), tl!("Conversations")).clicked() {
                    d.open(DirectoryView::Conversations(id));
                }
                // The board, of this session's tasks alone.
                if ui.button(tl!("Agent tasks")).clicked() {
                    d.open(DirectoryView::Tasks(TaskState::default()));
                }
                if !d.selected_ended && d.acting != Acting::Ending(id) && ui.button(tl!("End session…")).clicked() {
                    d.acting = Acting::Ending(id);
                }
            });
            if d.acting == Acting::Ending(id) {
                super::agent_tasks::confirm_end(d, id, ui);
            }
            if let DirectoryView::Transcript { conversation, .. } = d.view {
                ui.label(format!("{} #{conversation}", tl!("Messages in this conversation")));
            }
        } else {
            ui.horizontal(|ui| {
                if ui.add(widgets::line_edit(&mut d.search).hint_text(tl!("Search")).char_limit(160)).changed() {
                    d.open(DirectoryView::Runs);
                }
                if ui.button(tl!("Agent tasks")).clicked() {
                    d.open(DirectoryView::Tasks(TaskState::default()));
                }
            });
        }
        d.poll();
        if d.loading {
            ui.spinner();
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
        } else if d.error {
            ui.label(tl!("Couldn't be done"));
        } else if d.rows.is_empty() {
            ui.label(tl!("Nothing yet"));
        }
        let mut next_view = None;
        let when = |at| crate::i18n::date(&mailcraft_engine::model::dates::when_text(at, &s.clock));
        if let DirectoryView::Tasks(state) = d.view {
            // Taken while drawn, as a row's action changes the directory; a new page replaces them.
            let rows = std::mem::take(&mut d.rows);
            for row in &rows[..rows.len().min(20)] {
                super::agent_tasks::row(d, state, row, ui);
            }
            if !d.loading {
                d.rows = rows;
            }
        }
        // The board's rows are drawn above.
        let shown = if matches!(d.view, DirectoryView::Tasks(_)) { &[][..] } else { &d.rows[..d.rows.len().min(20)] };
        if matches!(d.view, DirectoryView::Transcript { .. }) {
            // The query takes the newest page; messages within it read as a conversation.
            for row in shown.iter().rev() {
                if let DirectoryRow::Message { id, sender, agent, body, reply_to } = row {
                    ui.horizontal_wrapped(|ui| {
                        ui.small(format!("#{id} · {} #{sender} {agent}", tl!("From")));
                        if let Some(parent) = reply_to {
                            ui.small(format!("↩ #{parent}"));
                        }
                    });
                    ui.label(body);
                }
            }
        } else {
            for row in shown {
                ui.horizontal_wrapped(|ui| match row {
                    DirectoryRow::Run { id, title, agent, at, started, ended } => {
                        let title = format!("#{id} {agent} {title}");
                        if ui.button(title.trim()).clicked() {
                            d.selected = Some((*id, title));
                            d.selected_ended = ended.is_some();
                            next_view = Some(DirectoryView::Events(*id));
                        }
                        ui.small(when(*started));
                        ui.label("→");
                        ui.small(when(*at));
                        if ended.is_some() {
                            ui.small(tl!("Ended"));
                        }
                    }
                    DirectoryRow::Event { title, at, .. } => {
                        ui.label(title);
                        ui.small(when(*at));
                    }
                    DirectoryRow::Conversation { id, group, channel } => {
                        let title = match channel {
                            Some(channel) => tf!("Channel {name}", name = channel),
                            None => format!("{} #{id}", if *group { tl!("Group chat") } else { tl!("Direct chat") }),
                        };
                        if ui.button(title).clicked()
                            && let DirectoryView::Conversations(session) = d.view
                        {
                            next_view = Some(DirectoryView::Transcript { session, conversation: *id });
                        }
                    }
                    DirectoryRow::Message { .. } | DirectoryRow::Task { .. } => {}
                });
            }
        }
        if let Some(view) = next_view {
            d.open(view);
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(!d.cursors.is_empty(), egui::Button::new(tl!("Previous"))).clicked() {
                d.cursors.pop();
                d.load();
            }
            if ui.add_enabled(d.rows.len() > 20, egui::Button::new(tl!("Next"))).clicked()
                && let Some(row) = d.rows.get(19)
            {
                d.cursors.push(row.id());
                d.load();
            }
            if ui.button(tl!("Refresh")).clicked() {
                d.load();
            }
        });
    });
    if section.body_response.is_none() {
        d.opened = false;
    }
}
