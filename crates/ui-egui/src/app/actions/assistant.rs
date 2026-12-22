//! What the window does for MailCraft's AI: a chat shown in its pane, what waits for the
//! person shown, a script being written tried in its dialog, and what's said to it, a key in it
//! kept as a secret first (issue #225).

use serde_json::{Value, json};

use crate::dialogs::{SecretFor, SecretForm};
use crate::*;

impl MailApp {
    /// Said in a chat with MailCraft's AI (`assistant.send` or `.edit` with `p`): the box empty
    /// again (the chat is shown, as `ran` shows it); no model it may ask, said. What holds what
    /// looks like a key isn't said: the window offers to keep it as a secret.
    pub(super) fn say_to_ai(&mut self, id: &'static str, p: Value) {
        let origin = self.ui.assistant.chat.clone();
        match self.ran(id, &p) {
            Ok(v) => match v.get("credential") {
                Some(found) => self.ui.dialog = Some(Dialog::Secret(Box::new(SecretForm::pasted(id, p, found)))),
                None => self.ui.assistant.sent_from(origin),
            },
            Err(mailcraft_engine::CmdError::Disabled(m)) => self.session.notice(m, true),
            Err(_) => {}
        }
    }

    /// The key in what was about to be said kept as the secret `f` names, and what was said sent
    /// with the secret's name in its place; why not on the form's error line.
    pub(super) fn keep_pasted(&mut self, f: &SecretForm) {
        let SecretFor::Pasted { id, params, .. } = &f.purpose else { return };
        let kept = self.session.run("ai.secretKeep", &json!({"text": params["text"], "name": f.name.trim(), "hosts": f.host_list()}));
        match kept {
            Ok(v) => {
                let mut said = params.clone();
                said["text"] = v["text"].clone();
                self.ui.dialog = None;
                self.say_to_ai(id, said);
            }
            Err(e) => {
                if let Some(d) = self.ui.dialog.as_mut() {
                    d.set_error(e.to_string());
                }
            }
        }
    }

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

    /// Agent `id` (its id, or its name) of the Agents tab shown as a click on it shows it
    /// (`--cmd 'ui.agents={"agent":"assistant"}'`, to look at it): on the board, its box
    /// expanded. `edit`: its editor open over it, as Edit agent opens it.
    pub fn open_agent(&mut self, id: &str, edit: bool) {
        let agent = self.session.agents().into_iter().find(|a| a.id == id || a.name == id);
        let key = crate::panes::assistant::agents::Key::Agent(agent.as_ref().map_or_else(|| id.to_string(), |a| a.id.clone()));
        let agents = &mut self.ui.assistant.agents;
        agents.pick(&key);
        agents.board.open = Some(key);
        if let Some(a) = agent.filter(|a| edit && !a.built_in()) {
            self.ui.dialog = Some(Dialog::Agent(Box::new(crate::dialogs::AgentForm::of(&self.session, &a))));
        }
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
