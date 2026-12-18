//! Options' AI cards: the models MailCraft's own AI may ask, how far each account's mail may go
//! to them, the scripts it keeps, the MCP servers its scripts use, the web, what it remembers, and the record of what went where. Nothing is sent until a model is added and an
//! account's mail let go to it.

mod allowed;
mod browser;
mod instructions;
mod library;
mod memory;
mod replies;
mod spending;
mod web;

pub(super) use allowed::{allowed, of_automation as allowed_of_automation, rules as allowed_rules};
pub(super) use instructions::instructions;
pub(super) use memory::{changes as memory_changes, memory, remembered as memories, to_review as memory_to_review};
pub(super) use replies::replies;
pub(super) use spending::report as spending_report;
pub(super) use web::web;

use super::*;
use crate::dialogs::{AiModelForm, ScriptForm, ServerForm, SkillForm, skill_said};
use mailcraft_engine::model::{McpTarget, dates};
use mailcraft_engine::{AiProfile, AiReach, AiTask, AiTest, DigestWhen, KeptScript, McpServer, MeaningProgress, STYLE_MOST, ServerTools, Skill};

/// The most of a test's answer shown, in characters.
const ANSWER_SHOWN: usize = 120;
/// How long chats can be kept, in days (0: until deleted).
const KEEP_CHATS: [u32; 5] = [0, 7, 30, 90, 365];

/// The models, and the switch that keeps every question on this computer or its network.
pub(super) fn models(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let ai = &s.prefs.ai;
    let about =
        tl!("A language model you add can answer questions about your mail. Nothing goes to one until you add it and let an account's mail go to it");
    card(ui, t, tl!("AI"), Some(about), |ui| {
        let local_only = Switch {
            label: tl!("Use models on this computer or its network alone"),
            about: Some(tl!("No mail goes to a cloud provider, whatever an account allows")),
            on: ai.local_only,
            cmd: "ai.localOnly",
        };
        switch_row(s, ui, t, true, local_only, acts);
        for p in &ai.profiles {
            profile(s, t, ui, p, acts);
        }
        let more = tl!("On this computer, such as Ollama, or at a cloud provider, with its key");
        setting(ui, t, false, tl!("Add a model"), Some(more), |ui| {
            if ui.button(tl!("Add…")).clicked() {
                acts.push(Action::Dialog(Dialog::AiModel(Box::default())));
            }
        });
    });
}

pub(super) fn tasks(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    card(ui, t, tl!("Tasks"), None, |ui| {
        if s.prefs.ai.profiles.is_empty() {
            add_model(ui, acts);
        } else {
            uses(s, t, ui, s.prefs.ai.profiles.len() > 1, acts);
        }
    });
}

fn add_model(ui: &mut Ui, acts: &mut Vec<Action>) {
    if ui.link(tl!("Add a model")).clicked() {
        acts.push(Action::Run("ui.aiSettings", json!({"section":"models"})));
    }
}

pub(super) fn arriving(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let ai = &s.prefs.ai;
    card(ui, t, tl!("Inbox"), None, |ui| {
        if ai.profiles.is_empty() {
            add_model(ui, acts);
        } else {
            let needs_me = Switch {
                label: tl!("Mark mail that needs me"),
                about: Some(tl!(
                    "Mail arriving in the Inbox is read by the model for quick decisions, where its account's mail may go, and marked Needs me when it asks something of you"
                )),
                on: ai.needs_me,
                cmd: "ai.needsMe",
            };
            switch_row(s, ui, t, false, needs_me, acts);
            let triage = Switch {
                label: tl!("Suggest how to sort arriving mail"),
                about: Some(tl!(
                    "Mail arriving in the Inbox is read by the model for quick decisions, where its account's mail may go, and it suggests a category, pinning and the Inbox group its sender's mail belongs in. Nothing changes until you apply a suggestion"
                )),
                on: ai.triage,
                cmd: "ai.triage",
            };
            switch_row(s, ui, t, false, triage, acts);
            suggestions_waiting(s, t, ui, acts);
            super::spam_check::row(s, t, ui, acts);
            digest_when(s, t, ui, acts);
            digest_account(s, t, ui, acts);
        }
    });
}

pub(super) fn assistant(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let ai = &s.prefs.ai;
    card(ui, t, tl!("Chats"), None, |ui| {
        if !ai.profiles.is_empty() {
            style(s, t, ui, acts);
            helpers(s, t, ui, acts);
        }
        keep_chats(t, ui, ai.chats_days, acts);
    });
}

