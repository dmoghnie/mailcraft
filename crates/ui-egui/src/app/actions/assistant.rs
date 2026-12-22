//! What the window does for MailCraft's AI: a chat shown in its pane, what waits for the
//! person shown, a script being written tried in its dialog, and what's said to it, a key in it
//! kept as a secret first (issue #225).

use serde_json::{Value, json};

use crate::dialogs::{SecretFor, SecretForm};
use crate::panes::assistant::ToDecision;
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

    /// What waits for the person, shown (`--cmd ui.review`, Activity's Waiting for you): the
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

    /// Next decision (`review.next`, Ctrl+Shift+D): the decision listed after the one selected
    /// in Waiting for you (`back`: before it) is selected and its row takes the keyboard, the
    /// assistant's pane shown for it. With only the chat shown's own waiting and no rail to
    /// list them, the first of its cards is brought into view; with nothing waiting, said so.
    pub(crate) fn next_decision(&mut self, back: bool) {
        self.ui.assistant.review.refresh(&mut self.session);
        let listed = crate::panes::assistant::decisions_listed(&self.session, &self.ui);
        self.ui.assistant.route.restore(&listed);
        if self.ui.assistant.route.step(back).is_none() {
            let shown = self.ui.assistant.chat.clone();
            let card = self.ui.assistant.review.items.iter().find(|i| Some(&i.chat) == shown.as_ref()).map(|i| (i.chat.clone(), i.call.clone()));
            match card {
                Some((chat, call)) => self.decision(ToDecision::Card { chat, call }),
                None => self.session.notice(tl!("Nothing waits for you").to_string(), false),
            }
            return;
        }
        self.ui.backstage = None;
        if !self.session.prefs.assistant_pane.shown {
            self.run("assistant.pane", json!({"on": true}));
        }
        self.ui.assistant.dismiss_history();
        self.ui.assistant.picked.segment = crate::panes::assistant::Segment::All;
    }

    /// What a row of Waiting for you, or a set decided together, asks for: a proposal's card
    /// shown (its chat, scrolled to it), an open loop shown in Open loops, or a set decided.
    pub(crate) fn decision(&mut self, to: ToDecision) {
        match to {
            ToDecision::Card { chat, call } => {
                self.ui.assistant.card_shown = Some((chat.clone(), call));
                self.open_chat(chat);
            }
            ToDecision::Loop(id) => self.open_loop(id),
            ToDecision::Together { chat, items, approve } => self.decide_together(chat, items, approve),
        }
    }

    /// The set `items` (by chat and call) approved or declined together, as it was shown in
    /// chat `chat` (its Approve all or Decline all) or (none) the review inbox: sent call by
    /// call, so nothing that came since joins it. What came of it is kept to say there: how
    /// many were decided, skipped (with why) and still wait, and what Undo can put back.
    fn decide_together(&mut self, chat: Option<String>, items: Vec<(String, String)>, approve: bool) {
        if items.is_empty() {
            return;
        }
        // Each one's line as it's listed now: decided, it's listed no more.
        let review = &self.ui.assistant.review;
        let lines: Vec<String> =
            items.iter().map(|(c, k)| review.item(c, k).map(|i| crate::i18n::line(i.line.as_ref(), &i.what)).unwrap_or_default()).collect();
        let what = |c: &str, k: &str| items.iter().position(|(ic, ik)| ic == c && ik == k).and_then(|n| lines.get(n)).cloned().unwrap_or_default();
        let sent: Vec<Value> = items.iter().map(|(c, k)| json!({"chat": c, "call": k})).collect();
        let Ok(v) = self.ran("review.decide", &json!({"items": sent, "approve": approve})) else { return };
        let batch = crate::panes::assistant::Batch::of(chat, approve, items.clone(), &v, &what);
        if approve {
            for (c, k) in &batch.applied {
                self.ui.assistant.picked.approved(c, k, &what(c, k));
            }
        }
        self.ui.assistant.picked.batch = Some(batch);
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
