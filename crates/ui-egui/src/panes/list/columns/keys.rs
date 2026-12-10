//! The header's names from the keyboard (gap 32). The names are one stop, as the list is (issue
//! #175): the one the keyboard was last on. Left and Right go from name to name, Ctrl with them
//! moves a column a place, Shift with them makes it wider or narrower, each as it's drawn (the
//! other way round in a right-to-left interface). A screen reader is told what was done.

use super::*;

/// How many points Shift with an arrow makes a column wider or narrower: the gap between two.
const WIDTH_STEP: f32 = crate::sizes::GAP_S;

/// The keys a name with the keyboard keeps from egui, which would move the keyboard with them.
const ARROWS: egui::EventFilter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: false, tab: false, escape: false };

/// What a key pressed on a column's name asks; `true`: rightward, as drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    /// To the name beside it.
    Go(bool),
    /// The column a place along.
    Move(bool),
    /// Its right border moved (its left, in a right-to-left interface): wider rightward.
    Widen(bool),
}

/// What the header's names share, as laid out this frame.
pub(super) struct Keys<'a> {
    pub(super) cols: &'a Columns,
    /// The header's own id, each name's under it.
    pub(super) id: egui::Id,
    /// Drawn from the right.
    pub(super) mirrored: bool,
    /// The organisation keeps the columns as they are: they're neither moved nor widened.
    pub(super) locked: bool,
    /// How the columns are named in the folder shown.
    pub(super) naming: Naming,
    /// The width they're laid out over.
    pub(super) width: f32,
}

impl Keys<'_> {
    /// The column whose name is the header's stop: the one the keyboard was on last, while it's
    /// laid out; else the first.
    pub(super) fn stop(&self, st: &UiState) -> Option<ListColumn> {
        st.column_keys.filter(|c| self.cols.get(*c).is_some()).or_else(|| self.cols.spans.first().map(|s| s.col))
    }

    /// Whether column `c`'s name takes the keyboard: the stop's, and one the keyboard was sent to
    /// (an arrow, a screen reader), which egui would otherwise take it from at once.
    pub(super) fn focusable(&self, ui: &Ui, stop: Option<ListColumn>, c: ListColumn) -> bool {
        Some(c) == stop || ui.memory(|m| m.has_focus(self.name_id(c)))
    }

    /// The id of column `c`'s name.
    pub(super) fn name_id(&self, c: ListColumn) -> egui::Id {
        self.id.with(("name", c))
    }

    /// The keys pressed on `span`'s name, when it has the keyboard: the arrows its own, not egui's
    /// (which would take the keyboard on to whatever is beside the header).
    pub(super) fn on_name(&self, s: &Session, st: &mut UiState, ui: &Ui, span: Span, resp: &egui::Response, acts: &mut Vec<Action>) {
        if !self.locked {
            let hint =
                tl!("Left and Right go to the next column; Ctrl+Left and Ctrl+Right move it; Shift+Left and Shift+Right make it wider or narrower");
            ui.ctx().accesskit_node_builder(resp.id, |n| n.set_description(hint));
        }
        if !resp.has_focus() {
            return;
        }
        st.column_keys = Some(span.col);
        // From the next frame on, the first with it included (a filter set the usual way waits a
        // frame: an arrow pressed then took the keyboard out of the header).
        if ui.memory(|m| m.had_focus_last_frame(resp.id)) {
            ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, ARROWS));
        } else {
            ui.memory_mut(|m| m.request_focus_with_filter(resp.id, ARROWS));
        }
        let Some(ask) = asked(ui) else { return };
        let label = tl!(name(span.col, self.naming));
        match ask {
            Ask::Go(right) => {
                if let Some(next) = beside(self.cols, span.col, right != self.mirrored) {
                    ui.memory_mut(|m| m.request_focus_with_filter(self.name_id(next), ARROWS));
                    st.column_keys = Some(next);
                }
            }
            Ask::Move(right) if !self.locked => {
                if let Some(order) = step(self.cols, span.col, right != self.mirrored) {
                    let place = order.iter().position(|c| *c == span.col).map_or(0, |p| p.saturating_add(1));
                    acts.push(order_action(s, &order));
                    crate::a11y::announce(
                        ui.ctx(),
                        tf!("{column} moved to place {place} of {count}", column = label, place = place, count = order.len()),
                        false,
                    );
                }
            }
            Ask::Widen(right) if !self.locked => {
                let wider = right != self.mirrored;
                if let Some((col, width)) = self.widened(s, ui.painter(), span, wider) {
                    acts.push(Action::Run("view.listColumns", json!({"column": col.code(), "width": width.round()})));
                    let said = if wider { tf!("{column} made wider", column = label) } else { tf!("{column} made narrower", column = label) };
                    crate::a11y::announce(ui.ctx(), said, false);
                }
            }
            Ask::Move(_) | Ask::Widen(_) => {}
        }
    }

    /// The column whose width is kept, and its width, for `span` made a step wider (or
    /// narrower): its own; for the subject, which takes what the others leave, the column after
    /// it (before it, when it's last) the other way. As wide as it's then drawn, as a border
    /// dragged is (it grows only into the room the subject has past its least, and never past a
    /// column's most): a width the list wouldn't draw was kept, and said to be done, with nothing
    /// changed on screen. `None` where nothing changes.
    fn widened(&self, s: &Session, p: &egui::Painter, span: Span, wider: bool) -> Option<(ListColumn, f32)> {
        let step = if wider { WIDTH_STEP } else { -WIDTH_STEP };
        let (target, step) = if span.col == self.cols.flex {
            let at = self.cols.spans.iter().position(|s| s.col == span.col)?;
            let other = at.checked_add(1).and_then(|n| self.cols.spans.get(n)).or_else(|| at.checked_sub(1).and_then(|p| self.cols.spans.get(p)))?;
            (*other, -step)
        } else {
            (span, step)
        };
        let (least, most) = (f32::from(*COLUMN_WIDTH.start()), f32::from(*COLUMN_WIDTH.end()));
        let asked = (target.width() + step).clamp(least, most);
        let width = Columns::lay_out(s, p, self.width, Some((target.col, asked))).get(target.col)?.width();
        ((width - target.width()).abs() >= 1.0).then_some((target.col, width))
    }
}