/// Whether the assistant may hand parts of its work to helpers (on until turned off).
fn helpers(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let label = tl!("Helpers");
    let about = tl!(
        "The assistant may hand a part of its work to a helper, a chat of its own that answers it. Helpers read only what the chat may, can't send or approve anything, and count in the chat's reply"
    );
    setting_by(s, "ai.helpers", ui, t, false, label, Some(about), |ui| {
        let mut on = !s.prefs.ai.helpers_off;
        if crate::widgets::switch(ui, t, &mut on, label).changed() {
            acts.push(Action::Run("ai.helpers", json!({"on": on})));
        }
    });
}

/// The suggestions MailCraft's AI made for arriving mail that wait, to look over, when any do.
fn suggestions_waiting(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let n = s.triage_suggestions().len();
    if n == 0 {
        return;
    }
    let about = tf!("Waiting: {n}", n = n);
    setting(ui, t, false, tl!("Suggestions"), Some(&about), |ui| {
        if button(ui, tl!("Suggestions"), tl!("Review…"), true).clicked() {
            acts.push(Action::Dialog(Dialog::Suggestions(Box::default())));
        }
    });
}

/// How the person writes, given with each email MailCraft's AI writes for them: learned from
/// their sent mail when they ask, and theirs to change (kept as it's left).
fn style(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let about =
        tl!("How you write, given with each email MailCraft's AI writes for you. Learned from your sent mail when you ask; change it as you like");
    setting(ui, t, false, tl!("Your writing style"), Some(about), |ui| {
        ui.vertical(|ui| {
            let id = egui::Id::unique("ai-style");
            let saved = s.style_shown()["style"].as_str().unwrap_or_default().to_string();
            let mut text: String = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| saved.clone());
            let edit = crate::widgets::text_area(&mut text).hint_text(tl!("None yet")).desired_width(320.0).desired_rows(4).char_limit(STYLE_MOST);
            let r = ui.add(edit);
            if r.lost_focus() && text.trim() != saved {
                acts.push(Action::Run("ai.setStyle", json!({"text": text.trim()})));
            }
            // Kept while it's typed in; the saved style shows again after.
            if r.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, text));
            } else {
                ui.data_mut(|d| d.remove::<String>(id));
            }
            let shown = s.style_shown();
            if shown["learning"].as_bool() == Some(true) {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tl!("Learning from your sent mail…")).color(t.dim));
                });
            } else if ui.button(tl!("Learn from my sent mail")).clicked() {
                acts.push(Action::Run("ai.learnStyle", json!({})));
            }
            let from: Vec<String> = shown["from"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a.as_str())
                .map(|a| crate::dialogs::memory_account_said(s, a))
                .collect();
            if !from.is_empty() {
                let said = tf!("Learned from the sent mail of {accounts}: told only to a model their mail may go to", accounts = from.join(", "));
                ui.add(egui::Label::new(RichText::new(said).small().color(t.dim)).wrap());
            }
            if let Some(e) = shown["error"].as_str() {
                ui.label(RichText::new(tf!("It couldn't be learned: {error}", error = e)).small().color(t.danger));
            }
        });
    });
}

/// The digest's setting, changed to `when` and `account` (none: every account's), in the
/// language the window is in.
fn digest_set(when: DigestWhen, account: Option<&str>) -> Action {
    Action::Run("ai.digestWhen", json!({"when": when.code(), "account": account, "language": crate::i18n::current().code()}))
}

/// When the digest is made by itself: only when asked for, each work day's morning, or its
/// morning and evening.
fn digest_when(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let when = s.prefs.ai.digest;
    let about = tl!(
        "Mail that came in, sorted by MailCraft's AI, at the start of your work hours on work days, and at their end too if you choose. Work hours are set under Calendar"
    );
    setting(ui, t, false, tl!("Digest"), Some(about), |ui| {
        let all = [DigestWhen::Off, DigestWhen::Mornings, DigestWhen::MorningsAndEvenings];
        let labels = [tl!("Only when asked"), tl!("Each morning"), tl!("Morning and evening")];
        let now = all.iter().position(|w| *w == when).unwrap_or(0);
        if let Some(i) = widgets::segmented(ui, t, "digest-when", &labels, now)
            && let Some(w) = all.get(i)
        {
            acts.push(digest_set(*w, s.prefs.ai.digest_account.as_deref()));
        }
    });
}

