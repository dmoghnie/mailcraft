//! The buttons on notifications. On new mail: Mark as read, Archive, Delete and Reply on one
//! that tells of a message, Mark all as read on one that tells of several; each runs its command
//! on the messages that notification told of (`notice.act`; for Reply, `notice.open`, then the
//! ribbon's `mail.reply` once the message has come). On what an automation's run proposed (owner
//! decision 7): Approve, only when everything it tells of is low risk (`notice_proposals`, asked
//! again as it's pressed), and Open, which a click on it does too, at its chat. On an open loop
//! that needs the person: Open alone (a loop's message to approve is never approved from a
//! notification), which a click does too, at the loop in Open loops. On an outside AI agent's
//! proposal: Approve only where Undo puts its change back, and Open, at the asking window. The
//! system says which was pressed ([`crate::Services::notices_pressed`]).
//!
//! A button that decides (fork issue 187) is only on a notification that says in full what it
//! decides ([`said_in_full`]), is asked again as it's pressed, and answers once: the
//! notification's buttons are let go as it does. Open lands on the very change that still waits
//! (its card), or says it was decided already, from the window and from work in the background
//! alike ([`Opens::Proposed`]). Runs that only answered, ended together, are told of in one
//! notification. No notification brings the window forward by itself.

use mailcraft_engine::model::MessageKey;
use mailcraft_engine::{AutomationReport, NOTICE_APPROVE_MOST, ReportSaid};
use serde_json::{Value, json};

use crate::*;

/// The notifications whose buttons are still answered: the newest this many.
pub(crate) const NOTICES_KEPT: usize = 32;

/// What a notification told of, for its buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NoticeFor {
    /// New mail: these messages (none: a notification with no buttons).
    Messages(Vec<MessageKey>),
    /// What a run in chat `chat` proposed: these calls.
    Proposals { chat: String, calls: Vec<String> },
    /// An open loop that needs the person, by id.
    Loop(String),
    /// An outside AI agent's proposal, waiting under this ticket (`app/agents/proposals.rs`).
    AgentProposal(u64),
}

/// A notification's buttons, each an id and its label. One for mail of an account kept online
/// only names neither sender nor subject: it has no button that would archive or delete it
/// unseen.
pub(crate) fn buttons(messages: usize, private: bool) -> Vec<(&'static str, &'static str)> {
    match (messages, private) {
        (0, _) => Vec::new(),
        (1, false) => vec![("read", tl!("Mark as read")), ("archive", tl!("Archive")), ("delete", tl!("Delete")), ("reply", tl!("Reply"))],
        (1, true) => vec![("read", tl!("Mark as read")), ("reply", tl!("Reply"))],
        _ => vec![("readAll", tl!("Mark all as read"))],
    }
}

/// The buttons of a notification of what a run proposed: Approve only when it may approve all
/// of it (`approve`), and Open.
pub(crate) fn proposal_buttons(approve: bool) -> Vec<(&'static str, &'static str)> {
    if approve { vec![("approve", tl!("Approve")), ("open", tl!("Open"))] } else { vec![("open", tl!("Open"))] }
}

/// The command a button runs on its notification's messages; none for a button that
/// notification hasn't.
pub(crate) fn command(button: &str, keys: &[MessageKey]) -> Option<(&'static str, Value)> {
    let act = |action: &str| json!({"action": action, "keys": keys.iter().map(MessageKey::to_id).collect::<Vec<_>>()});
    match (button, keys) {
        ("read", [_]) | ("readAll", [_, _, ..]) => Some(("notice.act", act("read"))),
        ("archive", [_]) => Some(("notice.act", act("archive"))),
        ("delete", [_]) => Some(("notice.act", act("delete"))),
        ("reply", [k]) => Some(("notice.open", json!({"key": k.to_id()}))),
        _ => None,
    }
}

/// The most a notification's text may hold and still be read whole where the system shows it:
/// past it the system cuts it, and what's cut can't be approved from there.
pub(crate) const SAID_MOST: usize = 600;

/// Whether a notification's `body` says all of the `changes` it tells of, each in a line of its
/// own that isn't empty, within what the system shows: only then may a button decide them.
fn said_in_full(body: &str, changes: usize) -> bool {
    let lines = body.lines().filter(|l| !l.trim().is_empty()).count();
    changes > 0 && lines >= changes && body.chars().count() <= SAID_MOST
}

