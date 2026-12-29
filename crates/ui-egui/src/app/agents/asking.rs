//! The question an AI agent's command waits on (issue #255): Allow, Always allow (a rule for
//! outside agents where Undo puts the change back, or a command that changes no data put on
//! their list: `always.rs`) or Deny, in a window of its own over other apps', as Reminders is,
//! with what it's about in words, the name the agent's client gives itself (once, in its first
//! line; who is behind it is in the details), and the details folded away. It comes up without taking the keyboard (typing in another app went on in it,
//! and could have answered it; fork issue 192), with MailCraft left as it is, minimized or
//! behind; a notification with a sound says so, in front too.
//!
//! A proposal (one the agent doesn't wait on) can be put off with Later: it stays waiting as a
//! row of Waiting for you, and in File › Options › AI agents, each leading back here. What the
//! assistant's Waiting for you answered is answered here, the same way.

use super::*;
use crate::app::{close_on_cmd_w, forget_open, opening, track_place};
use crate::widgets::{ButtonKind, dialog_button};
use mailcraft_engine::allowing::Why;

/// The kind its place is kept under (`UiState::places`).
const PLACE: &str = "agent-question";

/// What the user answered, and whether it's for that kind of change (or that command) from then on.
type Answer = Option<(bool, bool)>;

/// What the question's buttons did in a pass.
#[derive(Default)]
struct Pressed {
    answer: Answer,
    /// Always allow is pressed: what it would allow is said, to be allowed or not (fork issue 188).
    grant: bool,
    /// A proposal put off.
    later: bool,
}

/// What a question says of Always allow, worked out before it's drawn.
struct Offered {
    /// What Always allow would allow from now on; none where it isn't offered.
    covers: Option<String>,
    /// Why it's asked (fork issue 188).
    why: Option<&'static str>,
    /// Always allow was pressed for it.
    granting: bool,
}

pub(crate) fn viewport() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("agents-asking-window")
}

impl AgentAsk {
    /// Whether the person may allow it always: a change Undo puts back, which a rule for outside
    /// agents can name (`always.rs`); anything else is asked about each time.
    pub(crate) fn offers_always(&self) -> bool {
        self.offer.is_some() && store_action(&self.command).is_none()
    }

    /// Whether it's read in full here before it's answered: a script (its text is what's
    /// allowed), or what this window opens at once. The assistant's Waiting for you brings it
    /// here rather than answering it.
    pub(crate) fn read_there(&self) -> bool {
        self.open || SCRIPTS.contains(&self.command.as_str())
    }
}

/// Where an agent's request comes from, as it says (`engine.execute`, `engine.propose`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Origin {
    /// The agent asked after it heard of arriving mail: never Always allow (owner decision 2).
    pub(crate) from_mail: bool,
    /// The name its client gave itself, as it's shown: never taken as proof of who it is.
    pub(crate) client: Option<String>,
    /// The proposal this is ([`proposals`]): answered when the agent reads it, not on its
    /// connection.
    pub(crate) proposal: Option<String>,
}

impl Origin {
    /// What `params` of `engine.execute` or `engine.propose` say of where they come from. The
    /// client's name is the one the question's first line has (`agent`, [`MailApp::agent_named`]),
    /// shown the same way.
    pub(super) fn of(params: &Value) -> Origin {
        let client = params.get("agent").and_then(Value::as_str).map(shown::shown_name).filter(|c| !c.is_empty());
        Origin { from_mail: params.get("fromMail").and_then(Value::as_bool) == Some(true), client, proposal: None }
    }
}

/// The asks whose details are a script's text.
const SCRIPTS: [&str; 3] = ["agents.scriptWrite", "agents.scriptPropose", "script.run"];

impl Agents {
    /// The ask this window shows: a command an agent waits on first (its ten minutes running;
    /// nobody waits on a proposal), then the first proposal not put off. Its buttons are here,
    /// and nowhere else in view.
    pub(crate) fn in_front(&self) -> Option<u64> {
        let shown = || self.asks.iter().filter(|a| !a.later);
        shown().find(|a| a.origin.proposal.is_none()).or_else(|| shown().next()).map(|a| a.ticket)
    }

    /// The ask `ticket` shown in this window, first, one put off with Later too (Waiting for
    /// you's Show, a notification's Open, File › Options › AI agents): to be read and answered
    /// here.
    pub(crate) fn show_ask(&mut self, ticket: u64) {
        if let Some(a) = self.asks.iter_mut().find(|a| a.ticket == ticket) {
            a.later = false;
        }
        self.bring_forward(ticket);
    }

    /// The ask `ticket` shown in this window with what Always allow would allow from now on,
    /// to be allowed or not there (Waiting for you's Always allow).
    pub(crate) fn show_granting(&mut self, ticket: u64) {
        self.show_ask(ticket);
        self.granting = Some(ticket);
    }

