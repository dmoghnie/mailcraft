//! The two-line list's own columns (gap 32): of those its lines can show, the ones chosen. The
//! columns of text chosen beyond the time (when it was sent, its size, its follow-up's due day,
//! its mailbox) are at the first line's end; the time is at the subject's line's end (issue
//! #515), the marks (flag, clip, importance, categories) before it.

use super::*;

impl MessageRow<'_> {
    /// Whether the two-line list shows column `c` (the single-line list's are in its columns).
    pub(super) fn two_line_shows(&self, c: ListColumn) -> bool {
        !self.single && self.s.prefs.list_columns.two_line_shown(c)
    }

    /// The columns of text chosen beyond the time, at the first line's end in the order the
    /// columns stand, each as long as `fits` leaves the sender its room (the nearest the row's
    /// end first). `tw`: how far from the row's end what's drawn there reaches. How far now,
    /// and whether the mailbox was drawn (one with no room leaves the row's shorter whereabouts
    /// to say the account).
    pub(super) fn two_line_texts(&self, p: &egui::Painter, mut tw: f32, fits: impl Fn(f32, f32) -> bool) -> (f32, bool) {
        let (t, mr) = (self.t, self.mr);
        let texts: Vec<(ListColumn, String)> = self
            .s
            .prefs
            .list_columns
            .ordered()
            .into_iter()
            .filter(|c| self.two_line_shows(*c))
            .filter_map(|c| Some((c, self.two_line_text(c)?)))
            .collect();
        let mut mailbox = false;
        for (c, text) in texts.into_iter().rev() {
            let g = p.layout_no_wrap(text, theme::regular(crate::sizes::CAPTION), t.dim);
            let w = g.size().x;
            if !fits(tw, w) {
                break;
            }
            p.galley(egui::pos2(mr.start(self.right - tw - 10.0 - w, w), self.line1 + 1.0), g, t.dim);
            tw += w + 10.0;
            mailbox |= c == ListColumn::Mailbox;
        }
        (tw, mailbox)
    }

    /// What column `c` says on the first line, where it says something: with no name over it,
    /// the times say which they are ("Sent: …", "Due …"); the size and the mailbox are plain.
    fn two_line_text(&self, c: ListColumn) -> Option<String> {
        let (s, m) = (self.s, self.m);
        match c {
            ListColumn::Sent => {
                (m.date > 0).then(|| tf!("{column}: {value}", column = tl!("Sent"), value = crate::i18n::date(&dates::list_time(m.date, &s.clock))))
            }
            // Nothing where the server didn't say (Microsoft 365's mail has no size to ask for).
            ListColumn::Size => (m.size > 0).then(|| widgets::human_bytes(u64::from(m.size))),
            ListColumn::DueDate => s.follow_up_due(m).map(|day| tf!("Due {date}", date = crate::i18n::date(&dates::day_short(day, &s.clock)))),
            ListColumn::Mailbox => s.account(&m.key.account).map(|a| cut_middle(a.mailbox_name(), PLACE_MOST)),
            _ => None,
        }
    }
}