/// What a notification of what a run proposed says: each change's line (a message's names every
/// recipient), the most a run may have approved from its notification, then how many more.
fn proposals_said(r: &AutomationReport) -> String {
    let mut lines: Vec<String> = r.proposals.iter().take(NOTICE_APPROVE_MOST).map(|p| crate::i18n::line(p.line.as_ref(), &p.what)).collect();
    let more = r.proposals.len().saturating_sub(NOTICE_APPROVE_MOST);
    if more > 0 {
        lines.push(tf!("and {n} more", n = more));
    }
    lines.join("\n")
}

/// What a run's notification says (`said`), after what came before it: how many of its
/// schedule's times were missed while MailCraft was closed, and the moment a one-time
/// automation was for, where it began late.
fn with_what_was_missed(s: &Session, r: &AutomationReport, said: String) -> String {
    let late = r.late_for.map(|at| tf!("It was for {when}", when = crate::i18n::date(&mailcraft_engine::model::dates::when_text(at, &s.clock))));
    let missed = (r.missed > 0).then(|| crate::backstage::missed_said(r.missed));
    missed.into_iter().chain(late).chain([said]).collect::<Vec<_>>().join("\n")
}

impl MailApp {
    /// A notification of these messages, with its buttons, kept to answer them; clicked, it
    /// shows `opens`; `sound`: with the system's new mail sound.
    pub(crate) fn notify_mail(
        &mut self,
        ctx: &egui::Context,
        title: &str,
        body: &str,
        keys: Vec<MessageKey>,
        opens: Option<MessageKey>,
        private: bool,
        sound: bool,
    ) {
        let buttons = buttons(keys.len(), private);
        self.notify_with(ctx, title, body, NoticeFor::Messages(keys), &buttons, opens.as_ref(), sound);
    }

    /// A notification of what an automation's run told, kept to answer its buttons. One that
    /// proposed changes has Open, and Approve when the notification may approve all of them
    /// (owner decision 7); its text says each, unless its chat holds mail of an account kept
    /// online only (issue #4: the system keeps its notifications), when it says only that it
    /// proposes changes, with Open alone.
    pub(crate) fn notify_automation(&mut self, ctx: &egui::Context, r: &AutomationReport) {
        let title = tf!("{name} ran", name = r.name);
        let private = self.automation_private(r);
        let (Some(chat), ReportSaid::Proposes(_)) = (r.chat.clone(), &r.said) else {
            let body = with_what_was_missed(&self.session, r, self.automation_said(r, private));
            self.notify_mail(ctx, &title, &body, Vec::new(), None, false, false);
            return;
        };
        let body = if private || r.proposals.is_empty() { self.automation_said(r, private) } else { proposals_said(r) };
        let body = with_what_was_missed(&self.session, r, body);
        // Approve only where every change is low risk (owner decision 7) and the notification
        // says each of them in full, none left to "and 2 more".
        let named = r.proposals.len() <= NOTICE_APPROVE_MOST;
        let approve = !private && named && r.proposals.iter().all(|p| p.here) && said_in_full(&body, r.proposals.len());
        let calls = r.proposals.iter().map(|p| p.call.clone()).collect();
        let buttons = proposal_buttons(approve);
        self.notify_with(ctx, &title, &body, NoticeFor::Proposals { chat, calls }, &buttons, None, false);
    }

    /// A notification of open loop `l`, come to need the person: a message of it to approve, or
    /// asking them. Open (and a click) shows it in Open loops. One of an account kept online only
    /// doesn't say its goal, as its new mail names no one (issue #4).
    pub(crate) fn notify_loop(&mut self, ctx: &egui::Context, l: &mailcraft_engine::loops::LoopAttention) {
        let title = if l.approve { tl!("A message waits for your approval") } else { tl!("An open loop needs you") };
        let private = self.session.account(&l.account).is_some_and(|a| a.config.keeps_online());
        let body = if private { tl!("Open MailCraft to see it.").to_string() } else { l.goal.clone() };
        self.notify_with(ctx, title, &body, NoticeFor::Loop(l.id.clone()), &proposal_buttons(false), None, false);
    }

    /// A notification of an outside AI agent's proposal under `ticket`: Approve where it may be
    /// approved from there (owner decision 7: Undo puts it back), and Open, which a click does too.
    pub(crate) fn notify_agent_proposal(&mut self, ctx: &egui::Context, ticket: u64, body: &str, approve: bool) {
        let buttons = proposal_buttons(approve);
        self.notify_with(ctx, tl!("An AI agent proposes a change"), body, NoticeFor::AgentProposal(ticket), &buttons, None, false);
    }

    /// Whether a run's chat holds mail of an account kept online only (issue #4).
    fn automation_private(&self, r: &AutomationReport) -> bool {
        let s = &self.session;
        r.chat
            .as_deref()
            .and_then(|c| s.ai.assistant.chat(c))
            .is_some_and(|c| c.accounts.iter().any(|a| s.account(a).is_some_and(|a| a.config.keeps_online())))
    }

