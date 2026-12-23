//! An agent of MailCraft's AI, made or changed (issue #236, design 6.4): a form saved whole
//! through `agent.save`, since what's in it is one definition whose `rev` goes up once.
//!
//! Its fields, each under its label: the agent's name, what it's for, the instructions its
//! model is told in every conversation, the model it asks (a profile, or the chat model), its
//! tools (all, or only those that read), the accounts whose mail it may read, its triggers
//! (`agent/triggers.rs`) and what it's granted of what AI settings hold (`agent/grants.rs`).
//! A new agent starts with no account ticked and nothing granted.
//!
//! What's missing is said under its field once Save was tried. **Delete agent…** is at the
//! row's other end, red, and asks first ([`draw_delete`]): it can't be undone.

use std::collections::BTreeSet;

use crate::menus::Choices as _;
use mailcraft_engine::AgentProposal;
use mailcraft_engine::blueprints::{Agent, AgentTools, NAME_MOST, Only};
use mailcraft_engine::model::dates::cron::Cron;
use serde_json::Value;

use super::*;

mod grants;
mod triggers;

/// Which of a kind of thing an agent has: whatever the settings allow (those added later too),
/// or only those ticked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picked {
    pub all: bool,
    pub these: BTreeSet<String>,
}

impl Picked {
    fn of(only: &Only<String>) -> Picked {
        match only {
            Only::All => Picked { all: true, these: BTreeSet::new() },
            Only::These(names) => Picked { all: false, these: names.clone() },
        }
    }

    /// As `agent.save` takes it: `"all"`, or the names ticked that are still among `known`.
    fn param<'a>(&self, known: impl IntoIterator<Item = &'a str>) -> Value {
        if self.all {
            return json!("all");
        }
        json!(known.into_iter().filter(|k| self.these.contains(*k)).collect::<Vec<_>>())
    }

    fn has(&self, name: &str) -> bool {
        self.all || self.these.contains(name)
    }

    /// `name` ticked or not. Whatever the settings allow becomes those there are now, `known`.
    fn set<'a>(&mut self, name: &str, on: bool, known: impl IntoIterator<Item = &'a str>) {
        if std::mem::take(&mut self.all) {
            self.these = known.into_iter().map(str::to_string).collect();
        }
        if on {
            self.these.insert(name.to_string());
        } else {
            self.these.remove(name);
        }
    }
}

/// What the dialog holds while it's open.
#[derive(Clone, Debug, Default)]
pub struct AgentForm {
    /// The agent changed, by id; none: a new one.
    pub id: Option<String>,
    pub name: String,
    pub about: String,
    pub instructions: String,
    /// The model it asks, by id; none: the chat model.
    pub profile: Option<String>,
    /// Only the tools that read.
    pub reads: bool,
    pub accounts: Picked,
    pub folders: Picked,
    pub secrets: Picked,
    pub mcp: Picked,
    pub web: bool,
    /// The card it was opened from, where MailCraft's AI proposed it (its Review first): the
    /// chat and the call. Saved, that card is settled as done.
    pub proposal: Option<(String, String)>,
    /// The schedule proposed with it (the job, and cron's five fields): kept as its trigger
    /// when it's saved.
    pub schedule: Option<(String, String)>,
    /// Save was tried: what's missing is said under its field.
    pub tried: bool,
    pub error: Option<String>,
}

/// A schedule proposed for an agent, in plain words with the job done on it; none where it
/// doesn't read as one.
pub(crate) fn proposed_runs_said(s: &Session, job: &str, cron: &str) -> Option<String> {
    let schedule = Cron::parse(cron).ok()?;
    Some(tf!("Runs: {when}, to do “{job}”", when = crate::i18n::phrase(&schedule.reading(s.clock.style)), job = job))
}

impl AgentForm {
    /// A new agent: no account ticked, nothing granted.
    pub fn new(_s: &Session) -> AgentForm {
        AgentForm::default()
    }

    /// A new agent filled in with what MailCraft's AI proposed on the card of chat `chat`'s
    /// call `call`: for the person to change, and to grant what they choose, before saving.
    pub fn proposed(p: &AgentProposal, chat: &str, call: &str) -> AgentForm {
        AgentForm {
            name: p.name.clone(),
            about: p.about.clone(),
            instructions: p.instructions.clone(),
            accounts: Picked { all: false, these: p.accounts.iter().cloned().collect() },
            proposal: Some((chat.to_string(), call.to_string())),
            schedule: p.schedule.clone(),
            ..AgentForm::default()
        }
    }

