//! The deal form (Tasks › Deals): a deal of the business hub made, changed or closed by hand,
//! its title, organisation, the person it's with, stage, value, next step, and the tasks and
//! conversations it links to. Saved through `hub.save`, the changes MailCraft's AI and agents
//! make to deals; a change to a deal there is can be undone. Closing one is choosing Won or Lost:
//! no deal is deleted.

use mailcraft_engine::hub::{Deal, Link, LinkKind, Stage};
use mailcraft_engine::model::{MessageKey, SharedSummary};

use super::*;

/// The most people, tasks and messages a drop-down lists at once: typing finds the rest.
const LISTED: usize = 30;

/// A message the form offers to link to: its account, key, subject, sender and day, and the
/// addresses on it, to put the person's first.
#[derive(Clone, Debug, Default)]
pub struct Offered {
    pub account: String,
    pub item: String,
    pub subject: String,
    pub from: String,
    pub date: i64,
    addresses: Vec<String>,
}

/// A deal being made or changed.
#[derive(Clone, Debug, Default)]
pub struct DealForm {
    /// `None`: a new deal.
    pub uid: Option<String>,
    pub title: String,
    pub organisation: String,
    /// The person it's with: their account and uid.
    pub contact: Option<(String, String)>,
    pub stage: Stage,
    /// An amount and its currency's code, as typed.
    pub value: String,
    pub currency: String,
    /// The next step's day, `YYYY-MM-DD` (empty: none).
    pub next_step: String,
    /// Days are typed in this order (File › Options › Dates).
    pub dates: dates::DateOrder,
    /// What it links to, as the form has them: saved with it.
    pub links: Vec<Link>,
    /// The messages it may be linked to ([`DealForm::offer`]).
    pub offered: Vec<Offered>,
    /// What's typed to find a person, a task and a message in their drop-downs.
    pub person_typed: String,
    pub task_typed: String,
    pub message_typed: String,
    pub error: Option<String>,
}

/// A stage as the form and Deals say it.
pub fn stage_label(stage: Stage) -> &'static str {
    match stage {
        Stage::Lead => "Lead",
        Stage::Proposal => "Proposal",
        Stage::Won => "Won",
        Stage::Lost => "Lost",
    }
}

impl DealForm {
    /// A new deal, a lead.
    pub fn new(s: &Session) -> DealForm {
        DealForm { dates: s.clock.style.order, ..DealForm::default() }
    }

    /// Deal `uid` as the hub has it.
    pub fn open(s: &Session, uid: &str) -> Option<DealForm> {
        let d: &Deal = s.hub.deal(uid)?;
        Some(DealForm {
            uid: Some(d.uid.clone()),
            title: d.title.clone(),
            organisation: d.organisation.clone(),
            contact: d.contact.as_ref().map(|c| (c.account.clone(), c.uid.clone())),
            stage: d.stage,
            value: d.value.clone().unwrap_or_default(),
            currency: d.currency.clone().unwrap_or_default(),
            next_step: d.next_step.clone().unwrap_or_default(),
            dates: s.clock.style.order,
            links: d.links.clone(),
            ..DealForm::default()
        })
    }

    /// The messages it may be linked to: the newest of each Inbox and Sent Items.
    pub fn offer(&mut self, messages: Vec<SharedSummary>) {
        self.offered = messages
            .into_iter()
            .map(|m| {
                let addresses = std::iter::once(&m.from).chain(&m.to).chain(&m.cc).map(|a| a.email.trim().to_lowercase()).collect();
                let from = if m.from.name.trim().is_empty() { m.from.email.clone() } else { m.from.name.clone() };
                Offered { account: m.key.account.clone(), item: m.key.to_id(), subject: m.subject.clone(), from, date: m.date, addresses }
            })
            .collect();
    }

    /// What `hub.save` is given: every field as the form has it, and every link.
    pub(crate) fn params(&self) -> Value {
        let contact = self.contact.as_ref().map_or(Value::Null, |(account, uid)| json!({"account": account, "uid": uid}));
        let links: Vec<Value> = self
            .links
            .iter()
            .map(|l| {
                let kind = if l.kind == LinkKind::Task { "task" } else { "message" };
                json!({"kind": kind, "account": l.account, "item": l.item})
            })
            .collect();
        let value = self.value.trim();
        let mut p = json!({
            "title": self.title.trim(),
            "organisation": self.organisation.trim(),
            "contact": contact,
            "stage": self.stage.code(),
            "value": value,
            "currency": if value.is_empty() { "" } else { self.currency.trim() },
            "nextStep": self.next_step.trim(),
            "links": links,
        });
        if let Some(uid) = &self.uid {
            p["deal"] = json!(uid);
        }
        p
    }

