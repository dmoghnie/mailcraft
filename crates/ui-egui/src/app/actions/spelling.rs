//! Spelling checked before sending (File › Options › Mail), as Outlook's: Send opens the
//! Spelling window first when the message has misspelled words.

use crate::*;

impl MailApp {
    /// Send with `p`, spelling checked before sending: the Spelling window opened instead when the
    /// message has misspelled words, to send with `p` once they're dealt with (or anyway). Whether
    /// it opened (and the send waits for it). Not again once the send's own check held it
    /// (`checked`: the Spelling window came before that), nor for a message that can't be sent
    /// (Send says why).
    pub(crate) fn spelling_first(&mut self, p: &Value) -> bool {
        if !self.session.prefs.spelling_before_send || p.get("checked").and_then(Value::as_bool) == Some(true) {
            return false;
        }
        if self.session.compose_send_block().is_some() {
            return false;
        }
        let Some(c) = self.session.compose.as_ref().filter(|c| !c.sending) else { return false };
        let form = crate::dialogs::SpellingForm::new(c, Some(p.clone()));
        if !form.has_mistakes() {
            return false;
        }
        self.ui.dialog_for = c.window.then_some(c.id);
        self.ui.dialog = Some(Dialog::Spelling(Box::new(form)));
        true
    }
}
