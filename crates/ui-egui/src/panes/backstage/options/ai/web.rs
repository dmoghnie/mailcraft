//! The web for MailCraft's AI (owner decision 11), once there's a model: the provider the
//! assistant searches through and its key, kept in the keychain, and whether it reads pages by
//! their links. Both are off until turned on here.

use super::*;
use mailcraft_engine::model::WebProvider;

/// The provider picked, waiting for its key before it's saved: kept between frames.
fn picked_id() -> egui::Id {
    egui::Id::unique("ai-web-search-picked")
}

/// The key being typed: kept between frames, forgotten once saved.
fn key_id() -> egui::Id {
    egui::Id::unique("ai-web-search-key")
}

pub(in crate::panes::backstage::options) fn web(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if s.prefs.ai.profiles.is_empty() {
        return;
    }
    let about = tl!(
        "What the assistant searches for goes to the provider you pick. Never in runs that arriving mail started, nor in a chat holding mail of an account whose mail may go only to local models"
    );
    card(ui, t, tl!("Web"), Some(about), |ui| {
        search(s, t, ui, acts);
        let label = tl!("Read web pages by their links");
        let more = tl!("Public pages over HTTPS, only by links already in the chat. The domains blocked for scripts are blocked here too");
        setting_by(s, "ai.webFetch", ui, t, false, label, Some(more), |ui| {
            let mut on = s.prefs.ai.web_fetch;
            if widgets::switch(ui, t, &mut on, label).changed() {
                acts.push(Action::Run("ai.webFetch", json!({"on": on})));
            }
        });
    });
}

/// The provider searched through (or none), and the key for one picked.
fn search(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let ai = &s.prefs.ai;
    let picked = ui.data(|d| d.get_temp::<Option<WebProvider>>(picked_id())).unwrap_or(ai.web_search);
    let label = tl!("Search the web");
    setting_by(s, "ai.webSearch", ui, t, true, label, None, |ui| {
        let name = |p: Option<WebProvider>| p.map_or(tl!("Off"), WebProvider::label);
        let mut chosen = picked;
        let choices: Vec<Option<WebProvider>> = std::iter::once(None).chain(WebProvider::ALL.into_iter().map(Some)).collect();
        let picker = egui::ComboBox::from_id_salt("ai-web-search").width(220.0).selected_text(name(picked)).show_choices(ui, |ui| {
            for p in &choices {
                if ui.selectable_label(chosen == *p, name(*p)).clicked() {
                    chosen = *p;
                }
            }
        });
        let response = picker.response.accessible_name(label);
        crate::drop_down::keys(ui, &response, &mut chosen, &choices);
        if chosen != picked {
            // Off, or a provider whose key is kept: saved at once. Another waits for its key.
            match chosen {
                Some(p) if !ai.web_keys.contains(&p) => {
                    ui.data_mut(|d| d.insert_temp(picked_id(), chosen));
                }
                _ => {
                    ui.data_mut(|d| d.remove::<Option<WebProvider>>(picked_id()));
                    acts.push(Action::Run("ai.webSearch", json!({"provider": chosen.map_or("off", WebProvider::code)})));
                }
            }
        }
    });
    let Some(provider) = picked else { return };
    let kept = ai.web_keys.contains(&provider);
    setting_by(s, "ai.webSearch", ui, t, false, tl!("API key"), None, |ui| {
        let mut key = ui.data(|d| d.get_temp::<String>(key_id())).unwrap_or_default();
        let hint = if kept { tl!("Kept in the keychain: type to change it") } else { tl!("The key the provider gave you") };
        let edit = ui.add(crate::widgets::line_edit(&mut key).password(true).hint_text(hint).desired_width(220.0));
        ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(tl!("API key")));
        ui.data_mut(|d| d.insert_temp(key_id(), key.clone()));
        if ui.add_enabled(!key.trim().is_empty(), egui::Button::new(tl!("Save"))).clicked() {
            ui.data_mut(|d| {
                d.remove::<String>(key_id());
                d.remove::<Option<WebProvider>>(picked_id());
            });
            acts.push(Action::Run("ai.webSearch", json!({"provider": provider.code(), "key": key.trim()})));
        }
    });
}