    /// What a notification says of an automation's run: the start of its answer, unless its chat
    /// holds mail of an account kept online only (`private`).
    fn automation_said(&self, r: &AutomationReport, private: bool) -> String {
        match &r.said {
            ReportSaid::Answered(text) if !private && !text.is_empty() => text.clone(),
            ReportSaid::Answered(_) => tl!("Open MailCraft to read it.").to_string(),
            ReportSaid::Proposes(_) => tl!("It proposes changes for you to approve, in MailCraft's AI.").to_string(),
            ReportSaid::Failed(why) => tf!("It couldn't run: {why}", why = why),
        }
    }

    /// A notification about `about` shown with `buttons`, kept to answer them.
    fn notify_with(
        &mut self,
        ctx: &egui::Context,
        title: &str,
        body: &str,
        about: NoticeFor,
        buttons: &[(&str, &str)],
        opens: Option<&MessageKey>,
        sound: bool,
    ) {
        self.ui.notice_next = self.ui.notice_next.wrapping_add(1);
        let notice = self.ui.notice_next;
        self.ui.notices.push((notice, about));
        let extra = self.ui.notices.len().saturating_sub(NOTICES_KEPT);
        self.ui.notices.drain(..extra);
        let shown = MailNotice { id: notice, title, body, buttons, opens, more: tl!("Options"), sound };
        self.services.notify_mail(ctx, &shown);
    }

    /// The buttons pressed on notifications since the last pass, each done (the window
    /// minimized or hidden, or none here, too). Reply brings the window forward, with the answer
    /// to write.
    pub(crate) fn notices_pressed(&mut self, ctx: &egui::Context) {
        for (notice, button) in self.services.notices_pressed() {
            let Some(about) = self.ui.notices.iter().find(|(n, _)| *n == notice).map(|(_, a)| a.clone()) else { continue };
            match about {
                NoticeFor::Messages(keys) => {
                    let Some((id, params)) = command(&button, &keys) else { continue };
                    match (button.as_str(), &keys[..]) {
                        ("reply", [key]) => self.bring_forward(ctx, Opens::Reply(key.clone())),
                        _ => {
                            let _ = self.answer(id, params);
                        }
                    }
                }
                NoticeFor::Proposals { chat, calls } => match button.as_str() {
                    // It answers once: approved, its buttons are let go, and pressed again
                    // (shown twice, or kept on the lock screen) they do nothing more.
                    "approve" => {
                        if self.approve_noticed(ctx, &chat, &calls) {
                            self.ui.notices.retain(|(n, _)| *n != notice);
                        }
                    }
                    "open" => self.bring_forward(ctx, Opens::Proposed { chat, calls }),
                    _ => continue,
                },
                NoticeFor::Loop(id) if button == "open" => self.bring_forward(ctx, Opens::Loop(id)),
                NoticeFor::Loop(_) => continue,
                // Approve asked again as it's pressed: else the proposal is shown, to decide there.
                NoticeFor::AgentProposal(ticket) if button == "approve" && self.proposal_approvable(ticket) => {
                    self.ui.notices.retain(|(n, _)| *n != notice);
                    self.agent_decide(ticket, true, false);
                }
                NoticeFor::AgentProposal(ticket) => {
                    self.bring_forward(ctx, Opens::Window);
                    // Answered, withdrawn or expired since: said, not left to be looked for.
                    if self.ui.agents.asks.iter().any(|a| a.ticket == ticket) {
                        self.proposal_show(ticket);
                    } else {
                        self.session.notice(tl!("That was already decided").to_string(), false);
                    }
                }
            }
            ctx.request_repaint();
        }
        self.reply_when_ready();
    }