    /// The ask `ticket` brought to this window, the others after it as they were: the person
    /// asked for it, so it isn't announced again.
    pub(crate) fn bring_forward(&mut self, ticket: u64) {
        let Some(at) = self.asks.iter().position(|a| a.ticket == ticket) else { return };
        if let Some(before) = self.asks.get_mut(..=at) {
            before.rotate_right(1);
            self.announced = ticket;
        }
    }
}

impl MailApp {
    /// The commands agents asked to run, waiting for the user, and those awaiting a server's
    /// answer: in `logic`, which runs with MailCraft minimized or hidden too, where the question
    /// has a window of its own; in `ui` inside a page.
    pub(crate) fn agents_asking(&mut self, ctx: &egui::Context, in_logic: bool) {
        if ctx.embed_viewports() == in_logic {
            return;
        }
        if self.agents_settling() {
            // By the clock: with MailCraft minimized, `logic` has the last pass's time.
            self.agents_settle(self.session.clock.now);
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        self.agents_recheck();
        for (ticket, allow, always) in std::mem::take(&mut self.ui.agents.answered) {
            let ask = self.ui.agents.asks.iter().find(|a| a.ticket == ticket).cloned();
            let always = always && ask.is_some_and(|a| self.agent_always_offered(&a));
            self.agent_decide(ticket, allow, always);
        }
        self.proposals_follow(ctx);
        // A command an agent waits on first, its ten minutes running: nobody waits on a proposal.
        let front = self.ui.agents.in_front();
        let Some(ask) = self.ui.agents.asks.iter().find(|a| Some(a.ticket) == front).cloned() else {
            forget_open(ctx, viewport());
            return;
        };
        // Easy to miss (issue #255: calls timed out waiting): each ask, as it comes up, is said in
        // a notification that sounds, and the taskbar shows it. It never brings MailCraft forward
        // or takes the keyboard (fork issue 192): the person may be typing, here or in another
        // program. A proposal was said as it came ([`MailApp::proposals_follow`]): nobody waits
        // on it.
        if ask.origin.proposal.is_some() {
            self.ui.agents.announced = ask.ticket;
        }
        if ask.ticket != self.ui.agents.announced {
            self.ui.agents.announced = ask.ticket;
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
            // What it's about, as a proposal's notification says it: nothing of an account
            // kept online only.
            let (body, _) = self.ask_said(&ask, wants(&ask));
            self.services.notify_reminder(tl!("An AI agent asks"), &body);
        }
        let offered = self.agent_offered(&ask);
        let title = tl!("An AI agent asks");
        let pressed = if in_logic {
            let zoom = ctx.zoom_factor();
            let mut builder = reminders::own_window(title, zoom);
            if opening(ctx, viewport())
                && let Some(at) = reminders::left_at(&self.ui.places, PLACE, zoom)
            {
                builder = builder.with_position(at);
            }
            let fill = self.ui.tokens.surface;
            ctx.show_viewport_immediate(viewport(), builder, |ui, _| {
                close_on_cmd_w(ui.ctx());
                track_place(&mut self.ui.places, PLACE, ui);
                let margin = reminders::MARGIN;
                let frame = egui::Frame::new().fill(fill).inner_margin(margin);
                let (mut pressed, tall) =
                    egui::CentralPanel::default().frame(frame).show(ui, |ui| self.agent_question_body(ui, &ask, &offered)).inner;
                reminders::fit_height(ui, tall + 2.0 * f32::from(margin));
                // Closed unanswered, it isn't allowed: the agent is told now, not in ten minutes.
                // A proposal, which nobody waits on, is put off as Later puts it off.
                if pressed.answer.is_none() && ui.input(|i| i.viewport().close_requested()) {
                    let proposal = ask.origin.proposal.is_some();
                    pressed = Pressed { later: proposal, answer: (!proposal).then_some((false, false)), grant: false };
                }
                pressed
            })
        } else {
            egui::Window::new(title)
                .id(egui::Id::unique("agents-asking"))
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -40.0))
                .show(ctx, |ui| {
                    ui.set_max_width(crate::sizes::DIALOG_M);
                    self.agent_question_body(ui, &ask, &offered).0
                })
                .and_then(|r| r.inner)
                // Not drawn this pass: Always allow, pressed, stays pressed.
                .unwrap_or(Pressed { grant: offered.granting, ..Pressed::default() })
        };
        self.ui.agents.granting = pressed.grant.then_some(ask.ticket);
        if pressed.later
            && let Some(a) = self.ui.agents.asks.iter_mut().find(|a| a.ticket == ask.ticket)
        {
            a.later = true;
            self.ui.agents.proposals.put_off(ask.ticket);
        }
        if let Some((allow, always)) = pressed.answer {
            self.agent_decide(ask.ticket, allow, always);
            ctx.request_repaint();
        }
    }

    /// What `ask`'s question says of Always allow: what it would allow from now on (a rule for a
    /// change Undo puts back, or the command put on the list agents run without asking: not for
    /// what's asked about however agents are allowed, which would ask again), why it's asked,
    /// and whether Always allow was pressed for it.
    fn agent_offered(&mut self, ask: &AgentAsk) -> Offered {
        // Always allow for a command that changes no data (upstream's safe ones), beside the rule
        // for a change Undo puts back. By the agent's own message, as it was asked about.
        let safe_always = ask.offer.is_none() && self.in_agents_turn(&ask.command, |app| app.agent_always_safe(ask));
        // Why it's asked (fork issue 188): no rule of the person's covers it, Always allow is
        // paused, it isn't on the list of commands agents run unasked, or nothing can cover it.
        // (Asked after new mail arrived is said with how it came.)
        let rule_offered = ask.offer.is_some() && ask.offers_always();
        let why = match (rule_offered, safe_always, ask.origin.from_mail) {
            (_, _, true) => None,
            (true, _, _) if self.session.prefs.ai.always_paused => Some(crate::panes::assistant::why_said(Why::Paused)),
            (true, _, _) => Some(crate::panes::assistant::why_said(Why::NoRule)),
            (false, true, _) => Some(tl!("Not on the list of commands agents run without asking")),
            (false, false, _) => Some(crate::panes::assistant::why_said(Why::NotReversible)),
        };
        let rule = ask.offer.as_ref().filter(|_| ask.offers_always() && !self.session.prefs.ai.always_paused);
        let covers = match rule {
            Some(offer) => Some(tf!("From now on, without asking: {rule}", rule = crate::panes::assistant::allowed_offer_said(&self.session, offer))),
            None => safe_always.then(|| tl!("Agents run this command from now on without asking").to_string()),
        };
        Offered { covers, why, granting: self.ui.agents.granting == Some(ask.ticket) }
    }

    /// The question's words and buttons: what was pressed, and how tall it is with what scrolls
    /// whole (to its most), however tall its window is now.
    fn agent_question_body(&mut self, ui: &mut Ui, ask: &AgentAsk, offered: &Offered) -> (Pressed, f32) {
        let t = self.ui.tokens;
        let top = ui.cursor().top();
        // Asked again, changed, or another come to the front: Allow waits a moment. By this
        // window's own time, which goes on with MailCraft minimized.
        let now = ui.input(|i| i.time);
        if self.ui.agents.front != ask.ticket {
            (self.ui.agents.front, self.ui.agents.front_since) = (ask.ticket, now);
        }
        let new_in_front = now - self.ui.agents.front_since < ALLOW_HOLD;
        // (The one in front isn't always the first: a command waited on goes before a proposal.)
        let its_own = |a: &&mut AgentAsk| a.ticket == ask.ticket;
        let held = new_in_front
            || (ask.changed && self.ui.agents.asks.iter_mut().find(its_own).is_some_and(|a| now - *a.held_from.get_or_insert(now) < ALLOW_HOLD));
        if held {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(ALLOW_HOLD));
        }
        ui.add(egui::Label::new(RichText::new(wants(ask)).strong()).wrap());
        if ask.changed {
            let changed = if ask.command == "compose.send" {
                tl!("The message changed after you were asked. This is what Send sends now:")
            } else {
                tl!("What it acts on changed after you were asked. This is what it does now:")
            };
            ui.add(egui::Label::new(RichText::new(changed).color(t.warn)).wrap());
        }
        // What it's about, in words, scrolled where it's long (Allow stays in sight); the command
        // and its params as sent, folded away.
        let mut hidden = 0.0;
        let mut scrolled = |ui: &mut Ui, id: &str, add: &mut dyn FnMut(&mut Ui)| {
            let most = crate::sizes::SCROLLED_MAX_H;
            let out = egui::ScrollArea::vertical().id_salt((id, ask.ticket)).max_height(most).min_scrolled_height(0.0).show(ui, |ui| add(ui));
            hidden += (out.content_size.y.min(most) - out.inner_rect.height()).max(0.0);
        };
        scrolled(ui, "agent-ask-about", &mut |ui| {
            for line in &ask.about {
                ui.add(egui::Label::new(RichText::new(line.as_str()).color(t.text)).wrap());
            }
        });
        // That new mail woke it, and why it's asked. Who asks is said once beside the request,
        // in its first line ([`wants`]): its app's say of it again is in Details, with who is
        // behind it.
        for line in woken_said(&ask.origin).into_iter().chain(offered.why.map(str::to_string)) {
            ui.add(egui::Label::new(RichText::new(line).small().color(t.dim)).wrap());
        }
        let open = ask.open || ask.about.is_empty();
        egui::CollapsingHeader::new(tl!("Details")).id_salt(("agent-ask", ask.ticket)).default_open(open).show(ui, |ui| {
            // Who is behind it, as a change's card says it: the request's own number,
            // MailCraft's, apart from the name its app gives itself.
            let who = crate::panes::assistant::Who::outside(ask.ticket, asked_how(&ask.origin));
            crate::panes::assistant::who_show(ui, &t, &who);
            ui.label(RichText::new(ask.command.as_str()).monospace().color(t.dim));
            if ask.params.as_object().is_some_and(|o| !o.is_empty()) {
                scrolled(ui, "agent-ask-params", &mut |ui| {
                    ui.add(egui::Label::new(RichText::new(ask.shown.as_str()).monospace().small()).wrap());
                });
            }
        });
        ui.add_space(crate::sizes::GAP_S);
        let spaced = |ui: &mut Ui| ui.spacing_mut().item_spacing = egui::vec2(crate::sizes::GAP_S, crate::sizes::GAP_S);
        let mut pressed = Pressed { grant: offered.granting, ..Pressed::default() };
        // Always allow was pressed: before it's made, what it covers and where it's taken back;
        // then the one button that makes it, or Cancel.
        let buttons = if let (true, Some(covers)) = (offered.granting, offered.covers.as_ref()) {
            let said = ui.add(egui::Label::new(RichText::new(covers).color(t.text)).wrap());
            ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
            let back = tl!("Forget it under File › Options › AI agents");
            ui.add(egui::Label::new(RichText::new(back).small().color(t.dim)).wrap());
            ui.horizontal_wrapped(|ui| {
                spaced(ui);
                if dialog_button(ui, ButtonKind::Primary, "Allow from now on", &t, !held).clicked() {
                    pressed.answer = Some((true, true));
                }
                if dialog_button(ui, ButtonKind::Secondary, "Cancel", &t, true).clicked() {
                    pressed.grant = false;
                }
            })
        } else {
            pressed.grant = false;
            ui.horizontal_wrapped(|ui| {
                spaced(ui);
                if dialog_button(ui, ButtonKind::Primary, "Allow", &t, !held).clicked() {
                    pressed.answer = Some((true, false));
                }
                // What it would allow is said before it's made: pressed, it asks once more.
                if let Some(covers) = &offered.covers
                    && dialog_button(ui, ButtonKind::Secondary, "Always allow", &t, !held).on_hover_text(covers.as_str()).clicked()
                {
                    pressed.grant = true;
                }
                if ask.origin.proposal.is_some()
                    && dialog_button(ui, ButtonKind::Secondary, "Later", &t, true)
                        .on_hover_text(tl!("It stays listed with what waits for you"))
                        .clicked()
                {
                    pressed.later = true;
                }
                if dialog_button(ui, ButtonKind::Secondary, "Deny", &t, true).clicked() {
                    pressed.answer = Some((false, false));
                }
            })
        };
        // Under the buttons: over them, another ask coming moved them down as one was clicked.
        let mut foot = buttons.response.rect.bottom();
        let waiting = self.ui.agents.asks.iter().filter(|a| !a.later).count();
        if waiting > 1 {
            foot = ui.label(RichText::new(tf!("{n} more waiting", n = waiting - 1)).color(t.dim).small()).rect.bottom();
        }
        // (Its last row's foot: the panel it's in is as tall as the window.)
        (pressed, foot - top + hidden)
    }
}

/// How an ask came, in words: the name the agent's client gives itself (its own say), and that
/// arriving mail woke it. For where its first line doesn't name it: the question's Details, a
/// row of Waiting for you, File › Options › AI agents.
pub(crate) fn asked_how(origin: &Origin) -> Vec<String> {
    let named = origin.client.as_ref().map(|client| tf!("Its app says it is {name}", name = client));
    named.into_iter().chain(woken_said(origin)).collect()
}

/// That arriving mail woke the agent that asks, when it did.
fn woken_said(origin: &Origin) -> Option<String> {
    origin.from_mail.then(|| tl!("Asked after new mail arrived").to_string())
}

/// What it asks, and by whom: the name the agent gives itself, when it gives one (issue #255:
/// with more than one, which asked wasn't said). It's the agent's own word, so it's in quotes.
fn wants(ask: &AgentAsk) -> String {
    let command = tl!(ask.label);
    if ask.by.is_empty() {
        tf!("An AI agent wants to: {command}", command = command)
    } else {
        tf!("“{agent}”, an AI agent, wants to: {command}", agent = ask.by, command = command)
    }
}