    /// An agent kept, to change.
    pub fn of(_s: &Session, a: &Agent) -> AgentForm {
        AgentForm {
            id: Some(a.id.clone()),
            name: a.name.clone(),
            about: a.about.clone(),
            instructions: a.instructions.clone(),
            profile: a.profile.clone(),
            reads: a.tools == AgentTools::Reads,
            accounts: Picked::of(&a.accounts),
            folders: Picked::of(&a.grants.folders),
            secrets: Picked::of(&a.grants.secrets),
            mcp: Picked::of(&a.grants.mcp),
            web: a.grants.web,
            ..AgentForm::default()
        }
    }

    /// What's wrong with its name, said under it: none given, or the engine's own refusal of it.
    fn name_error(&self) -> Option<String> {
        if self.tried && self.name.trim().is_empty() {
            return Some(tl!("Give the agent a name").to_string());
        }
        self.error.clone().filter(|e| e.contains("agent named") || e.contains("agent's name"))
    }

    /// What's wrong with its accounts, said under them: none ticked.
    fn accounts_error(&self, s: &Session) -> Option<&'static str> {
        let none = !self.accounts.all && !s.accounts.iter().any(|a| self.accounts.these.contains(&a.config.id));
        (self.tried && none).then(|| tl!("Choose at least one account"))
    }

    fn ready(&self, s: &Session) -> bool {
        let reads = self.accounts.all || s.accounts.iter().any(|a| self.accounts.these.contains(&a.config.id));
        !self.name.trim().is_empty() && reads
    }

    /// `agent.save`'s params.
    pub(crate) fn params(&self, s: &Session) -> Value {
        let ai = &s.prefs.ai;
        let mut p = json!({
            "name": self.name.trim(),
            "about": self.about.trim(),
            "instructions": self.instructions,
            "profile": self.profile,
            "tools": if self.reads { "reads" } else { "all" },
            "accounts": self.accounts.param(s.accounts.iter().map(|a| a.config.id.as_str())),
            "grants": {
                "folders": self.folders.param(ai.save_folders.iter().map(|f| f.id.as_str())),
                "secrets": self.secrets.param(ai.secrets.iter().map(|k| k.name.as_str())),
                "mcp": self.mcp.param(ai.mcp.iter().map(|m| m.name.as_str())),
                "web": self.web,
            },
        });
        if let Some(id) = &self.id {
            p["id"] = json!(id);
        }
        if let Some((chat, call)) = &self.proposal {
            p["proposal"] = json!({"chat": chat, "call": call});
        }
        p
    }
}

/// A group's heading inside the form: Semibold body, as a card's.
fn group(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.add_space(crate::sizes::GAP_L);
    let said = ui.label(RichText::new(tl!(text)).font(crate::theme::semibold(crate::sizes::BODY)).color(t.text));
    ui.ctx().accesskit_node_builder(said.id, |node| node.set_role(egui::accesskit::Role::Heading));
    ui.add_space(crate::sizes::GAP_S);
}

/// A quiet line under a field or a group, wrapped.
fn note(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(t.dim).small()).wrap());
}

/// Ticks for each of `known` (its name in a grant, and as shown), in `picked`: one tick for
/// whatever the settings allow while that's what it has, which unticked shows each.
fn ticks(ui: &mut Ui, picked: &mut Picked, known: &[(String, String)], all: &str) {
    if picked.all {
        let mut on = true;
        if widgets::checkbox_wrapped(ui, &mut on, all).changed() && !on {
            picked.set("", false, known.iter().map(|(name, _)| name.as_str()));
        }
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(crate::sizes::GAP_M, crate::sizes::GAP_S);
        for (name, shown) in known {
            let mut on = picked.has(name);
            if widgets::checkbox_wrapped(ui, &mut on, shown).changed() {
                picked.set(name, on, known.iter().map(|(name, _)| name.as_str()));
            }
        }
    });
}