/// Whose mail the digest goes over, made by itself or from Home: every account's, or one
/// account's. Only where there's more than one account.
fn digest_account(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if s.accounts.len() < 2 {
        return;
    }
    let chosen = s.prefs.ai.digest_account.clone().filter(|a| s.account(a).is_some());
    let mut choices: Vec<Option<String>> = vec![None];
    choices.extend(s.accounts.iter().map(|a| Some(a.config.id.clone())));
    let said = |x: &Option<String>| match x {
        None => tl!("Every account").to_string(),
        Some(id) => {
            s.account(id).map_or_else(|| id.clone(), |a| if a.config.email.is_empty() { a.config.name.clone() } else { a.config.email.clone() })
        }
    };
    let about = tl!("Whose mail the digest goes over, made by itself or from Home");
    setting(ui, t, false, tl!("Mail in the digest"), Some(about), |ui| {
        let mut picked = chosen.clone();
        let r = egui::ComboBox::from_id_salt("ai-digest-account")
            .width(240.0)
            .selected_text(said(&chosen))
            .show_choices(ui, |ui| {
                for x in &choices {
                    ui.selectable_value(&mut picked, x.clone(), said(x));
                }
            })
            .response
            // The setting's name is beside it in the row, which doesn't hand it on.
            .accessible_name(tl!("Mail in the digest"));
        crate::drop_down::keys(ui, &r, &mut picked, &choices);
        if picked != chosen {
            acts.push(digest_set(s.prefs.ai.digest, picked.as_deref()));
        }
    });
}

/// How long the chats with the assistant are kept: until deleted, or so many days.
fn keep_chats(t: &Tokens, ui: &mut Ui, days: u32, acts: &mut Vec<Action>) {
    let about = tl!("Chats hold what MailCraft's AI was given and said, mail included. Older ones are deleted from this computer");
    let shown = |d: u32| if d == 0 { tl!("Always").to_string() } else { tf!("For {days} days", days = d) };
    setting(ui, t, false, tl!("Keep chats"), Some(about), |ui| {
        let r = egui::ComboBox::from_id_salt("ai-keep-chats")
            .width(160.0)
            .selected_text(shown(days))
            .show_choices(ui, |ui| {
                for d in KEEP_CHATS {
                    if ui.selectable_label(d == days, shown(d)).clicked() && d != days {
                        acts.push(Action::Run("ai.keepChats", json!({"days": d})));
                    }
                }
            })
            .response
            // The setting's name is beside it in the row, which doesn't hand it on.
            .accessible_name(tl!("Keep chats"));
        let mut chosen = days;
        crate::drop_down::keys(ui, &r, &mut chosen, &KEEP_CHATS);
        if chosen != days {
            acts.push(Action::Run("ai.keepChats", json!({"days": chosen})));
        }
    });
}

/// What a model whose prices are known cost this month and today, against its limits.
fn spending(s: &Session, p: &AiProfile) -> Vec<String> {
    let (month, today) = (s.ai_cost(&p.id), s.ai_cost_today(&p.id));
    let said = mailcraft_engine::money_said;
    let mut lines = vec![match p.spend_month {
        Some(m) if month >= m => tf!("It has spent its {limit} for this month: questions go to the model it falls back to", limit = said(m)),
        Some(m) => tf!("{spent} of {limit} spent this month", spent = said(month), limit = said(m)),
        None => tf!("{spent} spent this month", spent = said(month)),
    }];
    if let Some(m) = p.spend_day {
        lines.push(if today >= m {
            tf!("It has spent its {limit} for today: questions go to the model it falls back to", limit = said(m))
        } else {
            tf!("{spent} of {limit} spent today", spent = said(today), limit = said(m))
        });
    }
    lines
}

pub(super) fn budgets(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    card(ui, t, tl!("Spending"), None, |ui| {
        if s.prefs.ai.profiles.is_empty() {
            add_model(ui, acts);
        }
        for (i, p) in s.prefs.ai.profiles.iter().enumerate() {
            let mut lines = Vec::new();
            let used = s.ai_used(&p.id);
            match p.budget {
                Some(b) if s.ai_over_budget(p) => {
                    lines.push(tf!("It has used its {budget} tokens this month: questions go to the model it falls back to", budget = b))
                }
                Some(b) => lines.push(tf!("{used} of {budget} tokens used this month", used = used, budget = b)),
                None => lines.push(tf!("{used} tokens used this month", used = used)),
            }
            if let Some(b) = p.daily {
                let today = s.ai_used_today(&p.id);
                lines.push(if today >= b {
                    tf!("It has used its {budget} tokens for today: questions go to the model it falls back to", budget = b)
                } else {
                    tf!("{used} of {budget} tokens used today", used = today, budget = b)
                });
            }
            let (cache_read, cache_written) = s.ai_cached(&p.id);
            if cache_read > 0 || cache_written > 0 {
                lines.push(tf!(
                    "{read} tokens read from the provider's cache this month, {written} written to it",
                    read = cache_read,
                    written = cache_written
                ));
            }
            if p.prices.is_some() {
                lines.extend(spending(s, p));
            }
            setting(ui, t, i == 0, &p.name, Some(&lines.join("\n")), |ui| {
                if button(ui, &p.name, tl!("Change…"), true).clicked() {
                    acts.push(Action::Dialog(Dialog::AiModel(Box::new(AiModelForm::of(p)))));
                }
            });
        }
    });
}