    /// The person's addresses, to put their messages first.
    fn person_addresses(&self, s: &Session) -> Vec<String> {
        let Some((account, uid)) = &self.contact else { return Vec::new() };
        s.find_person_in(Some(account), uid).map(|p| p.card.emails.iter().map(|e| e.value.trim().to_lowercase()).collect()).unwrap_or_default()
    }
}

/// What a link is called in the form: a task's title, a message's subject; one no longer there
/// said so.
fn link_said(s: &Session, l: &Link) -> String {
    match l.kind {
        LinkKind::Task => match s.find_task_in(Some(&l.account), &l.item) {
            Some(task) => task.task.title.trim().to_string(),
            None => tl!("A task no longer there").to_string(),
        },
        LinkKind::Message => match MessageKey::from_id(&l.item).and_then(|k| s.known_summary(&k).map(|m| m.subject.trim().to_string())) {
            Some(subject) => subject,
            None if s.hub.gone(&l.item) => tl!("A conversation no longer there").to_string(),
            None => tl!("Conversation").to_string(),
        },
    }
}

/// A drop-down to pick one of `stages`.
fn stage_choice(ui: &mut Ui, stage: &mut Stage) {
    ui.allocate_ui_with_layout(vec2(CHOICE_W, FIELD_H), crate::bidi::row_from_start(egui::Align::Center), |ui| {
        let r = egui::ComboBox::from_id_salt("deal-stage")
            .width(CHOICE_W - 6.0)
            .selected_text(tl!(stage_label(*stage)))
            .show_choices(ui, |ui| {
                for o in Stage::ALL {
                    ui.selectable_value(stage, o, tl!(stage_label(o)));
                }
            })
            .response
            .accessible_name(tl!("Stage"));
        crate::drop_down::keys(ui, &r, stage, &Stage::ALL);
    });
}

/// The person it's with: their name, a drop-down of the contacts to pick another (what's typed
/// finds them), and No one.
fn person_row(ui: &mut Ui, s: &Session, t: &Tokens, f: &mut DealForm) {
    let name = f.contact.as_ref().map(|(account, uid)| {
        s.find_person_in(Some(account), uid).map_or_else(|| tl!("Someone no longer in your contacts").to_string(), |p| p.card.display())
    });
    form_row(ui, t, true, Some(Icon::Person), "Person", |ui| {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), FIELD_H), crate::bidi::row_from_start(egui::Align::Center), |ui| {
            let shown = name.clone().unwrap_or_else(|| tl!("No one").to_string());
            let r = widgets::dropdown_label(ui, &shown, t).on_hover_text(tl!("Choose the person"));
            crate::menus::drop_down(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.set_min_width(260.0);
                field(ui, &mut f.person_typed, tl!("Find a contact"), 240.0).accessible_name(tl!("Find a contact"));
                if ui.selectable_label(f.contact.is_none(), tl!("No one")).clicked() {
                    f.contact = None;
                }
                for p in s.people(f.person_typed.trim()).into_iter().take(LISTED) {
                    let on = f.contact.as_ref().is_some_and(|(a, u)| a == p.account && *u == p.card.uid);
                    if ui.selectable_label(on, p.card.display()).clicked() {
                        f.contact = Some((p.account.to_string(), p.card.uid.clone()));
                        if f.organisation.trim().is_empty() {
                            f.organisation = p.card.org.trim().to_string();
                        }
                    }
                }
            });
        });
    });
}

/// The links of `kind`, each with a button to take it off.
fn linked_rows(ui: &mut Ui, s: &Session, t: &Tokens, f: &mut DealForm, kind: LinkKind) {
    let mut off = None;
    for (at, l) in f.links.iter().enumerate().filter(|(_, l)| l.kind == kind) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(link_said(s, l)).color(t.text));
            if widgets::tiny_icon_button(ui, Icon::Close, "Take it off", t).clicked() {
                off = Some(at);
            }
        });
    }
    if let Some(at) = off {
        f.links.remove(at);
    }
}

