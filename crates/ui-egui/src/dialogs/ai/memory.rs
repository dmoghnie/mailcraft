//! AI settings › Memory: a memory added or changed by the person (its text, what kind it is, what
//! it's about and whether every chat is told it; the accounts whose mail it came from shown,
//! never changed), and the question before all memory is deleted, which can't be undone.

use crate::menus::Choices as _;
use mailcraft_engine::memory::{Fact, Kind, Scope, TEXT_MOST};
use serde_json::Value;

use super::*;

/// What a memory is about, as the form picks it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum About {
    #[default]
    Everything,
    Account,
    Person,
    Project,
    /// A deal: kept as it was, never picked (a deal is linked from its own form).
    Deal,
}

/// A memory to add (no id) or change.
#[derive(Clone, Debug, Default)]
pub struct MemoryForm {
    pub id: Option<String>,
    pub text: String,
    pub kind: Kind,
    pub about: About,
    /// What it's about, for each kind of it: an account's id, a person's address, a project's
    /// name, a deal's uid.
    pub account: String,
    pub address: String,
    pub project: String,
    pub deal: String,
    /// Told to every chat.
    pub pinned: bool,
    /// The accounts whose mail it came from: shown, never changed here.
    pub sources: Vec<String>,
    pub error: Option<String>,
}

impl MemoryForm {
    /// The form for `fact`, as it is.
    pub fn of(fact: &Fact) -> MemoryForm {
        let mut f = MemoryForm {
            id: Some(fact.id.clone()),
            text: fact.text.clone(),
            kind: fact.kind,
            pinned: fact.pinned,
            sources: fact.sources.clone(),
            ..MemoryForm::default()
        };
        match &fact.scope {
            Scope::Global => {}
            Scope::Account { id } => (f.about, f.account) = (About::Account, id.clone()),
            Scope::Contact { address } => (f.about, f.address) = (About::Person, address.clone()),
            Scope::Project { label } => (f.about, f.project) = (About::Project, label.clone()),
            Scope::Deal { uid } => (f.about, f.deal) = (About::Deal, uid.clone()),
        }
        f
    }

    /// What it's about, as the command takes it.
    fn scope(&self) -> Value {
        match self.about {
            About::Everything => json!({"on": "global"}),
            About::Account => json!({"on": "account", "id": self.account}),
            About::Person => json!({"on": "contact", "address": self.address.trim()}),
            About::Project => json!({"on": "project", "label": self.project.trim()}),
            About::Deal => json!({"on": "deal", "uid": self.deal}),
        }
    }

    fn ready(&self) -> bool {
        let about = match self.about {
            About::Everything => true,
            About::Account => !self.account.is_empty(),
            About::Person => self.address.contains('@'),
            About::Project => !self.project.trim().is_empty(),
            About::Deal => !self.deal.is_empty(),
        };
        !self.text.trim().is_empty() && about
    }

    fn params(&self) -> Value {
        let mut p = json!({"text": self.text.trim(), "kind": self.kind.name(), "scope": self.scope(), "pinned": self.pinned});
        if let Some(id) = &self.id {
            p["id"] = json!(id);
        }
        p
    }
}

/// What kind of memory `kind` is, in the window's language.
pub(crate) fn kind_said(kind: Kind) -> &'static str {
    match kind {
        Kind::Business => tl!("Business"),
        Kind::Person => tl!("Person"),
        Kind::Preference => tl!("Preference"),
        Kind::Commitment => tl!("Commitment"),
    }
}

/// An account as a person knows it: its address, else its name, else its id.
pub(crate) fn account_said(s: &Session, id: &str) -> String {
    s.account(id).map_or_else(|| id.to_string(), |a| if a.config.email.is_empty() { a.config.name.clone() } else { a.config.email.clone() })
}