/// A model: its name; what it is and where; its key and its last test; and what can be done.
fn profile(s: &Session, t: &Tokens, ui: &mut Ui, p: &AiProfile, acts: &mut Vec<Action>) {
    let mut lines = vec![tf!("{model} at {server}", model = p.endpoint.model, server = mailcraft_engine::ai_server(&p.endpoint.url))];
    lines.push(if p.local() {
        tl!("On this computer or its network").to_string()
    } else {
        tl!("At a cloud provider: mail you let go to it leaves this computer").to_string()
    });
    if let Some(e) = s.ai.key_errors.get(&p.id) {
        lines.push(tf!("Its key couldn't be kept: {error}", error = e));
    } else if p.has_key {
        lines.push(tl!("Its key is kept in this computer's keychain").to_string());
    }
    let testing = matches!(s.ai.tests.get(&p.id), Some(AiTest::Asking));
    match s.ai.tests.get(&p.id) {
        Some(AiTest::Asking) => lines.push(tl!("Testing…").to_string()),
        Some(AiTest::Answered { text }) => {
            let text: String = text.chars().filter(|c| !c.is_control()).take(ANSWER_SHOWN).collect();
            lines.push(tf!("It answered: {text}", text = text));
        }
        Some(AiTest::Failed { error }) => lines.push(tf!("The test failed: {error}", error = error)),
        None => {}
    }
    let about = lines.join("\n");
    setting(ui, t, false, &p.name, Some(&about), |ui| {
        if button(ui, &p.name, tl!("Remove"), true).clicked() {
            acts.push(Action::Run("ai.removeProfile", json!({"id": p.id})));
        }
        if button(ui, &p.name, tl!("Change…"), true).clicked() {
            acts.push(Action::Dialog(Dialog::AiModel(Box::new(AiModelForm::of(p)))));
        }
        if button(ui, &p.name, tl!("Test"), !testing).clicked() {
            acts.push(Action::Run("ai.test", json!({"profile": p.id})));
        }
    });
}

/// One of a model's or a script's buttons, named to a screen reader with whose it is first
/// (`Ollama: Test`): each row has the same ones.
pub(super) fn button(ui: &mut Ui, whose: &str, label: &str, enabled: bool) -> egui::Response {
    let resp = ui.add_enabled(enabled, egui::Button::new(label));
    widgets::named(ui, &resp, &format!("{whose}: {label}"), enabled, None);
    resp
}

/// The skills MailCraft's AI keeps, MailCraft's own among them, once there's a model: each
/// turned on or off, changed or deleted; and one added.
pub(super) fn skills(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if s.prefs.ai.profiles.is_empty() {
        return;
    }
    let about = tl!(
        "What MailCraft's AI is to do, said once: its instructions, the tools it may use and the model it asks. Each one on is offered as a chat begins"
    );
    let kept = s.skills();
    card(ui, t, tl!("Skills"), Some(about), |ui| {
        for (i, k) in kept.iter().enumerate() {
            skill(t, ui, i == 0, k, acts);
        }
        setting(ui, t, kept.is_empty(), tl!("Add a skill"), None, |ui| {
            if ui.button(tl!("Add…")).clicked() {
                acts.push(Action::Dialog(Dialog::Skill(Box::default())));
            }
        });
    });
}

/// A kept skill: its name and what it does, its buttons, and the switch that turns it on.
fn skill(t: &Tokens, ui: &mut Ui, first: bool, k: &Skill, acts: &mut Vec<Action>) {
    let name = skill_said(&k.name);
    let about = Some(skill_said(&k.about)).filter(|a| !a.is_empty());
    setting(ui, t, first, name, about, |ui| {
        if button(ui, name, tl!("Delete"), true).clicked() {
            acts.push(Action::Run("skill.delete", json!({"name": k.name})));
        }
        if button(ui, name, tl!("Change…"), true).clicked() {
            acts.push(Action::Dialog(Dialog::Skill(Box::new(SkillForm::of(k)))));
        }
        let mut on = !k.off;
        if widgets::switch(ui, t, &mut on, name).changed() {
            acts.push(Action::Run("skill.turn", json!({"name": k.name, "on": on})));
        }
    });
}