    /// A notification's Approve: each of `calls` that still waits in chat `chat` approved, as on
    /// its card (`assistant.decide`, which checks it again). Asked again first: when any no
    /// longer may be approved from a notification (the chat changed since), none is, and what
    /// still waits is shown instead. Whether it approved (its notification has answered).
    fn approve_noticed(&mut self, ctx: &egui::Context, chat: &str, calls: &[String]) -> bool {
        let now = self.session.notice_proposals(chat);
        let waiting: Vec<String> = now.iter().filter(|p| calls.contains(&p.call)).map(|p| p.call.clone()).collect();
        if now.iter().any(|p| calls.contains(&p.call) && !p.here) {
            log::info!("a notification's Approve no longer applies: its chat is opened");
            self.bring_forward(ctx, Opens::Proposed { chat: chat.to_string(), calls: calls.to_vec() });
            return false;
        }
        // One is approved as on its card; several are a set decided together, call by call as
        // the notification named them (`review.decide`: stricter here, the engine's set still
        // rules, and what no longer may go with others is skipped, never made).
        let decided = match waiting.as_slice() {
            // Decided already, from the window or another notification: nothing to do twice.
            [] => return true,
            [call] => self.ran("assistant.decide", &json!({"chat": chat, "call": call, "approve": true})),
            several => {
                let items: Vec<Value> = several.iter().map(|call| json!({"chat": chat, "call": call})).collect();
                self.ran("review.decide", &json!({"items": items, "approve": true}))
            }
        };
        let left = decided.as_ref().ok().and_then(|v| v.get("skipped")).and_then(Value::as_array).is_some_and(|k| !k.is_empty());
        if decided.is_err() || left {
            log::warn!("a change approved from a notification couldn't be made (its chat says why)");
        }
        true
    }

    /// MailCraft's window brought forward at `opens`: where there's none here (work in the
    /// background), the window is started there instead.
    pub(crate) fn bring_forward(&mut self, ctx: &egui::Context, opens: Opens) {
        if self.services.open_window(&opens) {
            return;
        }
        self.show_window(ctx);
        match opens {
            Opens::Window => {}
            Opens::Message(key) => self.run("message.reveal", json!({"key": key.to_id()})),
            Opens::Reply(key) => self.reply_when_opened(&key),
            Opens::Chat(chat) => self.open_chat(chat),
            Opens::Proposed { chat, calls } => self.show_proposed(&chat, &calls),
            Opens::Loop(id) => self.open_loop(id),
        }
    }

    /// What a notification told of in chat `chat` (`calls`), shown: the card of the first of
    /// them that still waits, its chat scrolled to it; or, with none of them waiting any more,
    /// the chat, and said that it was decided already. The window started from work in the
    /// background does this at start (`--cmd ui.openChat`, with its calls).
    pub fn show_proposed(&mut self, chat: &str, calls: &[String]) {
        let waiting = self.session.notice_proposals(chat);
        match waiting.iter().find(|p| calls.contains(&p.call)) {
            Some(p) => self.decision(crate::panes::assistant::ToDecision::Card { chat: chat.to_string(), call: p.call.clone() }),
            None => {
                self.open_chat(chat.to_string());
                self.session.notice(tl!("That was already decided").to_string(), false);
            }
        }
    }

    /// The runs of automations that ended in this pass, told of: each that proposed changes or
    /// failed in a notification of its own; those that only answered, when several ended
    /// together, in one that names them (routine news, told of once).
    pub(crate) fn notify_automations(&mut self, ctx: &egui::Context, reports: &[AutomationReport]) {
        // One that missed times of its schedule, or began late, says so in its own.
        let routine = |r: &AutomationReport| matches!(r.said, ReportSaid::Answered(_)) && r.missed == 0 && r.late_for.is_none();
        let answered: Vec<&AutomationReport> = reports.iter().filter(|r| routine(r)).collect();
        for r in reports.iter().filter(|r| !routine(r) || answered.len() < 2) {
            self.notify_automation(ctx, r);
        }
        if answered.len() > 1 {
            let title = tf!("{n} automations ran", n = answered.len());
            let names = answered.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", ");
            self.notify_mail(ctx, &title, &names, Vec::new(), None, false, false);
        }
    }

    /// Open loop `id` shown: Open loops in Mail, its card brought into view. One gone since is
    /// Open loops alone.
    pub fn open_loop(&mut self, id: String) {
        self.ui.backstage = None;
        self.run("folder.loops", json!({}));
        self.ui.loop_shown = Some(id);
    }

    /// A notification's Reply to `key`: the message opened (`notice.open`), its answer written
    /// once it has come (none when it couldn't be opened). The window started from work in the
    /// background does this at start (`--cmd ui.reply`).
    pub fn reply_when_opened(&mut self, key: &MessageKey) {
        if self.answer("notice.open", json!({"key": key.to_id()})).is_some() {
            self.ui.reply_due = Some(key.clone());
        }
    }

    /// A notification's Reply, written once its message has come (a new one may still be
    /// downloading); given up when another message is opened.
    fn reply_when_ready(&mut self) {
        let Some(key) = self.ui.reply_due.clone() else { return };
        match self.session.reading.as_ref() {
            Some(r) if r.key == key && r.parsed.is_none() => {}
            Some(r) if r.key == key => {
                self.ui.reply_due = None;
                self.answer("mail.reply", json!({}));
            }
            _ => self.ui.reply_due = None,
        }
    }
}
