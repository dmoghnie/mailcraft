//! Inspect per-run scratch usage and manage this database’s backup.
use super::*;
use crate::StorageWork;
use crate::app::agent_directory::Directory;

pub(super) fn show(d: &mut Directory, ui: &mut Ui) {
    let section = ui.collapsing(tl!("Agent storage"), |ui| {
        let ended = d.selected_ended;
        let st = &mut d.storage;
        st.poll();
        if st.busy() {
            ui.spinner();
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            return;
        }
        if let Some((id, title)) = &d.selected {
            if st.viewing != Some(*id) {
                st.pending = Some(StorageWork::Usage(*id));
                st.viewing = Some(*id);
                st.usage = None;
            }
            ui.label(title);
            if let Some(u) = &st.usage {
                ui.label(format!("{}: {} / {} B", tl!("Run scratch"), u.run, u.run_limit));
                ui.label(format!("{}: {} / {} B", tl!("Agent scratch"), u.agent, u.agent_limit));
                if u.tables > 0 {
                    tables(ui, &mut st.confirm_drop, &mut st.pending, *id, u.tables);
                    if ended {
                        keep(ui, &mut st.pending, *id, u.kept);
                    }
                }
                ui.label(tl!("Scratch limits for all runs and agents (bytes)"));
                ui.horizontal_wrapped(|ui| {
                    ui.label(tl!("Run scratch"));
                    ui.add(egui::DragValue::new(&mut st.run_limit).range(1..=1_073_741_824));
                    ui.label(tl!("Agent scratch"));
                    ui.add(egui::DragValue::new(&mut st.agent_limit).range(st.run_limit..=10_737_418_240));
                    if ui.button(tl!("Apply")).clicked() {
                        st.pending = Some(StorageWork::Limits { session: *id, run: st.run_limit, agent: st.agent_limit });
                    }
                    if ui.button(tl!("Refresh")).clicked() {
                        st.viewing = None;
                    }
                });
            }
        } else {
            st.viewing = None;
            ui.label(tl!("Select an agent run to see its storage usage."));
        }
        ui.separator();
        ui.label(tl!("Backups include agent runs, working data, limits, conversations and vector memories."));
        ui.label(tl!("Backups leave out agents' scratch tables, and restoring one drops them."));
        if let Some(path) = &st.confirm {
            ui.label(tl!("Restore this backup and replace the current agent data?"));
            ui.label(path.file_name().unwrap_or_default().to_string_lossy());
            ui.horizontal(|ui| {
                if ui.button(tl!("Cancel")).clicked() {
                    st.confirm = None;
                }
                if ui.button(tl!("Restore")).clicked()
                    && let Some(path) = st.confirm.take()
                {
                    st.pending = Some(StorageWork::Restore(path));
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                if ui.button(tl!("Save backup")).clicked() {
                    st.pick_save = true;
                }
                if ui.button(tl!("Restore from a backup…")).clicked() {
                    st.pick_restore = true;
                }
            });
        }
        if let Some(reason) = &st.error {
            ui.label(tl!("Couldn't be done"));
            ui.label(reason);
            if ui.button(tl!("Try again")).clicked() {
                st.viewing = None;
                st.error = None;
            }
        } else if st.done {
            ui.label(tl!("Done"));
        }
    });
    d.storage.opened = section.body_response.is_some();
}

/// The run's scratch tables: their size, and dropping them, asked first since it can't be undone.
fn tables(ui: &mut Ui, confirm: &mut Option<i64>, pending: &mut Option<StorageWork>, run: i64, bytes: i64) {
    ui.label(format!("{}: {bytes} B", tl!("Run tables")));
    if *confirm != Some(run) {
        if ui.button(tl!("Drop this run's tables…")).clicked() {
            *confirm = Some(run);
        }
        return;
    }
    ui.label(tl!("This run's tables and what they hold will be dropped, and can't be brought back."));
    let t = Tokens::of(ui);
    ui.horizontal(|ui| {
        if ui.button(tl!("Cancel")).clicked() {
            *confirm = None;
        }
        if widgets::dialog_button(ui, widgets::ButtonKind::Danger, "Drop tables", &t, true).clicked() {
            *confirm = None;
            *pending = Some(StorageWork::DropTables(run));
        }
    });
}

/// An ended run's tables are dropped 30 days after it ended, unless the person keeps them. Not
/// asked first: unticking it undoes it.
fn keep(ui: &mut Ui, pending: &mut Option<StorageWork>, run: i64, kept: bool) {
    ui.label(tl!("This run has ended: its tables are dropped 30 days after it ended, unless they're kept."));
    let mut keep = kept;
    if ui.checkbox(&mut keep, tl!("Keep this run's tables")).changed() {
        *pending = Some(StorageWork::KeepTables { session: run, keep });
    }
}
