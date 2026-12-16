//! A contact group picked in People (gap 25): its name and how many are in it, its members with
//! Remove beside each, a box to add people from the address book or addresses typed, Email to
//! write to it, and Rename and Delete (with Undo). Its changes are the engine's commands.

use std::sync::Arc;

use egui::{Margin, RichText, Sense, Ui, vec2};
use mailcraft_engine::{ContactGroupMember, Session};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::theme;
use crate::{Action, Dialog, UiState, widgets};

/// People suggested under the box as a name is typed, at most.
const SUGGESTED: usize = 5;
/// A member's row, and its Remove button (a pane's control).
const ROW_H: f32 = 40.0;
const REMOVE_W: f32 = crate::sizes::PANE_CONTROL_H;

/// The group's members, worked out once for each change to the address books (each member is
/// looked for among every card).
fn members(ui: &Ui, s: &Session, uid: &str) -> Arc<Vec<ContactGroupMember>> {
    let id = egui::Id::unique(("contact-group-members", uid, s.pim_revision));
    if let Some(m) = ui.ctx().data(|d| d.get_temp::<Arc<Vec<ContactGroupMember>>>(id)) {
        return m;
    }
    let m = Arc::new(s.contact_group_members(uid).unwrap_or_default());
    ui.ctx().data_mut(|d| d.insert_temp(id, m.clone()));
    m
}

/// What a group's Email button does: a new message to the group, which goes to its people.
fn write_to_group(name: &str, uid: &str) -> [Action; 3] {
    let to = format!("{}; ", mailcraft_engine::model::addr::groups::group_entry(name, uid));
    [Action::Run("mail.new", json!({})), Action::Run("compose.update", json!({ "to": to })), Action::Run("view.module", json!({"name": "mail"}))]
}

/// The contact group `p` in the main pane.
pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>, p: &mailcraft_engine::Person<'_>) {
    let t = st.tokens;
    let c = p.card;
    let name = c.display();
    let read_only = s.person_read_only(&c.uid);
    let list = members(ui, s, &c.uid);
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        egui::Frame::new().inner_margin(Margin { left: 28, right: 28, top: 24, bottom: 24 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 34.0, theme::avatar_color(&name, t.dark));
                icons::paint(ui.painter(), egui::Rect::from_center_size(r.center(), vec2(32.0, 32.0)), Icon::People, t.on_accent);
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&name).font(theme::semibold(crate::sizes::TITLE)).color(t.text));
                    let n = list.len();
                    let count = if n == 1 {
                        tl!("1 member").to_string()
                    } else {
                        tf!("{n} members", n = crate::i18n::number(u64::try_from(n).unwrap_or(u64::MAX)))
                    };
                    ui.label(RichText::new(format!("{} · {count}", tl!("Contact group"))).color(t.dim));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if !list.is_empty() && widgets::pill_button(ui, Icon::NewMail, "Email", &t).clicked() {
                            acts.extend(write_to_group(&name, &c.uid));
                        }
                        if read_only {
                            ui.label(RichText::new(tl!("In a shared address book: read-only")).color(t.faint).small());
                        } else {
                            if widgets::pill_button(ui, Icon::Edit, "Rename", &t).clicked() {
                                acts.push(Action::Dialog(Dialog::rename_contact_group(c)));
                            }
                            // Undo puts it back: nothing to ask.
                            if widgets::pill_button(ui, Icon::Delete, "Delete", &t).clicked() {
                                acts.push(Action::Run("contactGroup.delete", json!({"uid": c.uid})));
                            }
                        }
                    });
                });
            });
            ui.add_space(18.0);
            if !read_only {
                add_box(s, st, ui, acts, p);
                ui.add_space(12.0);
            }
            ui.label(RichText::new(tl!("Members")).font(theme::semibold(crate::sizes::BODY)).color(t.dim));
            if list.is_empty() {
                ui.label(RichText::new(tl!("No one is in this group yet.")).color(t.faint));
            }
            for m in list.iter() {
                member_row(st, ui, acts, &c.uid, m, read_only);
            }
            let rest = rest_of_note(c, &list);
            if !rest.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new(tl!("Notes")).font(theme::semibold(crate::sizes::BODY)).color(t.dim));
                ui.label(RichText::new(rest).color(t.text));
            }
            ui.add_space(14.0);
            if let Some(a) = s.account(p.account) {
                ui.label(RichText::new(tf!("In the address book of {account}", account = s.account_heading(&a.config.id))).color(t.faint).small());
            }
        });
    });
}

/// The group's note without the list of its members an import put at its start.
fn rest_of_note(c: &mailcraft_engine::model::vcard::Card, list: &[ContactGroupMember]) -> String {
    let addresses: Vec<String> = list.iter().filter(|m| m.contact.is_empty()).map(|m| m.email.clone()).collect();
    match mailcraft_engine::model::vcard::listed_names(&c.note, &addresses) {
        Some((_, rest)) => rest,
        None => c.note.trim().to_string(),
    }
}