pub(crate) fn draw(ui: &mut Ui, f: &mut MemoryForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_M);
    title(ui, t, if f.id.is_some() { "Change a memory" } else { "Add a memory" });
    let w = ui.available_width();
    label_over(ui, t, "Text");
    ui.add(crate::widgets::text_area(&mut f.text).desired_rows(4).desired_width(w).char_limit(TEXT_MOST));
    ui.add_space(crate::sizes::GAP_M);
    label_over(ui, t, "Kind");
    let kinds = Kind::ALL;
    let picked = egui::ComboBox::from_id_salt("memory-kind").width(w).selected_text(kind_said(f.kind)).show_choices(ui, |ui| {
        for k in kinds {
            ui.selectable_value(&mut f.kind, k, kind_said(k));
        }
    });
    widgets::named(ui, &picked.response, tl!("Kind"), true, None);
    crate::drop_down::keys(ui, &picked.response, &mut f.kind, &kinds);
    ui.add_space(crate::sizes::GAP_M);
    about(ui, f, s, t, w);
    ui.add_space(crate::sizes::GAP_M);
    ui.checkbox(&mut f.pinned, tl!("Pinned: told to every chat"));
    ui.add_space(crate::sizes::GAP_S);
    let from = if f.sources.is_empty() {
        tl!("Your own words: from no account's mail").to_string()
    } else {
        let names: Vec<String> = f.sources.iter().map(|a| account_said(s, a)).collect();
        tf!("From the mail of {accounts}: a model is told it only where that mail may go", accounts = names.join(", "))
    };
    ui.add(egui::Label::new(RichText::new(from).color(t.dim).small()).wrap());
    if let Some(e) = &f.error {
        ui.add_space(crate::sizes::GAP_S);
        field_error(ui, t, e);
    }
    let ready = f.ready();
    let (ok, cancel) = buttons(ui, t, "Save", ready);
    if ok && ready {
        f.error = None;
        let id = if f.id.is_some() { "memory.update" } else { "memory.add" };
        acts.push(Action::Submit(id, f.params()));
    }
    !cancel
}

/// What it's about: everything, an account, a person or a project (a deal, kept as it was), and
/// which one.
fn about(ui: &mut Ui, f: &mut MemoryForm, s: &Session, t: &Tokens, w: f32) {
    label_over(ui, t, "What it's about");
    let mut choices = vec![(About::Everything, tl!("Everything")), (About::Account, tl!("An account")), (About::Person, tl!("A person"))];
    choices.push((About::Project, tl!("A project")));
    if f.about == About::Deal {
        choices.push((About::Deal, tl!("A deal")));
    }
    let shown = choices.iter().find(|(a, _)| *a == f.about).map_or("", |(_, l)| *l);
    let picked = egui::ComboBox::from_id_salt("memory-about").width(w).selected_text(shown).show_choices(ui, |ui| {
        for (a, label) in &choices {
            ui.selectable_value(&mut f.about, *a, *label);
        }
    });
    widgets::named(ui, &picked.response, tl!("What it's about"), true, None);
    let keys: Vec<About> = choices.iter().map(|(a, _)| *a).collect();
    crate::drop_down::keys(ui, &picked.response, &mut f.about, &keys);
    ui.add_space(crate::sizes::GAP_S);
    match f.about {
        About::Everything | About::Deal => {}
        About::Account => {
            if f.account.is_empty()
                && let Some(first) = s.accounts.first()
            {
                f.account = first.config.id.clone();
            }
            let shown = account_said(s, &f.account);
            let picked = egui::ComboBox::from_id_salt("memory-account").width(w).selected_text(shown).show_choices(ui, |ui| {
                for a in &s.accounts {
                    let id = &a.config.id;
                    if ui.selectable_label(f.account == *id, account_said(s, id)).clicked() {
                        f.account = id.clone();
                    }
                }
            });
            widgets::named(ui, &picked.response, tl!("An account"), true, None);
        }
        About::Person => {
            let r = ui.add(crate::widgets::line_edit(&mut f.address).hint_text("name@studio.example").desired_width(w).char_limit(320));
            ui.ctx().accesskit_node_builder(r.id, |node| node.set_label(tl!("Their address")));
        }
        About::Project => {
            let r = ui.add(crate::widgets::line_edit(&mut f.project).desired_width(w).char_limit(60));
            ui.ctx().accesskit_node_builder(r.id, |node| node.set_label(tl!("The project's name")));
        }
    }
}

/// Asked before all memory is deleted, which can't be undone.
pub(crate) fn draw_clear(ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_S);
    title(ui, t, "Delete all memory?");
    let said = tl!("Everything MailCraft's AI remembers is deleted, your writing style and the record of its changes too. This can't be undone.");
    ui.add(egui::Label::new(RichText::new(said).color(t.dim)).wrap());
    let (ok, cancel) = danger_buttons(ui, t, "Delete all", true);
    if ok {
        acts.push(Action::Run("memory.clear", json!({})));
        return false;
    }
    !cancel
}