/// The scripts MailCraft's AI keeps, MailCraft's own among them, once there's a model: each
/// turned on or off, changed or deleted; and one added.
pub(super) fn scripts(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if s.prefs.ai.profiles.is_empty() {
        return;
    }
    let about = tl!(
        "Scripts MailCraft's AI kept to run again, and MailCraft's own. A model you let write and run scripts can run them; a change one calls for waits for your approval"
    );
    let kept = s.ai.assistant.kept_scripts();
    card(ui, t, tl!("Scripts"), Some(about), |ui| {
        let access = tl!("Allow scripts to use the internet");
        setting_by(s, "ai.scriptWeb", ui, t, true, access, None, |ui| {
            let mut on = s.prefs.ai.script_web_enabled;
            if widgets::switch(ui, t, &mut on, access).changed() {
                acts.push(Action::Run("ai.scriptWeb", json!({"on": on})));
            }
        });
        let label = tl!("Blocked domains for scripts (one per line)");
        setting_by(s, "ai.scriptBlockedHosts", ui, t, true, label, None, |ui| {
            ui.vertical(|ui| {
                let id = egui::Id::unique("script-https-hosts");
                let saved = s.prefs.ai.script_blocked_hosts.join("\n");
                // Keep an invalid draft available for correction. Once the engine accepts
                // an edit, use the canonical spelling and order from the saved settings.
                let draft = ui.data(|d| d.get_temp::<(String, String)>(id));
                let mut text = draft.filter(|(baseline, _)| baseline == &saved).map_or_else(|| saved.clone(), |(_, text)| text);
                let edit = ui.add(crate::widgets::text_area(&mut text).desired_rows(3).char_limit(25_400));
                ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(label));
                if text != saved {
                    ui.data_mut(|d| d.insert_temp(id, (saved.clone(), text.clone())));
                    if ui.button(tl!("Save")).clicked() {
                        let hosts: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
                        acts.push(Action::Run("ai.scriptBlockedHosts", json!({"hosts": hosts})));
                    }
                } else {
                    ui.data_mut(|d| d.remove::<(String, String)>(id));
                }
            });
        });
        browser::settings(s, t, ui, acts);
        if !kept.iter().any(|script| script.name == "review_saved_script") {
            setting(ui, t, false, tl!("Saved script reviewer"), None, |ui| {
                if ui.button(tl!("Install reviewer")).clicked() {
                    acts.push(Action::Run("script.installReviewer", json!({})));
                }
            });
        }
        library::list(s, t, ui, kept, acts);
        let more = tl!("Written in Rhai, as MailCraft's AI writes them");
        setting(ui, t, false, tl!("Add a script"), Some(more), |ui| {
            if ui.button(tl!("Add…")).clicked() {
                acts.push(Action::Dialog(Dialog::Script(Box::default())));
            }
        });
    });
}

/// A kept script: its name and what it does, its buttons, and the switch that turns it on.
fn kept_script(s: &Session, t: &Tokens, ui: &mut Ui, k: &KeptScript, acts: &mut Vec<Action>) {
    let usage = match k.last_direct_use {
        Some(at) => {
            let when = crate::i18n::date(&mailcraft_engine::model::dates::when_text(at, &s.clock));
            tf!("Direct calls: {count}. Last called: {when}", count = k.direct_runs, when = when)
        }
        None => tl!("No direct calls recorded").to_string(),
    };
    let mut detail = format!("{}\n{usage}", k.about);
    if let Some(at) = k.last_nested_use {
        let when = crate::i18n::date(&mailcraft_engine::model::dates::when_text(at, &s.clock));
        detail.push('\n');
        detail.push_str(&tf!("Calls from scripts: {count}. Last called: {when}", count = k.nested_runs, when = when));
    }
    let id = ui.make_persistent_id(("saved-script-details", &k.name));
    let mut expanded = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_default();
    setting(ui, t, false, &k.name, Some(&detail), |ui| {
        let details = button(ui, &k.name, tl!("Details"), true);
        ui.ctx().accesskit_node_builder(details.id, |node| node.set_expanded(expanded));
        if details.clicked() {
            expanded = !expanded;
            ui.data_mut(|d| d.insert_temp(id, expanded));
        }
        let mut pinned = k.pinned;
        let pin = ui.checkbox(&mut pinned, tl!("Pin"));
        ui.ctx().accesskit_node_builder(pin.id, |node| node.set_label(format!("{} {}", tl!("Pin"), k.name)));
        if pin.changed() {
            acts.push(Action::Run("script.pin", json!({"name": k.name, "pinned": pinned})));
        }
        if !k.pinned && button(ui, &k.name, tl!("Delete"), true).clicked() {
            acts.push(Action::Run("script.delete", json!({"name": k.name})));
        }
        if button(ui, &k.name, tl!("Change…"), true).clicked() {
            acts.push(Action::Dialog(Dialog::Script(Box::new(ScriptForm::of(k)))));
        }
        let mut on = !k.off;
        if widgets::switch(ui, t, &mut on, &k.name).changed() {
            acts.push(Action::Run("script.turn", json!({"name": k.name, "on": on})));
        }
    });
    if expanded && finding(ui).is_none() {
        library::evidence(ui, k, s.ai.assistant.kept_scripts());
    }
}