/// A member: their name and address, a group's or a person's icon, and Remove.
fn member_row(st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>, group: &str, m: &ContactGroupMember, read_only: bool) {
    let t = st.tokens;
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(560.0), ROW_H), Sense::hover());
    let mirror = crate::bidi::Mirror::new(r);
    if resp.hovered() {
        ui.painter().rect_filled(r, f32::from(crate::sizes::CONTROL_RADIUS), t.hover_row);
    }
    let icon = egui::Rect::from_center_size(mirror.pos(r.left_center() + vec2(14.0, 0.0)), vec2(16.0, 16.0));
    icons::paint(ui.painter(), icon, if m.group { Icon::People } else { Icon::Person }, t.text);
    let name = match (m.missing, m.name.trim().is_empty()) {
        (true, _) => tl!("No longer in the address book").to_string(),
        (false, true) => m.email.clone(),
        (false, false) => m.name.clone(),
    };
    let sub = if m.name.trim().is_empty() || m.missing { String::new() } else { m.email.clone() };
    let remove_w = if read_only { 0.0 } else { REMOVE_W + 8.0 };
    let room = (r.width() - 40.0 - remove_w).max(1.0);
    let line = widgets::one_line(ui, &name, theme::regular(crate::sizes::BODY), if m.missing { t.dim } else { t.text }, room);
    let y = if sub.is_empty() { r.center().y - line.size().y / 2.0 } else { r.top() + 3.0 };
    let at = egui::pos2(mirror.start(r.left() + 32.0, line.size().x), y);
    ui.painter().galley(at, line, t.text);
    if !sub.is_empty() {
        let line = widgets::one_line(ui, &sub, theme::regular(crate::sizes::CAPTION), t.dim, room);
        let at = egui::pos2(mirror.start(r.left() + 32.0, line.size().x), r.bottom() - 3.0 - line.size().y);
        ui.painter().galley(at, line, t.dim);
    }
    if read_only {
        return;
    }
    // Remove: a cross at the row's end, said in full to a screen reader and as its tooltip.
    let button = mirror.rect(egui::Rect::from_min_size(egui::pos2(r.right() - REMOVE_W, r.center().y - REMOVE_W / 2.0), vec2(REMOVE_W, REMOVE_W)));
    let said = tf!("Remove {name} from the group", name = name);
    let remove = ui.interact(button, ui.scope_id().with(("remove-member", &m.contact, &m.email)), Sense::click());
    remove.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &said));
    if remove.hovered() {
        ui.painter().rect_filled(button, f32::from(crate::sizes::CONTROL_RADIUS), t.hover);
    }
    icons::paint(ui.painter(), egui::Rect::from_center_size(button.center(), vec2(14.0, 14.0)), Icon::Close, t.text);
    if remove.on_hover_text(said).clicked() {
        let p = if m.contact.is_empty() { json!({"uid": group, "addresses": [m.email]}) } else { json!({"uid": group, "contacts": [m.contact]}) };
        acts.push(Action::Run("contactGroup.remove", p));
    }
}

/// The box to add members: a name typed suggests people of the address book (a click adds
/// one); Add puts in what's typed, addresses as in a message's To.
fn add_box(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>, p: &mailcraft_engine::Person<'_>) {
    let t = st.tokens;
    let uid = p.card.uid.clone();
    if st.group_adding.0 != uid {
        st.group_adding = (uid.clone(), String::new());
    }
    crate::dialogs::label_over(ui, &t, "Add members");
    let mut add = false;
    ui.horizontal(|ui| {
        let r = ui.add(widgets::line_edit(&mut st.group_adding.1).desired_width(360.0).hint_text(tl!("A name or an email address")));
        add = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        add |= widgets::pill_button(ui, Icon::Plus, "Add", &t).clicked();
    });
    let typed = st.group_adding.1.trim().to_string();
    if add && !typed.is_empty() {
        // The box empties once it's added (`MailApp::ran`): what can't be stays to be put right.
        acts.push(Action::Run("contactGroup.add", json!({"uid": uid, "addresses": typed})));
        return;
    }
    // People of the group's account whose name or address has what's typed, not in it yet.
    if typed.chars().count() < 2 || typed.contains('@') {
        return;
    }
    let present: Vec<String> = members(ui, s, &uid).iter().filter(|m| !m.contact.is_empty()).map(|m| m.contact.clone()).collect();
    let found: Vec<(String, String, String)> = s
        .people(&typed)
        .into_iter()
        .filter(|x| x.account == p.account && x.card.uid != uid && !present.contains(&x.card.uid))
        .take(SUGGESTED)
        .map(|x| (x.card.uid.clone(), x.card.display(), x.card.emails.first().map(|e| e.value.clone()).unwrap_or_default()))
        .collect();
    for (contact, name, email) in found {
        let label = if email.is_empty() { name } else { format!("{name} <{email}>") };
        // Said in full to a screen reader, as its tooltip says it.
        let said = tf!("Add {name} to the group", name = label);
        let row = ui.add(egui::Label::new(RichText::new(&label).color(t.accent)).sense(Sense::click()));
        row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &said));
        if row.on_hover_text(said).clicked() {
            acts.push(Action::Run("contactGroup.add", json!({"uid": uid, "contacts": [contact]})));
        }
    }
}
