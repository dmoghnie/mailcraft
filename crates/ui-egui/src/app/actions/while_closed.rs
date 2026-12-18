//! What automations proposed while MailCraft was closed (design H): the background process
//! keeps their runs as they're told of, to note them for the window, which tells the person once
//! it opens. The changes themselves wait in their chats, under Waiting for you in MailCraft's AI.

use super::*;

impl MailApp {
    /// The automations' runs told of from now on kept, for [`MailApp::take_kept_automation_reports`]
    /// (the background process notes what waits for the person, for the window to tell).
    pub fn keep_automation_reports(&mut self) {
        self.ui.kept_reports.get_or_insert_default();
    }

    /// No window, no one there to answer (the background process): a form an MCP server asks
    /// the person to fill in is put aside at once.
    pub fn work_unattended(&mut self) {
        self.session.assistant_unattended();
    }

    /// The automations' runs told of since the last call (none unless they're kept).
    pub fn take_kept_automation_reports(&mut self) -> Vec<mailcraft_engine::AutomationReport> {
        self.ui.kept_reports.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// What automations proposed while MailCraft was closed (by chat, how many changes), told
    /// once: the changes wait in MailCraft's AI, under Waiting for you. Only what still waits is
    /// counted: what was approved from a notification since, or decided, isn't.
    pub fn proposed_while_closed(&mut self, proposed: &[(String, usize)]) {
        let n = proposed.iter().fold(0usize, |n, (chat, changes)| n.saturating_add((*changes).min(self.session.notice_proposals(chat).len())));
        match n {
            0 => {}
            1 => {
                self.session.notice(tl!("While MailCraft was closed, an automation proposed a change for you to approve, in MailCraft's AI."), false)
            }
            n => self
                .session
                .notice(tf!("While MailCraft was closed, automations proposed {n} changes for you to approve, in MailCraft's AI.", n = n), false),
        }
    }
}
