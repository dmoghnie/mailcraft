//! What the window does for MailCraft's AI: a chat shown in its pane, what waits for the
//! person shown, and a script being written tried in its dialog.

use serde_json::{Value, json};

use crate::*;

impl MailApp {
    /// Chat `chat` shown in MailCraft's AI's pane, the pane shown, the File page put away.
    pub fn open_chat(&mut self, chat: String) {
        self.session.watch_browser_chat(Some(&chat));
        self.ui.assistant.show_chat(Some(chat));
        self.ui.backstage = None;
        if !self.session.prefs.assistant_pane.shown {
            self.run("assistant.pane", json!({"on": true}));
        }
    }

    /// What waits for the person, shown (`--cmd ui.review`, Activity's Changes wait for you): the
    /// assistant expanded, with its rail of it beside the chat where the window has room (else
    /// its banner over the chat), every kind of item shown.
    pub fn open_review(&mut self) {
        self.ui.backstage = None;
        if !self.session.prefs.assistant_pane.shown {
            self.run("assistant.pane", json!({"on": true}));
        }
        self.ui.assistant.dismiss_history();
        self.ui.assistant.expanded = true;
        self.ui.assistant.agents_open = false;
        self.ui.assistant.picked.segment = crate::panes::assistant::Segment::All;
    }

    /// The assistant's Agents tab shown (`--cmd ui.agents`, to look at it): the assistant
    /// expanded, its board where there's room, or docked (`expanded` false), its list.
    pub fn open_agents(&mut self, expanded: bool) {
        self.ui.backstage = None;
        if !self.session.prefs.assistant_pane.shown {
            self.run("assistant.pane", json!({"on": true}));
        }
        self.ui.assistant.dismiss_history();
        self.ui.assistant.expanded = expanded;
        self.ui.assistant.agents_open = true;
    }

    /// The script being written, run as it is now, and what it gave shown in its dialog.
    pub(super) fn try_script(&mut self, p: &Value) {
        let ran = self.session.run("script.run", p).map_err(|e| e.to_string().trim_start_matches("bad parameters: ").to_string());
        if let Some(Dialog::Script(f)) = self.ui.dialog.as_mut() {
            f.take_tried(ran);
        }
    }

    /// A folder MailCraft's AI may save files into: the window asks with the system's folder
    /// picker (a command never opens a dialog), then the command grants the folder chosen.
    pub(crate) fn add_ai_folder(&mut self) {
        let Some(folder) = self.services.pick_ai_folder() else { return };
        if let Err(e) = self.ran("ai.saveFolderAdd", &json!({"path": folder.to_string_lossy()})) {
            self.session.notice(e.to_string(), true);
        }
    }
}