/// The MCP servers MailCraft's AI may use, once there's a model: each turned on or off,
/// changed, listed again or removed; and one added.
pub(super) fn servers(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if s.prefs.ai.profiles.is_empty() {
        return;
    }
    let about = tl!(
        "Tools of other programs and services, such as your notes or a search, for MailCraft's AI's scripts. Each is off until you turn it on, and gets an account's mail only as far as that account lets its mail go"
    );
    let servers = &s.prefs.ai.mcp;
    card(ui, t, tl!("MCP servers"), Some(about), |ui| {
        for (i, m) in servers.iter().enumerate() {
            server(s, t, ui, i == 0, m, acts);
        }
        let more = tl!("A program on this computer, or a server on the web");
        setting(ui, t, servers.is_empty(), tl!("Add an MCP server"), Some(more), |ui| {
            if ui.button(tl!("Add…")).clicked() {
                acts.push(Action::Dialog(Dialog::Server(Box::new(ServerForm::new()))));
            }
        });
    });
}

/// A server: its name; where it is, and what's known of its tools; its buttons, and the switch
/// that turns it on.
fn server(s: &Session, t: &Tokens, ui: &mut Ui, first: bool, m: &McpServer, acts: &mut Vec<Action>) {
    let known = s.ai.mcp_tools.as_ref().and_then(|k| k.get(&m.id));
    let mut lines = vec![match &m.target {
        McpTarget::Program { command, .. } => tf!("A program on this computer: {command}", command = command),
        McpTarget::Web { url, .. } => tf!("At {server}", server = mailcraft_engine::ai_server(url)),
    }];
    if !m.local() {
        lines.push(tl!("On the web: what MailCraft's AI sends it leaves this computer").to_string());
    }
    let listing = known.is_some_and(|k| k.listing);
    let (web, signed) = match &m.target {
        McpTarget::Web { oauth, .. } => (true, oauth.is_some()),
        McpTarget::Program { .. } => (false, false),
    };
    let signing = known.is_some_and(|k| k.signing);
    if signing {
        lines.push(tl!("Finish signing in in your browser").to_string());
    } else if signed {
        lines.push(tl!("Signed in").to_string());
    }
    match known {
        Some(k) if k.listing => lines.push(tl!("Listing its tools…").to_string()),
        Some(ServerTools { error: Some(e), .. }) => lines.push(tf!("Its tools couldn't be listed: {error}", error = e)),
        Some(k) if m.on => lines.push(tf!("Tools: {count}", count = k.tools.len())),
        _ => {}
    }
    if let Some(e) = s.ai.key_errors.get(&m.key_name()) {
        lines.push(tf!("Its key couldn't be kept: {error}", error = e));
    }
    let about = lines.join("\n");
    setting(ui, t, first, &m.name, Some(&about), |ui| {
        if button(ui, &m.name, tl!("Remove"), true).clicked() {
            acts.push(Action::Run("mcpServer.remove", json!({"id": m.id})));
        }
        if button(ui, &m.name, tl!("Change…"), true).clicked() {
            acts.push(Action::Dialog(Dialog::Server(Box::new(ServerForm::of(m)))));
        }
        if button(ui, &m.name, tl!("List again"), m.on && !listing).clicked() {
            acts.push(Action::Run("mcpServer.refresh", json!({"id": m.id})));
        }
        // A server on the web that asks for a sign-in: in the browser, with the person's account.
        if web && button(ui, &m.name, if signed { tl!("Sign in again…") } else { tl!("Sign in…") }, !signing).clicked() {
            acts.push(Action::Run("mcpServer.signIn", json!({"id": m.id})));
        }
        let mut on = m.on;
        if widgets::switch(ui, t, &mut on, &m.name).changed() {
            acts.push(Action::Run("mcpServer.turn", json!({"id": m.id, "on": on})));
        }
    });
}

/// Which model does each kind of work: the first one, unless another is chosen (search by
/// meaning: none, unless one is). `all`: every kind, not search by meaning's alone.
fn uses(s: &Session, t: &Tokens, ui: &mut Ui, all: bool, acts: &mut Vec<Action>) {
    let ai = &s.prefs.ai;
    let meaning = meaning_about(s);
    for (task, label, about) in [
        (AiTask::Chat, tl!("Model for questions"), tl!("Answers, summaries and drafts")),
        (AiTask::Decision, tl!("Model for quick decisions"), tl!("Short choices about mail: a small, fast model is enough")),
        (AiTask::Vision, tl!("Model for pictures"), tl!("Pictures in mail: a model that sees them. None chosen, the model for questions")),
        (AiTask::Meaning, tl!("Model for search by meaning"), meaning.as_str()),
    ]
    .into_iter()
    .filter(|(task, ..)| all || *task == AiTask::Meaning)
    {
        let chosen = ai.uses.get(&task).and_then(|id| ai.profile(id));
        let first = match task {
            AiTask::Vision => tl!("The model for questions"),
            AiTask::Meaning => tl!("None"),
            _ => tl!("The first model"),
        };
        let shown = chosen.map_or(first, |p| p.name.as_str());
        setting(ui, t, false, label, Some(about), |ui| {
            egui::ComboBox::from_id_salt(("ai-use", task.code())).width(220.0).selected_text(shown).show_choices(ui, |ui| {
                if ui.selectable_label(chosen.is_none(), first).clicked() {
                    acts.push(Action::Run("ai.use", json!({"task": task.code(), "profile": ""})));
                }
                for p in &ai.profiles {
                    let on = chosen.is_some_and(|c| c.id == p.id);
                    if ui.selectable_label(on, p.name.as_str()).clicked() && !on {
                        acts.push(Action::Run("ai.use", json!({"task": task.code(), "profile": p.id})));
                    }
                }
            });
        });
    }
}

