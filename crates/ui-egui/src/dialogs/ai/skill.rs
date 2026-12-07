//! AI settings: a skill MailCraft's AI keeps, added or changed: its name and what it
//! does, the instructions its model is told, which tools it may use, and the model it asks.
//! MailCraft's own are kept in English (the person may change them) and shown in the window's
//! language.

use crate::menus::Choices as _;
use mailcraft_engine::{Skill, SkillTools};
use serde_json::Value;

use super::*;

#[derive(Clone, Debug, Default)]
pub struct SkillForm {
    /// The name it had; none for a new one.
    pub was: Option<String>,
    pub name: String,
    pub about: String,
    pub instructions: String,
    /// Only the tools that read.
    pub reads: bool,
    /// The model it asks, by id; none: the one chat work goes to.
    pub profile: Option<String>,
    /// Kept turned off.
    pub off: bool,
    pub error: Option<String>,
}

impl SkillForm {
    pub fn of(k: &Skill) -> SkillForm {
        SkillForm {
            was: Some(k.name.clone()),
            name: k.name.clone(),
            about: k.about.clone(),
            instructions: k.instructions.clone(),
            reads: k.tools == SkillTools::Reads,
            profile: k.profile.clone(),
            off: k.off,
            error: None,
        }
    }

    fn ready(&self) -> bool {
        !self.name.trim().is_empty() && !self.instructions.trim().is_empty()
    }

    fn params(&self) -> Value {
        let tools = if self.reads { "reads" } else { "all" };
        let mut p = json!({
            "name": self.name.trim(),
            "about": self.about.trim(),
            "instructions": self.instructions,
            "tools": tools,
            "profile": self.profile,
            "off": self.off,
        });
        if let Some(was) = &self.was {
            p["was"] = json!(was);
        }
        p
    }
}

/// A skill's name or what it does, as the window shows it: MailCraft's own in the window's
/// language, the person's as they wrote it.
pub(crate) fn skill_said(english: &str) -> &str {
    match english {
        "Catch up" => tl!("Catch up"),
        "What came in since you last looked: who wrote, what they want, and what waits on you" => {
            tl!("What came in since you last looked: who wrote, what they want, and what waits on you")
        }
        "Tidy my Inbox" => tl!("Tidy my Inbox"),
        "Newsletters, notifications and old mail moved or archived, each change for you to approve" => {
            tl!("Newsletters, notifications and old mail moved or archived, each change for you to approve")
        }
        "Answer what waits on me" => tl!("Answer what waits on me"),
        "Replies written for the mail that waits on you, opened for you to send" => {
            tl!("Replies written for the mail that waits on you, opened for you to send")
        }
        other => other,
    }
}

pub(crate) fn draw(ui: &mut Ui, f: &mut SkillForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(600.0);
    title(ui, t, if f.was.is_some() { "Change a skill" } else { "Add a skill" });
    let w = ui.available_width();
    let field = |ui: &mut Ui, label: &str| {
        ui.add_space(6.0);
        ui.label(RichText::new(label).color(t.text));
    };
    let note = |ui: &mut Ui, text: &str| {
        ui.add(egui::Label::new(RichText::new(text).color(t.faint).small()).wrap());
    };
    field(ui, tl!("Name"));
    ui.add(crate::widgets::line_edit(&mut f.name).desired_width(w));
    field(ui, tl!("What it does"));
    ui.add(crate::widgets::line_edit(&mut f.about).desired_width(w));
    note(ui, tl!("Shown with its name as a chat begins"));
    field(ui, tl!("Instructions"));
    egui::ScrollArea::vertical().id_salt("skill-instructions").max_height(240.0).show(ui, |ui| {
        ui.add(crate::widgets::text_area(&mut f.instructions).desired_rows(10).desired_width(w));
    });
    note(ui, tl!("What MailCraft's AI is to do, told it as the chat begins. It answers in your language"));
    field(ui, tl!("What it may use"));
    ui.radio_value(&mut f.reads, false, tl!("Every tool: the changes it proposes wait for your approval"));
    ui.radio_value(&mut f.reads, true, tl!("Only the tools that read: it changes nothing"));
    field(ui, tl!("Model"));
    model(ui, f, s);
    let mut on = !f.off;
    ui.add_space(6.0);
    ui.checkbox(&mut on, tl!("On: offered as a chat begins"));
    f.off = !on;
    if let Some(e) = &f.error {
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger)).wrap());
    }
    let ready = f.ready();
    let (ok, cancel) = buttons(ui, t, "Save", ready);
    if ok && ready {
        f.error = None;
        acts.push(Action::Submit("skill.save", f.params()));
    }
    !cancel
}

/// The model it asks: the one chat work goes to, or one set up.
fn model(ui: &mut Ui, f: &mut SkillForm, s: &Session) {
    let default = tl!("Default model");
    let shown = f.profile.as_deref().and_then(|id| s.prefs.ai.profile(id)).map_or(default, |p| p.name.as_str());
    let picked = egui::ComboBox::from_id_salt("skill-model").width(240.0).selected_text(shown).show_choices(ui, |ui| {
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
