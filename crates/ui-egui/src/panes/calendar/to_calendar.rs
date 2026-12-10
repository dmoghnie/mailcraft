//! An event moved to another calendar of its account (gap 23), as the form's Calendar box moves
//! it (`event.update`'s `calendar`, issue #279): dragged from the calendar onto one in the side
//! pane, or from its right-click menu's Move to calendar. Undo moves it back.

use super::*;

/// What an event's box carries while it's dragged, for a calendar in the side pane to take.
#[derive(Clone, Debug)]
pub(crate) struct DraggedEvent {
    pub account: String,
    pub uid: String,
}

/// Where the side pane's calendars are, and the pass they were drawn in.
fn side_id() -> egui::Id {
    egui::Id::unique("calendar-side-calendars")
}

/// The side pane's calendars are at `rect` this pass: an event let go there goes to the calendar
/// under it, not to a day or time of the view beside it.
pub(super) fn side_pane_at(ui: &Ui, rect: Rect) {
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| d.insert_temp(side_id(), (rect, pass)));
}

/// Whether `pointer` is over the side pane's calendars, as drawn this pass or the one before (it
/// may be drawn after the view): a pane hidden since takes nothing.
pub(super) fn over_side_pane(ui: &Ui, pointer: Pos2) -> bool {
    let now = ui.ctx().cumulative_pass_nr();
    ui.ctx().data(|d| d.get_temp::<(Rect, u64)>(side_id())).is_some_and(|(r, pass)| pass.saturating_add(1) >= now && r.contains(pointer))
}

/// Whether an event's box is being dragged, carrying it.
pub(super) fn carried(ui: &Ui) -> bool {
    egui::DragAndDrop::has_payload_of_type::<DraggedEvent>(ui.ctx())
}

/// The box of the event `it` (`resp`) can be dragged onto another calendar: what it carries.
pub(super) fn carry(resp: &egui::Response, it: &AgendaItem) {
    resp.dnd_set_drag_payload(DraggedEvent { account: it.account.clone(), uid: it.uid.clone() });
}

/// The row of the calendar `calendar` of `account` (`row`), as an event is dragged over it: lit
/// up when the event can go there; let go, moved there.
pub(super) fn drop_onto(s: &Session, t: &Tokens, ui: &Ui, row: &egui::Response, account: &str, calendar: &str, acts: &mut Vec<Action>) {
    let Some(dragged) = row.dnd_hover_payload::<DraggedEvent>() else { return };
    let takes = dragged.account == account && s.move_targets(Some(account), &dragged.uid).iter().any(|c| c.id == calendar);
    if !takes {
        ui.ctx().set_cursor_icon(egui::CursorIcon::NoDrop);
        return;
    }
    ui.painter().rect(row.rect.expand(1.0), 4.0, t.accent.gamma_multiply(0.15), egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
    // Let go: left carried to the end of the frame (egui drops it then), so the view the side
    // pane may be drawn before sees it go here, not to a day of its own.
    if ui.input(|i| i.pointer.any_released()) {
        acts.push(moved_to(account, &dragged.uid, calendar));
    }
}

/// The event `uid` of `account` moved to `calendar`: that account's, as a meeting invited at two
/// of the person's addresses is in both under one uid.
fn moved_to(account: &str, uid: &str, calendar: &str) -> Action {
    Action::Run("event.update", json!({"account": account, "uid": uid, "calendar": calendar}))
}

/// The event `it`'s right-click menu (its box `resp`): Open, and Move to calendar with the
/// calendars of its account it can go to. A colleague's time taken has none.
pub(super) fn menu(s: &Session, resp: &egui::Response, it: &AgendaItem, acts: &mut Vec<Action>) {
    if it.busy_only {
        return;
    }
    crate::menus::right_click(resp, |ui| {
        if ui.button(tl!("Open")).clicked() {
            acts.extend(open(s, it));
            ui.close();
        }
        let targets = if it.task { Vec::new() } else { s.move_targets(Some(&it.account), &it.uid) };
        if targets.is_empty() {
            return;
        }
        crate::menus::submenu(ui, tl!("Move to calendar"), |ui| {
            for c in targets {
                if ui.button(calendar_name(&c.id, &c.name)).clicked() {
                    acts.push(moved_to(&it.account, &it.uid, &c.id));
                    ui.close();
                }
            }
        });
    });
}