/// What search by meaning does, and how far the mail is embedded for it, over every account: what
/// it's waiting for, or why it stopped.
fn meaning_about(s: &Session) -> String {
    let about = tl!(
        "The assistant's searches find mail by what it's about as well as by its words: an embedding model, such as nomic-embed-text. Each message's start is sent to it once. None: words alone"
    );
    let all: Vec<&MeaningProgress> = s.accounts.iter().filter_map(|a| s.meaning_progress(&a.config.id)).collect();
    if let Some(why) = all.iter().find_map(|p| p.error.as_deref()) {
        return format!("{about}\n{}", tf!("Search by meaning stopped: {why}", why = why));
    }
    let (done, total) = all.iter().fold((0u64, 0u64), |(d, t), p| (d.saturating_add(p.embedded), t.saturating_add(p.total)));
    if total == 0 {
        return about.to_string();
    }
    format!("{about}\n{}", tf!("{done} of {total} messages ready for search by meaning", done = done, total = total))
}

/// How far each account's mail may go: to no model, to those on this computer or its network,
/// or to any.
pub(super) fn accounts(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if s.prefs.ai.profiles.is_empty() {
        add_model(ui, acts);
        return;
    }
    if s.accounts.is_empty() {
        return;
    }
    let about = tl!("Off: no question asked holds its mail. Local models: only those on this computer or its network are asked");
    card(ui, t, tl!("Whose mail may go to a model"), Some(about), |ui| {
        let options = [tl!("Off"), tl!("Local models"), tl!("Any model")];
        for (i, a) in s.accounts.iter().enumerate() {
            let id = &a.config.id;
            let who = if a.config.email.is_empty() { a.config.name.as_str() } else { a.config.email.as_str() };
            let now = match s.prefs.ai.accounts.get(id) {
                None => 0,
                Some(AiReach::Local) => 1,
                Some(AiReach::Any) => 2,
            };
            setting(ui, t, i == 0, who, None, |ui| {
                if let Some(pick) = widgets::segmented_in(ui, t, &format!("ai-reach-{id}"), &options, who, now)
                    && pick != now
                    && let Some(reach) = ["off", "local", "any"].get(pick)
                {
                    acts.push(Action::Run("ai.allow", json!({"account": id, "reach": reach})));
                }
                draft_replies(s, ui, id, now != 0, acts);
            });
        }
    });
}

/// Whether account `id`'s mail that Needs me marks gets replies drafted: only where its mail may
/// go to a model (`allowed`) and Needs me is on.
fn draft_replies(s: &Session, ui: &mut Ui, id: &str, allowed: bool, acts: &mut Vec<Action>) {
    let was = s.prefs.ai.auto_drafts.contains(id);
    let mut on = was;
    let about = tl!("Mail that Needs me marks gets a reply written by the model, kept in Drafts for you to check and send. Nothing is sent by it");
    let why = if allowed { tl!("Turn on Mark mail that needs me first") } else { tl!("Let this account's mail go to a model first") };
    ui.add_enabled(allowed && s.prefs.ai.needs_me, egui::Checkbox::new(&mut on, tl!("Draft replies")))
        .on_hover_text(about)
        .on_disabled_hover_text(why);
    if on != was {
        acts.push(Action::Run("ai.autoDrafts", json!({"account": id, "on": on})));
    }
}

