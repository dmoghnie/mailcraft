//! Options' AI agents card (issue #255): whether agents may use MailCraft through its MCP server,
//! how they connect, the proposals waiting for an answer, and what they do without asking: the
//! changes Always allow covers for them (design G), and their older list of commands. What they
//! asked lately is in File › Info ([`log`]).

use super::*;
use crate::panes::assistant::{allowed_accounts_said, allowed_action_said};
use mailcraft_engine::allowing::AllowSource;

pub(super) fn agents(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = &st.tokens;
    card(ui, t, tl!("AI agents"), None, |ui| {
        let about = tl!(
            "An AI assistant on this computer (Claude Desktop, Claude Code…) reads your mail, calendar, tasks and people through MailCraft's MCP server, and asks here before each command it wants to run. Off, it reaches nothing."
        );
        switch_row(
            s,
            ui,
            t,
            true,
            Switch { label: tl!("Let AI agents use MailCraft"), about: Some(about), on: s.prefs.agents, cmd: "options.agents" },
            acts,
        );
        if s.prefs.agents {
            setting(
                ui,
                t,
                false,
                tl!("Connect an assistant"),
                Some(tl!("Add MailCraft's MCP server to it: the command mailcraft-cli with the argument mcp")),
                |_| {},
            );
            let about = tl!("Each command is asked about here first, but the safe ones you let run without asking. Off, agents only read.");
            switch_row(
                s,
                ui,
                t,
                false,
                Switch { label: tl!("Let AI agents ask to run commands"), about: Some(about), on: s.prefs.agents_run, cmd: "options.agentsRun" },
                acts,
            );
            if s.prefs.agents_run {
                let about = tl!(
                    "Reading, searching, moving around, how the window looks, and writing in messages they began. Everything else is always asked about first."
                );
                switch_row(
                    s,
                    ui,
                    t,
                    false,
                    Switch {
                        label: tl!("Run safe commands without asking"),
                        about: Some(about),
                        on: s.prefs.agents_always_all,
                        cmd: "options.agentsAlwaysAll",
                    },
                    acts,
                );
            }
            // Each account, read by agents or kept from them.
            if s.accounts.len() > 1 || !s.agents_kept().is_empty() {
                setting(
                    ui,
                    t,
                    false,
                    tl!("Accounts AI agents read"),
                    Some(tl!("One turned off is left out of all they read, and they can't take pictures of the window")),
                    |_| {},
                );
                for a in &s.accounts {
                    let id = a.config.id.as_str();
                    let name = if a.config.email.is_empty() { a.config.name.as_str() } else { a.config.email.as_str() };
                    // One the organisation keeps from agents: off, and not the person's to turn on.
                    if s.org_keeps_from_agents(id) {
                        setting(ui, t, false, name, Some(tl!("Your organisation keeps it from AI agents")), |ui| {
                            ui.add_enabled_ui(false, |ui| widgets::switch(ui, t, &mut false, name));
                        });
                        continue;
                    }
                    setting_by(s, "options.agentsAccount", ui, t, false, name, None, |ui| {
                        let mut on = s.agent_sees(id);
                        if widgets::switch(ui, t, &mut on, name).changed() {
                            acts.push(Action::Run("options.agentsAccount", json!({"account": id, "on": on})));
                        }
                    });
                }
            }
        }
        proposals(st, ui, acts);
        always_rules(s, t, ui, acts);
        // Those asked about every time never run without asking, however allowed: one kept from
        // before that was so counts for nothing, and isn't listed.
        let unasked: Vec<&String> =
            s.prefs.agents_always.iter().filter(|id| s.registry().get(id).is_some_and(|c| c.agents_free_why().is_some())).collect();
        if !unasked.is_empty() {
            setting(ui, t, false, tl!("Run without asking"), Some(tl!("Commands agents run without asking first")), |_| {});
            // Each one by its name, its id below it, as the commands are listed to agents.
            for id in unasked {
                let label = s.registry().get(id).map(|c| tl!(c.label).to_string()).unwrap_or_else(|| id.clone());
                setting_by(s, "options.agentsAlways", ui, t, false, &label, Some(id), |ui| {
                    if ui.button(tl!("Forget")).clicked() {
                        acts.push(Action::Run("options.agentsAlways", json!({"forget": id})));
                    }
                });
            }
        }
    });
}

