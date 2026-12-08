//! The small window above the rest where the person answers what an agent asks: Allow,
//! Always allow or Deny, with what it's about in words and the details folded away. What the
//! assistant's Waiting for you answered is answered here, the same way.
use super::*;

impl AgentAsk {
    /// Whether the person may allow it always: a command of MailCraft's, not a change to the
    /// agents' store, which is asked about each time.
    pub(crate) fn offers_always(&self) -> bool {
        store_action(&self.command).is_none()
    }

    /// Whether it's read in full here before it's answered: a script (its text is what's
    /// allowed), or what this window opens at once. The assistant's Waiting for you brings it
    /// here rather than answering it.
    pub(crate) fn read_there(&self) -> bool {
        self.open || SCRIPTS.contains(&self.command.as_str())
    }
}

/// The asks whose details are a script's text.
const SCRIPTS: [&str; 3] = ["agents.scriptWrite", "agents.scriptPropose", "script.run"];

impl Agents {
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
            let always = always && self.ui.agents.asks.iter().any(|a| a.ticket == ticket && a.offers_always());
            self.agent_decide(ticket, allow, always);
        }
        let Some(ask) = self.ui.agents.asks.first().cloned() else { return };
        // Easy to miss behind the agent's own window (issue #255: calls timed out waiting): each
        // ask, as it comes up, brings MailCraft forward and is said in a notification.
        if ask.ticket != self.ui.agents.announced {
            self.ui.agents.announced = ask.ticket;
            if self.ui.in_tray {
                self.show_window(ctx);
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
            let mut body = tf!("An AI agent wants to: {command}", command = tl!(ask.label));
            for line in ask.about.iter().take(3) {
                body.push('\n');
                body.push_str(line);
            }
            self.services.notify(tl!("An AI agent asks"), &body);
        }
        let t = self.ui.tokens;
        let mut decided = None;
        egui::Window::new(tl!("An AI agent asks"))
            .id(egui::Id::unique("agents-asking"))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -40.0))
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(egui::RichText::new(tf!("An AI agent wants to: {command}", command = tl!(ask.label))).strong());
                // What it's about, in words; the command and its params as sent, folded away.
                for line in &ask.about {
                    ui.add(egui::Label::new(egui::RichText::new(line.as_str()).color(t.text)).wrap());
                }
                egui::CollapsingHeader::new(tl!("Details")).id_salt(("agent-ask", ask.ticket)).default_open(ask.open || ask.about.is_empty()).show(
                    ui,
                    |ui| {
                        ui.label(egui::RichText::new(ask.command.as_str()).monospace().color(t.dim));
                        if ask.params.as_object().is_some_and(|o| !o.is_empty()) {
                            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                                ui.label(egui::RichText::new(ask.shown.as_str()).monospace().small());
                            });
                        }
                    },
                );
                if self.ui.agents.asks.len() > 1 {
                    ui.label(egui::RichText::new(tf!("{n} more waiting", n = self.ui.agents.asks.len() - 1)).color(t.dim).small());
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(tl!("Allow")).clicked() {
                        decided = Some((true, false));
                    }
                    if ask.offers_always()
                        && ui.button(tl!("Always allow")).on_hover_text(tl!("Agents run this command from now on without asking")).clicked()
                    {
                        decided = Some((true, true));
                    }
                    if ui.button(tl!("Deny")).clicked() {
                        decided = Some((false, false));
                    }
                });
            });
        if let Some((allow, always)) = decided {
            self.agent_decide(ask.ticket, allow, always);
        }
    }
}
