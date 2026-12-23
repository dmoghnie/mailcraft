//! The small window above the rest where the person answers what an agent asks: Allow,
//! Always allow (a rule for outside agents where Undo puts the change back, or a command that
//! changes no data put on their list) or Deny, with what
//! it's about in words, the name the agent's client gives itself, and the details folded away.
//! A proposal (one the agent doesn't wait on) can be put off with Later: it stays waiting as a
//! row of Waiting for you, and in File › Options › AI agents, each leading back here. What the
//! assistant's Waiting for you answered is answered here, the same way. A request arriving
//! never takes the keyboard (fork issue 192): it's said in a notification and asks for
//! attention, and the window comes forward when the person turns to it.
use super::*;
use mailcraft_engine::allowing::Why;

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
    /// The name its client gave itself, as it gave it: never taken as proof of who it is.
    pub(crate) client: Option<String>,
    /// The proposal this is ([`proposals`]): answered when the agent reads it, not on its
    /// connection.
    pub(crate) proposal: Option<String>,
}

impl Origin {
    /// What `params` of `engine.execute` or `engine.propose` say of where they come from.
    pub(super) fn of(params: &Value) -> Origin {
        let client = params.get("client").and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty() && !c.chars().any(char::is_control));
        Origin {
            from_mail: params.get("fromMail").and_then(Value::as_bool) == Some(true),
            client: client.map(|c| c.chars().take(CLIENT_CHARS).collect()),
            proposal: None,
        }
    }
}