pub(crate) fn draw(ui: &mut Ui, f: &mut AgentForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_L);
    title(ui, t, if f.id.is_some() { "Edit agent" } else { "New agent" });
    let w = ui.available_width();
    label_over(ui, t, "Name");
    let edit = ui.add(crate::widgets::line_edit(&mut f.name).char_limit(NAME_MOST).desired_width(w));
    ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(tl!("Name")));
    if let Some(e) = f.name_error() {
        field_error(ui, t, &e);
    }
    ui.add_space(crate::sizes::GAP_M);
    label_over(ui, t, "What it's for");
    let edit = ui.add(crate::widgets::line_edit(&mut f.about).char_limit(300).desired_width(w));
    ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(tl!("What it's for")));
    ui.add_space(crate::sizes::GAP_M);
    label_over(ui, t, "Instructions");
    let edit = ui.add(crate::widgets::text_area(&mut f.instructions).desired_rows(6).desired_width(w));
    ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(tl!("Instructions")));
    note(ui, t, tl!("Told to its model in every conversation, after your standing instructions. A conversation picks up a change at its next reply"));
    ui.add_space(crate::sizes::GAP_M);
    label_over(ui, t, "Model");
    model(ui, f, s);
    ui.add_space(crate::sizes::GAP_M);
    label_over(ui, t, "Tools");
    let options = [tl!("All tools"), tl!("Read only")];
    if let Some(i) = widgets::segmented(ui, t, "agent-tools", &options, usize::from(f.reads)) {
        f.reads = i == 1;
    }
    note(ui, t, if f.reads { tl!("It finds and reads: it proposes no change") } else { tl!("The changes it proposes wait for your approval") });
    ui.add_space(crate::sizes::GAP_M);
    label_over(ui, t, "Mail it may read");
    let accounts: Vec<(String, String)> =
        s.accounts.iter().map(|a| (a.config.id.clone(), crate::panes::assistant::agent_account_said(s, &a.config.id))).collect();
    ticks(ui, &mut f.accounts, &accounts, tl!("Every account, also those added later"));
    if let Some(e) = f.accounts_error(s) {
        field_error(ui, t, e);
    }
    group(ui, t, "Triggers");
    triggers::draw(ui, f, s, t, acts);
    group(ui, t, "Grants");
    grants::draw(ui, f, s, t);
    if let Some(e) = f.error.as_ref().filter(|_| f.name_error().is_none()) {
        ui.add_space(crate::sizes::GAP_S);
        field_error(ui, t, e);
    }
    buttons_of(ui, f, s, t, acts)
}

/// The form's buttons: Save and Cancel in the system's order, Delete agent at the row's other
/// end for one that's kept. Whether the dialog stays open.
fn buttons_of(ui: &mut Ui, f: &mut AgentForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let (mut save, mut cancel, mut delete) = (false, false, false);
    let kept = f.id.is_some();
    button_row_from(
        ui,
        |ui| delete = kept && widgets::dialog_button(ui, widgets::ButtonKind::Danger, "Delete agent…", t, true).clicked(),
        |ui| {
            cancel = widgets::secondary_button(ui, "Cancel", t, true).clicked();
            save = widgets::dialog_button(ui, widgets::ButtonKind::Primary, "Save", t, true).clicked();
        },
    );
    // Enter saves while nothing in the form has the keys.
    save |= ui.input(|i| i.key_pressed(egui::Key::Enter)) && ui.memory(|m| m.focused().is_none());
    if delete && let Some(id) = &f.id {
        acts.push(Action::Dialog(Dialog::DeleteAgent { id: id.clone(), name: f.name.trim().to_string() }));
        return true;
    }
    if save {
        f.tried = true;
        f.error = None;
        if f.ready(s) {
            acts.push(Action::Submit("agent.save", f.params(s)));
        }
    }
    !cancel
}

/// The model it asks: the chat model, or one set up.
fn model(ui: &mut Ui, f: &mut AgentForm, s: &Session) {
    let default = tl!("The chat model");
    let shown = f.profile.as_deref().and_then(|id| s.prefs.ai.profile(id)).map_or(default, |p| p.name.as_str());
    let picked = egui::ComboBox::from_id_salt("agent-model").width(240.0).selected_text(shown).show_choices(ui, |ui| {
        if ui.selectable_label(f.profile.is_none(), default).clicked() {
            f.profile = None;
        }
        for p in &s.prefs.ai.profiles {
            if ui.selectable_label(f.profile.as_deref() == Some(p.id.as_str()), p.name.as_str()).clicked() {
                f.profile = Some(p.id.clone());
            }
        }
    });
    widgets::named(ui, &picked.response, tl!("Model"), true, None);
}

/// Asked before agent `id` (called `name`) is deleted: its triggers and rules go with it, and
/// that can't be undone.
pub(crate) fn draw_delete(ui: &mut Ui, id: &str, name: &str, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_S);
    title_as_is(ui, t, &tf!("Delete the agent {name}?", name = name));
    let said = tl!("Its triggers and what it's always allowed go with it. Its conversations are kept, as the Assistant's. This can't be undone.");
    ui.add(egui::Label::new(RichText::new(said).color(t.dim)).wrap());
    let (ok, cancel) = danger_buttons(ui, t, "Delete agent", true);
    if ok {
        acts.push(Action::Run("agent.delete", json!({"id": id})));
        return false;
    }
    !cancel
}