/// What went where: the newest questions, by when, what for, to which model, whose mail and how
/// much. What they said is never kept.
pub(super) fn record(s: &Session, t: &Tokens, ui: &mut Ui) {
    let about = tl!("The newest questions MailCraft's AI asked: when, what for, which model, whose mail and how much. What they said isn't kept");
    card(ui, t, tl!("What was sent"), Some(about), |ui| {
        // Only the heading belongs in settings search. Activity details are read on the Record page.
        if finding(ui).is_some() {
            return;
        }
        if s.ai.log.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(tl!("Nothing sent yet.")).color(t.faint).small());
            ui.add_space(8.0);
        }
        history::show(s, ui, false, |ui, i, e| {
            let when = crate::i18n::date(&dates::list_time(e.at, &s.clock));
            let purpose = match e.purpose.as_str() {
                "test" => tl!("A test").to_string(),
                "question" => tl!("A question").to_string(),
                other => other.to_string(),
            };
            let mut lines = vec![format!("{} · {}", e.profile, tf!("{model} at {server}", model = e.model, server = e.server))];
            if let Some(account) = &e.account {
                let who = s
                    .account(account)
                    .map_or(account.as_str(), |a| if a.config.email.is_empty() { a.config.name.as_str() } else { a.config.email.as_str() });
                lines.push(tf!("Mail of {account}", account = who));
            }
            lines.push(tf!(
                "{sent} sent, {received} back",
                sent = widgets::human_size(usize::try_from(e.sent).unwrap_or(usize::MAX)),
                received = widgets::human_size(usize::try_from(e.received).unwrap_or(usize::MAX))
            ));
            let outcome = history::outcome(&e.outcome);
            let about = lines.join("\n");
            setting(ui, t, i == 0, &format!("{when} · {purpose}"), Some(&about), |ui| {
                ui.label(RichText::new(outcome).color(if e.outcome == "failed" { t.danger } else { t.dim }));
            });
        });
    });
}

/// Bundles and the permissions the person approves before their tools become available.
pub(super) fn library(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    card(ui, t, tl!("Library"), None, |ui| {
        if ui.button(tl!("Import")).clicked() {
            acts.push(Action::ImportPlugin);
        }
        let rows = match s.plugin_library() {
            Ok(rows) => rows,
            Err(e) => {
                ui.colored_label(t.danger, e);
                return;
            }
        };
        if rows.is_empty() {
            ui.label(tl!("None yet"));
        }
        for row in rows {
            let Some(id) = row["id"].as_str() else { continue };
            let rev = row["revision"].as_u64().unwrap_or(1);
            let on = row["enabled"] == true;
            ui.push_id(id, |ui| {
                ui.separator();
                ui.label(row["name"].as_str().unwrap_or(id));
                ui.label(format!("{} · {}", row["author"].as_str().unwrap_or_default(), row["version"].as_str().unwrap_or_default()));
                if let Some(about) = row["about"].as_str().filter(|a| !a.is_empty()) {
                    ui.label(about);
                }
                if let Some(servers) = row["servers"].as_array() {
                    for server in servers {
                        if let Some(name) = server["name"].as_str() {
                            ui.label(name);
                        }
                        if let Some(command) = server["command"].as_str() {
                            ui.monospace(command);
                            ui.monospace(server["args"].to_string());
                        }
                        if let Some(url) = server["url"].as_str() {
                            ui.monospace(url);
                        }
                    }
                }
                if row["permissions"]["session_permissions"] == true {
                    ui.label(tl!("Uses the current account, model and script permissions"));
                } else {
                    for (label, key) in [(tl!("Accounts"), "accounts"), ("HTTPS", "https_hosts"), (tl!("Browser"), "browser_hosts")] {
                        let shown = row["permissions"][key]
                            .as_array()
                            .map(|a| a.iter().filter_map(serde_json::Value::as_str).collect::<Vec<_>>().join(", "))
                            .unwrap_or_default();
                        ui.label(format!("{} · {}", label, if shown.is_empty() { tl!("None").to_owned() } else { shown }));
                    }
                    ui.label(if row["permissions"]["propose_changes"] == true { tl!("May propose changes") } else { tl!("Read only") });
                }
                ui.horizontal(|ui| {
                    ui.label(if on { tl!("On") } else { tl!("Off") });
                    if ui.button(if on { tl!("Turn off") } else { tl!("Approve and turn on") }).clicked() {
                        acts.push(Action::Run("plugin.turn", json!({"id":id,"revision":rev,"on":!on})));
                    }
                    if ui.button(tl!("Export")).clicked() {
                        acts.push(Action::ExportPlugin(id.to_owned()));
                    }
                    if rev > 1 {
                        let key = ui.scope_id().with("restore-revision");
                        let mut wanted = ui.data(|d| d.get_temp::<u64>(key)).unwrap_or(rev - 1).clamp(1, rev - 1);
                        ui.add(egui::DragValue::new(&mut wanted).range(1..=rev - 1));
                        ui.data_mut(|d| d.insert_temp(key, wanted));
                        if ui.button(tl!("Restore revision")).clicked() {
                            acts.push(Action::Run("plugin.restore", json!({"id":id,"revision":rev,"from":wanted})));
                        }
                    }
                });
            });
        }
    });
}