/// The most characters of the name a client gives itself that are shown.
const CLIENT_CHARS: usize = 60;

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
    /// The commands agents asked to run, waiting for the user: a small window above the rest.
    pub(crate) fn agents_asking_window(&mut self, ctx: &egui::Context) {
        if self.agents_settling() {
            self.agents_settle(ctx.input(|i| i.time));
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
        let Some(ask) = self.ui.agents.asks.iter().find(|a| Some(a.ticket) == front).cloned() else { return };
        // Easy to miss behind the agent's own window (issue #255: calls timed out waiting): each
        // ask, as it comes up, asks for the person's attention (the window's button in the
        // taskbar or the Dock) and is said in a notification. It never brings the window
        // forward or takes the keyboard (fork issue 192): the person may be typing, here or in
        // another program, and a key meant for that would land in MailCraft. A proposal was
        // said as it came ([`MailApp::proposals_follow`]): nobody waits on it.
        if ask.origin.proposal.is_some() {
            self.ui.agents.announced = ask.ticket;
        }
        if ask.ticket != self.ui.agents.announced {
            self.ui.agents.announced = ask.ticket;
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
            // What it's about, as a proposal's notification says it: nothing of an account
            // kept online only.
            let (body, _) = self.ask_said(&ask, tf!("An AI agent wants to: {command}", command = tl!(ask.label)));
            self.services.notify(tl!("An AI agent asks"), &body);
        }
        let t = self.ui.tokens;
        // Always allow for a command that changes no data (upstream's safe ones), beside the rule
        // for a change Undo puts back.
        let safe_always = ask.offer.is_none() && self.in_agents_turn(&ask.command, |app| app.agent_always_safe(&ask));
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
        // Always allow was pressed for this ask: what it would allow is said before it's made.
        let granting = self.ui.agents.granting == Some(ask.ticket);
        let mut grant = granting;
        let mut decided = None;
        let mut later = false;
        // Asked again, changed: Allow waits a moment.
        let now = ctx.input(|i| i.time);
        if self.ui.agents.front != ask.ticket {
            (self.ui.agents.front, self.ui.agents.front_since) = (ask.ticket, now);
        }
        let new_in_front = now - self.ui.agents.front_since < ALLOW_HOLD;
        let held = new_in_front
            || (ask.changed
                && self
                    .ui
                    .agents
                    .asks
                    .iter_mut()
                    .find(|a| a.ticket == ask.ticket)
                    .is_some_and(|a| now - *a.held_from.get_or_insert(now) < ALLOW_HOLD));
        if held {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(ALLOW_HOLD));
        }
        let changed_text = if ask.command == "compose.send" {
            tl!("The message changed after you were asked. This is what Send sends now:")
        } else {
            tl!("What it acts on changed after you were asked. This is what it does now:")
        };
        egui::Window::new(tl!("An AI agent asks"))
            .id(egui::Id::unique("agents-asking"))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -40.0))
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(egui::RichText::new(tf!("An AI agent wants to: {command}", command = tl!(ask.label))).strong());
                if ask.changed {
                    ui.add(egui::Label::new(egui::RichText::new(changed_text).color(t.warn)).wrap());
                }
                // What it's about, in words, scrolled where it's long (Allow stays in sight); the
                // command and its params as sent, folded away.
                egui::ScrollArea::vertical().id_salt(("agent-ask-about", ask.ticket)).max_height(crate::sizes::SCROLLED_MAX_H).show(ui, |ui| {
                    for line in &ask.about {
                        ui.add(egui::Label::new(egui::RichText::new(line.as_str()).color(t.text)).wrap());
                    }
                });
                for line in asked_how(&ask.origin).into_iter().chain(why.map(str::to_string)) {
                    ui.add(egui::Label::new(egui::RichText::new(line).small().color(t.dim)).wrap());
                }
                egui::CollapsingHeader::new(tl!("Details")).id_salt(("agent-ask", ask.ticket)).default_open(ask.open || ask.about.is_empty()).show(
                    ui,
                    |ui| {
                        // Who is behind it, as a change's card says it: the request's own
                        // number, MailCraft's, apart from the name its app gives itself.
                        let who = crate::panes::assistant::Who::outside(ask.ticket, asked_how(&ask.origin));
                        crate::panes::assistant::who_show(ui, &t, &who);
                        ui.label(egui::RichText::new(ask.command.as_str()).monospace().color(t.dim));
                        if ask.params.as_object().is_some_and(|o| !o.is_empty()) {
                            egui::ScrollArea::vertical().max_height(crate::sizes::SCROLLED_MAX_H).show(ui, |ui| {
                                ui.label(egui::RichText::new(ask.shown.as_str()).monospace().small());
                            });
                        }
                    },
                );
                let more = self.ui.agents.asks.iter().filter(|a| !a.later).count();
                if more > 1 {
                    ui.label(egui::RichText::new(tf!("{n} more waiting", n = more - 1)).color(t.dim).small());
                }
                ui.add_space(6.0);
                // What Always allow would allow from now on: a rule for a change Undo puts back,
                // or (not for what's asked about however agents are allowed: it would ask again)
                // the command on the list agents run without asking.
                let rule = ask.offer.as_ref().filter(|_| ask.offers_always() && !self.session.prefs.ai.always_paused);
                let covers = match rule {
                    Some(offer) => {
                        Some(tf!("From now on, without asking: {rule}", rule = crate::panes::assistant::allowed_offer_said(&self.session, offer)))
                    }
                    None => safe_always.then(|| tl!("Agents run this command from now on without asking").to_string()),
                };
                // Before it's made, what it covers and where it's taken back; then the one button
                // that makes it, or Cancel.
                if let (true, Some(covers)) = (granting, covers.as_ref()) {
                    let said = ui.add(egui::Label::new(egui::RichText::new(covers).color(t.text)).wrap());
                    ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
                    let back = tl!("Forget it under File › Options › AI agents");
                    ui.add(egui::Label::new(egui::RichText::new(back).small().color(t.dim)).wrap());
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!held, egui::Button::new(tl!("Allow from now on"))).clicked() {
                            decided = Some((true, true));
                        }
                        if ui.button(tl!("Cancel")).clicked() {
                            grant = false;
                        }
                    });
                    return;
                }
                grant = false;
                ui.horizontal(|ui| {
                    if ui.add_enabled(!held, egui::Button::new(tl!("Allow"))).clicked() {
                        decided = Some((true, false));
                    }
                    if let Some(covers) = &covers
                        && ui.add_enabled(!held, egui::Button::new(tl!("Always allow"))).on_hover_text(covers.as_str()).clicked()
                    {
                        grant = true;
                    }
                    if ask.origin.proposal.is_some()
                        && ui.button(tl!("Later")).on_hover_text(tl!("It stays listed with what waits for you")).clicked()
                    {
                        later = true;
                    }
                    if ui.button(tl!("Deny")).clicked() {
                        decided = Some((false, false));
                    }
                });
            });
        self.ui.agents.granting = grant.then_some(ask.ticket);
        if later && let Some(a) = self.ui.agents.asks.iter_mut().find(|a| a.ticket == ask.ticket) {
            a.later = true;
            self.ui.agents.proposals.put_off(ask.ticket);
        }
        if let Some((allow, always)) = decided {
            self.agent_decide(ask.ticket, allow, always);
        }
    }
}

/// How an ask came, in words: the name the agent's client gives itself (its own say), and that
/// arriving mail woke it.
pub(crate) fn asked_how(origin: &Origin) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(client) = &origin.client {
        lines.push(tf!("Its app says it is {name}", name = client));
    }
    if origin.from_mail {
        lines.push(tl!("Asked after new mail arrived").to_string());
    }
    lines
}