/// The column laid out beside `col`: after it (`later`) or before it; `None` at the end.
fn beside(cols: &Columns, col: ListColumn, later: bool) -> Option<ListColumn> {
    let at = cols.spans.iter().position(|s| s.col == col)?;
    let to = if later { at.checked_add(1)? } else { at.checked_sub(1)? };
    cols.spans.get(to).map(|s| s.col)
}

/// The first of the column keys pressed this frame, taken out of the input (the others with it:
/// the columns have moved since).
fn asked(ui: &Ui) -> Option<Ask> {
    ui.input_mut(|i| {
        let mut first = None;
        i.events.retain(|e| {
            let ask = ask_of(e);
            if first.is_none() {
                first = ask;
            }
            ask.is_none()
        });
        first
    })
}

/// What key event `e` asks of a column's name: an arrow alone, with Ctrl (Cmd on a Mac) or with
/// Shift; nothing for another key, or another combination (Alt with an arrow goes back).
fn ask_of(e: &egui::Event) -> Option<Ask> {
    let egui::Event::Key { key, pressed: true, modifiers: m, .. } = e else { return None };
    let right = match key {
        egui::Key::ArrowLeft => false,
        egui::Key::ArrowRight => true,
        _ => return None,
    };
    let ctrl = m.ctrl || m.command || m.mac_cmd;
    match (ctrl, m.shift, m.alt) {
        (false, false, false) => Some(Ask::Go(right)),
        (true, false, false) => Some(Ask::Move(right)),
        (false, true, false) => Some(Ask::Widen(right)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each arrow with what it's pressed with: alone it goes, with Ctrl (or Cmd) it moves, with
    /// Shift it widens; with Alt, or Ctrl and Shift, or another key, nothing.
    #[test]
    fn the_keys_ask_as_pressed() {
        let key = |key: egui::Key, modifiers: egui::Modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let (l, r) = (egui::Key::ArrowLeft, egui::Key::ArrowRight);
        assert_eq!(ask_of(&key(r, egui::Modifiers::NONE)), Some(Ask::Go(true)));
        assert_eq!(ask_of(&key(l, egui::Modifiers::CTRL)), Some(Ask::Move(false)));
        assert_eq!(ask_of(&key(r, egui::Modifiers::MAC_CMD)), Some(Ask::Move(true)));
        assert_eq!(ask_of(&key(r, egui::Modifiers::COMMAND)), Some(Ask::Move(true)));
        assert_eq!(ask_of(&key(l, egui::Modifiers::SHIFT)), Some(Ask::Widen(false)));
        for (k, m) in [(r, egui::Modifiers::ALT), (l, egui::Modifiers::CTRL | egui::Modifiers::SHIFT), (egui::Key::ArrowUp, egui::Modifiers::NONE)] {
            assert_eq!(ask_of(&key(k, m)), None, "{k:?} {m:?}");
        }
        let released = egui::Event::Key { key: r, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE };
        assert_eq!(ask_of(&released), None);
    }
}