/// Tasks: those it links to, and a drop-down of the tasks not done to link another.
fn tasks_row(ui: &mut Ui, s: &Session, t: &Tokens, f: &mut DealForm) {
    form_row(ui, t, true, Some(Icon::Task), "Tasks", |ui| {
        crate::bidi::vertical(ui, |ui| {
            linked_rows(ui, s, t, f, LinkKind::Task);
            let r = widgets::dropdown_label(ui, tl!("Link a task"), t);
            crate::menus::drop_down(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.set_min_width(300.0);
                field(ui, &mut f.task_typed, tl!("Find a task"), 280.0).accessible_name(tl!("Find a task"));
                let open = s.tasks(f.task_typed.trim()).into_iter().filter(|x| !x.task.is_done());
                let mut listed = 0;
                for x in open {
                    let link = Link::task(x.account, &x.task.uid);
                    if f.links.iter().any(|l| l.same(&link)) {
                        continue;
                    }
                    if listed == LISTED {
                        break;
                    }
                    listed += 1;
                    if ui.selectable_label(false, x.task.title.trim()).clicked() {
                        f.links.push(link);
                        ui.close();
                    }
                }
                if listed == 0 {
                    ui.label(RichText::new(tl!("No tasks to link")).color(t.dim));
                }
            });
        });
    });
}

/// Conversations: those it links to, and a drop-down of the newest messages to link another,
/// the person's first.
fn conversations_row(ui: &mut Ui, s: &Session, t: &Tokens, f: &mut DealForm) {
    let theirs = f.person_addresses(s);
    form_row(ui, t, true, Some(Icon::Read), "Conversations", |ui| {
        crate::bidi::vertical(ui, |ui| {
            linked_rows(ui, s, t, f, LinkKind::Message);
            let r = widgets::dropdown_label(ui, tl!("Link a conversation"), t);
            crate::menus::drop_down(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.set_min_width(360.0);
                field(ui, &mut f.message_typed, tl!("Find a message"), 340.0).accessible_name(tl!("Find a message"));
                let typed = f.message_typed.trim().to_lowercase();
                let mut found: Vec<&Offered> = f
                    .offered
                    .iter()
                    .filter(|m| typed.is_empty() || m.subject.to_lowercase().contains(&typed) || m.from.to_lowercase().contains(&typed))
                    .filter(|m| !f.links.iter().any(|l| l.kind == LinkKind::Message && l.item == m.item))
                    .collect();
                // The person's first, each newest first (a stable sort keeps the order given).
                found.sort_by_key(|m| !m.addresses.iter().any(|a| theirs.contains(a)));
                let mut picked = None;
                for m in found.into_iter().take(LISTED) {
                    let day = crate::i18n::date(&dates::day_short(s.clock.local(m.date).div_euclid(86_400), &s.clock));
                    if ui.selectable_label(false, format!("{} · {} · {day}", m.subject.trim(), m.from.trim())).clicked() {
                        picked = Some(m.clone());
                    }
                }
                if let Some(m) = picked {
                    f.links.push(Link { kind: LinkKind::Message, account: m.account, item: m.item, message_id: None });
                    ui.close();
                }
                if f.offered.is_empty() {
                    ui.label(RichText::new(tl!("No messages to link")).color(t.dim));
                }
            });
        });
    });
}

pub fn deal(ui: &mut Ui, f: &mut DealForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::dialogs::form_width(ui, crate::sizes::DIALOG_L));
    form_header(ui, t, Ok(Icon::Task), if f.uid.is_some() { "Deal" } else { "New deal" });
    title_field(ui, &mut f.title);
    form_row(ui, t, true, None, "Organisation", |ui| {
        field(ui, &mut f.organisation, "", f32::INFINITY).accessible_name(tl!("Organisation"));
    });
    person_row(ui, s, t, f);
    form_row(ui, t, true, None, "Stage", |ui| stage_choice(ui, &mut f.stage));
    form_row(ui, t, true, None, "Value", |ui| {
        field(ui, &mut f.value, tl!("None"), 140.0).accessible_name(tl!("Value"));
        ui.add_space(6.0);
        field(ui, &mut f.currency, "EUR", 64.0).accessible_name(tl!("Currency"));
    });
    form_row(ui, t, true, Some(Icon::Calendar), "Next step", |ui| {
        date_pick::date_field(ui, t, "deal-next-step", &mut f.next_step, f.dates, Some(tl!("None")));
    });
    tasks_row(ui, s, t, f);
    conversations_row(ui, s, t, f);
    if !f.stage.open() {
        ui.label(RichText::new(tl!("Won or lost, the deal is closed: it's kept, under Closed deals.")).color(t.faint).small());
    }
    if let Some(e) = &f.error {
        ui.add_space(6.0);
        crate::dialogs::field_error(ui, t, e);
    }
    footer_rule(ui, t);
    let ready = !f.title.trim().is_empty();
    let (mut saved, mut cancel) = (false, false);
    crate::dialogs::button_row(ui, |ui| {
        cancel = widgets::secondary(ui, "Cancel").clicked();
        saved = widgets::primary_button(ui, "Save", t, ready).clicked();
    });
    if saved {
        f.error = None;
        acts.push(Action::Submit("hub.save", f.params()));
    }
    !cancel
}
