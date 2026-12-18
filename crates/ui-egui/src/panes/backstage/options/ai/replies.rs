//! Options' record of the assistant's replies (AI settings › Record): the newest, each step by
//! step as the replies dialog shows them, never what was said; the dialog has them all.

use super::*;
use mailcraft_engine::TRACE_DAYS;

/// The most replies shown here, the newest.
const SHOWN: usize = 10;

pub(in crate::panes::backstage::options) fn replies(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let about = tf!("How each reply of MailCraft's AI went, never what was said: kept on this computer for {days} days", days = TRACE_DAYS);
    card(ui, t, tl!("How the replies went"), Some(&about), |ui| {
        // Only the heading belongs in settings search.
        if finding(ui).is_some() {
            return;
        }
        let all = s.ai_traces(None);
        // A helper's reply is under the one that started it.
        let replies = crate::dialogs::replies_listed(&all, None);
        if replies.is_empty() {
            ui.label(RichText::new(tl!("No replies yet")).color(t.faint).small());
            return;
        }
        for r in replies.iter().take(SHOWN) {
            crate::dialogs::reply_with_helpers(ui, r, &all, s, t);
            ui.add_space(8.0);
        }
        if replies.len() > SHOWN && button(ui, tl!("How the replies went"), tl!("All replies…"), true).clicked() {
            acts.push(Action::Dialog(Dialog::Replies { chat: None }));
        }
    });
}