/// The proposals agents made that wait for the person, each with Show, Allow (but a script, read
/// in full in the asking window first) and Deny.
fn proposals(st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = &st.tokens;
    let waiting: Vec<_> = st.agents.proposals.waiting().filter_map(|ticket| st.agents.asks.iter().find(|a| a.ticket == ticket)).collect();
    if waiting.is_empty() {
        return;
    }
    setting(ui, t, false, tl!("Proposals waiting"), Some(tl!("Changes AI agents proposed, waiting for your answer")), |_| {});
    for ask in waiting {
        let what = tf!("An AI agent proposes: {command}", command = tl!(ask.label));
        let about = ask.about.iter().cloned().chain(crate::app::asked_how(&ask.origin)).collect::<Vec<_>>().join("\n");
        ui.push_id(("agent-proposal", ask.ticket), |ui| {
            setting(ui, t, false, &what, Some(&about), |ui| {
                if super::ai::button(ui, &what, tl!("Deny"), true).clicked() {
                    acts.push(Action::AgentProposal(ask.ticket, Some(false)));
                }
                // A script is read in full in the asking window before it's allowed: Show alone.
                if !ask.read_there() && super::ai::button(ui, &what, tl!("Allow"), true).clicked() {
                    acts.push(Action::AgentProposal(ask.ticket, Some(true)));
                }
                if super::ai::button(ui, &what, tl!("Show"), true).clicked() {
                    acts.push(Action::AgentProposal(ask.ticket, None));
                }
            });
        });
    }
}

/// The Always allow rules for outside agents: each change and the accounts it covers, with Forget.
fn always_rules(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let rules: Vec<_> = s.prefs.ai.always.iter().filter(|r| r.source == AllowSource::OutsideAgents).collect();
    if rules.is_empty() {
        return;
    }
    let about = tl!("Changes Undo puts back that AI agents make without asking, in the accounts named. Never after new mail woke them");
    setting(ui, t, false, tl!("Always allowed for AI agents"), Some(about), |_| {});
    for (i, r) in rules.into_iter().enumerate() {
        let change = allowed_action_said(s, &r.action);
        let accounts = allowed_accounts_said(s, &r.accounts);
        ui.push_id(("agent-always", i), |ui| {
            setting(ui, t, false, &change, Some(&accounts), |ui| {
                if super::ai::button(ui, &change, tl!("Forget"), true).clicked() {
                    acts.push(Action::Run("assistant.allow", json!({"action": r.action, "accounts": r.accounts, "source": r.source, "on": false})));
                }
            });
        });
    }
}

/// What agents asked lately, and what came of it (File › Info): the newest first.
pub(in crate::panes::backstage) fn log(s: &Session, t: &Tokens, agents: &crate::app::Agents, ui: &mut Ui) {
    let lines: Vec<&crate::AgentLogLine> = agents.log.iter().rev().collect();
    if lines.is_empty() && s.ai.agent_history.is_empty() && !s.prefs.agents {
        return;
    }
    card(ui, t, tl!("What AI agents did"), None, |ui| {
        ui.collapsing(tl!("Activity history"), |ui| {
            history::show(s, ui, true, |ui, _, entry| {
                ui.horizontal_wrapped(|ui| {
                    ui.small(crate::i18n::date(&mailcraft_engine::model::dates::when_text(entry.at, &s.clock)));
                    ui.label(&entry.purpose);
                    ui.label(history::outcome(&entry.outcome));
                });
            });
        });
        ui.small(tl!("Recent"));
        if lines.is_empty() {
            ui.label(RichText::new(tl!("Nothing yet")).color(t.dim));
        }
        for l in lines {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(crate::calendar::hm(l.at, s)).color(t.dim));
                ui.label(RichText::new(l.what.as_str()).monospace());
                ui.label(RichText::new(l.outcome.text()).color(t.dim));
                if let Some(unasked) = l.unasked {
                    ui.label(RichText::new(unasked.text()).color(t.dim));
                }
            });
        }
    });
}
