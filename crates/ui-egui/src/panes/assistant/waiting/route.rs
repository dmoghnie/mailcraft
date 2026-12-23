//! Review from the keyboard (fork issue 192). Each row of Waiting for you is a stop of its own
//! that tells a screen reader what its decision needs next, or what holds it ([`next_step`]).
//! One row is selected, by which decision it is ([`DecisionId`]), never by where it's listed:
//! listed in another order, the selection stays on its decision; decided, it goes to the one
//! that came after it, and the keyboard follows it to that row (a row, never a button) only if
//! it was in the row decided. Where the list has no row for it (the banner leaves the chat
//! shown's own to its cards), the selection is kept, with the keyboard, for when it has one. Next decision (`review.next`, Ctrl+Shift+D) steps through them
//! from anywhere. A decision that arrives never moves the selection or the keyboard, and a key
//! held down never presses a button it wasn't pressed on ([`held`]).

use egui::Ui;

use super::rows::{By, DecisionId, Item, Ticket};
use super::together;

/// What a row's decision needs next, or what holds it: its description for a screen reader.
pub(super) fn next_step(item: &Item) -> String {
    let next = match &item.by {
        By::Call { .. } => tl!("Allow or deny it here"),
        By::Card { .. } => tl!("Decide it in this chat"),
        By::Open => tl!("Open the chat to decide it"),
        By::Loop(_) => tl!("Open the loop to decide it"),
        By::Ticket(Ticket { front: true, .. }) => tl!("Answer it in the window that asks"),
        // A proposal, a script, or anything read in full first: shown in the asking window.
        By::Ticket(Ticket { proposal, there, .. }) if *proposal || *there => tl!("Show it to answer it"),
        By::Ticket(_) => tl!("Allow or deny it here"),
        By::Ended { withdrawn: true, .. } => tl!("Withdrawn: nothing ran"),
        By::Ended { withdrawn: false, .. } => tl!("Expired: nothing ran"),
    };
    let holds = match &item.by {
        By::Call { alone: Some(why), .. } => Some(together::alone_said(*why)),
        By::Ticket(Ticket { later: true, .. }) => Some(tl!("Put off")),
        _ => None,
    };
    match holds {
        Some(holds) => format!("{holds} · {next}"),
        None => next.to_string(),
    }
}

/// Whether a key is being held down this frame (it repeats): a button isn't pressed by one. A
/// decision made with Enter takes its row away, and the key still held must not answer
/// whatever takes its place.
pub(crate) fn held(ui: &Ui) -> bool {
    ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { repeat: true, pressed: true, .. })))
}

/// Which decision is selected in Waiting for you, and where the keyboard goes.
#[derive(Default)]
pub(crate) struct Route {
    /// The decision selected, by what's underneath it.
    pub(crate) selected: Option<DecisionId>,
    /// The decisions as last listed, in order: where the selection goes once its own is decided.
    order: Vec<DecisionId>,
    /// The selected row takes the keyboard next frame: the person asked (the route's key), or
    /// the row they were in was decided.
    pub(crate) focus: bool,
    /// The keyboard was in the selected row, or on one of its buttons, when it was last drawn.
    pub(super) within: bool,
    /// The selected decision isn't listed as a row where the list is drawn now (the banner
    /// leaves the chat shown's own to its cards) and had the keyboard when it last was: its row
    /// takes it again once it's listed (the rail, as the window widens).
    parked: bool,
}

impl Route {
    /// The decisions listed are `now`: a selection whose decision is gone goes to the next that
    /// was listed after it and still waits, else the last before it; one still listed stays,
    /// wherever it's listed now. What arrived changes nothing.
    pub(crate) fn restore(&mut self, now: &[DecisionId]) {
        if let Some(gone) = self.selected.as_ref().filter(|d| !now.contains(d)) {
            let at = self.order.iter().position(|d| d == gone);
            let next = at.and_then(|at| {
                let after = self.order.get(at.saturating_add(1)..).unwrap_or_default().iter().find(|d| now.contains(d));
                after.or_else(|| self.order.get(..at).unwrap_or_default().iter().rev().find(|d| now.contains(d)))
            });
            self.selected = next.cloned();
            // The keyboard follows only from the row decided, and only to a row.
            self.focus = self.within && self.selected.is_some();
            self.within = false;
            self.parked = false;
        }
        self.order = now.to_vec();
    }

    /// The decisions `ids` are listed but have no row where the list is drawn now: one of them
    /// selected stays selected, and the keyboard it had (or was on its way to have) is its
    /// row's once it has one. Meanwhile nothing waits for a row that isn't there.
    pub(super) fn unlisted<'a>(&mut self, mut ids: impl Iterator<Item = &'a DecisionId>) {
        if !self.selected.as_ref().is_some_and(|d| ids.any(|id| id == d)) {
            return;
        }
        let (had, due) = (std::mem::take(&mut self.within), std::mem::take(&mut self.focus));
        self.parked |= had || due;
    }

    /// Whether the selected row, being drawn, takes the keyboard: asked for, or its own again.
    pub(super) fn takes_keyboard(&mut self) -> bool {
        let (asked, own) = (std::mem::take(&mut self.focus), std::mem::take(&mut self.parked));
        asked || own
    }

    /// The keyboard is in the row of decision `id`: it's the one selected (but while the
    /// keyboard is on its way to the row just selected: the row it's leaving doesn't take the
    /// selection back).
    pub(super) fn keyboard_in(&mut self, id: &DecisionId) {
        if self.focus {
            return;
        }
        if self.selected.as_ref() != Some(id) {
            self.parked = false;
            self.selected = Some(id.clone());
        }
    }

    /// The next decision listed after the one selected (`back`: before it), round to the first;
    /// with none selected, the first (the last). It's selected, and takes the keyboard.
    pub(crate) fn step(&mut self, back: bool) -> Option<&DecisionId> {
        let n = self.order.len();
        if n == 0 {
            self.selected = None;
            return None;
        }
        let at = self.selected.as_ref().and_then(|d| self.order.iter().position(|o| o == d));
        let to = match (at, back) {
            (None, false) => 0,
            (None, true) => n.saturating_sub(1),
            (Some(at), false) => at.saturating_add(1) % n,
            (Some(at), true) => at.checked_sub(1).unwrap_or(n.saturating_sub(1)),
        };
        self.selected = self.order.get(to).cloned();
        self.focus = self.selected.is_some();
        self.selected.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket(n: u64) -> DecisionId {
        DecisionId::Ticket(n)
    }

    /// The selection is a decision, not a place: listed in another order it stays; decided, it
    /// goes to the one that came after it, as they were listed, and with none after, the one
    /// before; a decision that arrives moves nothing.
    #[test]
    fn the_selection_is_restored_by_which_decision_it_is() {
        let mut r = Route::default();
        r.restore(&[ticket(1), ticket(2), ticket(3)]);
        assert_eq!(r.step(false), Some(&ticket(1)));
        assert_eq!(r.step(false), Some(&ticket(2)));
        // Sorted the other way round, and one arrived: still the second.
        r.focus = false;
        r.restore(&[ticket(9), ticket(3), ticket(2), ticket(1)]);
        assert_eq!((r.selected.clone(), r.focus), (Some(ticket(2)), false), "an arrival takes neither the selection nor the keyboard");
        // Decided: the one listed after it. The keyboard follows only from inside its row.
        r.within = true;
        r.restore(&[ticket(9), ticket(3), ticket(1)]);
        assert_eq!((r.selected.clone(), r.focus), (Some(ticket(1)), true));
        r.focus = false;
        r.restore(&[ticket(9), ticket(3)]);
        assert_eq!((r.selected.clone(), r.focus), (Some(ticket(3)), false), "none after it: the one before; the keyboard wasn't in its row");
        r.restore(&[]);
        assert_eq!(r.selected, None);
    }

    /// A selected decision with no row where the list is drawn keeps the selection, and its row
    /// takes the keyboard it had once it's listed again; the keyboard in another row meanwhile
    /// makes that one the selection, and nothing is owed.
    #[test]
    fn a_selection_without_a_row_is_kept_with_its_keyboard() {
        let mut r = Route::default();
        r.restore(&[ticket(1), ticket(2)]);
        r.step(false);
        assert!(r.takes_keyboard() && !r.takes_keyboard(), "once");
        r.within = true;
        r.unlisted([ticket(1)].iter());
        r.restore(&[ticket(1), ticket(2)]);
        assert_eq!(r.selected, Some(ticket(1)), "still selected");
        assert!(r.takes_keyboard(), "its row's again");
        r.within = true;
        r.unlisted([ticket(1)].iter());
        r.keyboard_in(&ticket(2));
        assert_eq!(r.selected, Some(ticket(2)));
        assert!(!r.takes_keyboard(), "nothing owed to the one left");
    }

    /// Next decision goes round, forward and back.
    #[test]
    fn next_decision_steps_round_the_list() {
        let mut r = Route::default();
        r.restore(&[ticket(1), ticket(2)]);
        assert_eq!(r.step(true), Some(&ticket(2)), "back from none: the last");
        assert_eq!(r.step(false), Some(&ticket(1)), "round to the first");
        assert_eq!(r.step(true), Some(&ticket(2)));
        assert!(r.focus);
        r.restore(&[]);
        assert_eq!(r.step(false), None);
    }
}
