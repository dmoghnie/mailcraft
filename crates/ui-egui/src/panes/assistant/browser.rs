//! A visible browser tab follows the chat that owns its page.
use std::collections::{HashMap, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::time::Duration;

use egui::{Pos2, Rect, Ui, Vec2};
use mailcraft_engine::{BrowserPane, Session};
use serde_json::{Value, json};

use crate::Action;

mod internals;
pub(crate) mod ready;
mod strip;

#[derive(Default)]
pub(super) struct BrowserUi {
    /// Only chats showing Browser have an entry. An open requested this frame has no run ID yet.
    selected: HashMap<String, SelectedBrowser>,
    display: BrowserDisplay,
    focus_after_switch: Option<String>,
    drafts: HashMap<(String, u64), AddressDraft>,
    /// Each chat's internals panel, open or not, kept while it has pages.
    views: HashMap<String, internals::View>,
}

struct SelectedBrowser {
    run: Option<u64>,
    beside: bool,
    group: Option<u64>,
}

#[derive(Default)]
struct BrowserDisplay {
    run: Option<u64>,
    texture: Option<egui::TextureHandle>,
    frame_key: Option<u64>,
    next_frame: f64,
    viewport: Option<[u32; 2]>,
}

#[derive(Default)]
struct AddressDraft {
    text: String,
    committed: String,
    submitted: Option<String>,
}

impl AddressDraft {
    fn observe(&mut self, url: &str) {
        if self.committed != url {
            if self.text == self.committed || self.submitted.as_deref() == Some(&self.text) {
                self.text = url.to_owned();
            }
            self.committed = url.to_owned();
            self.submitted = None;
        }
    }
}

impl BrowserUi {
    pub(super) fn sync(&mut self, s: &Session) {
        self.selected.retain(|chat, selected| {
            let Some(pane) = s.assistant_browser_pane(chat) else { return false };
            let group = selected.group.get_or_insert(pane.tab_group());
            if *group != pane.tab_group() {
                return false;
            }
            selected.run = Some(pane.run_id());
            true
        });
        self.drafts.retain(|(chat, id), _| s.browser_pages(chat).any(|p| p.run_id() == *id));
        self.views.retain(|chat, _| s.browser_pages(chat).next().is_some());
        if self.display.run.is_some() && !self.selected.values().any(|selected| selected.run == self.display.run) {
            self.display = BrowserDisplay::default();
        }
    }

    pub(super) fn beside(&mut self, chat: &str) -> Option<&mut bool> {
        self.selected.get_mut(chat).map(|tab| &mut tab.beside)
    }

    pub(super) fn select_chat_tab(&mut self, chat: &str) {
        self.selected.remove(chat);
    }

    pub(super) fn open(&mut self, s: &Session, chat: &str, acts: &mut Vec<Action>) {
        let run = s.assistant_browser_pane(chat).map(BrowserPane::run_id);
        self.selected
            .insert(chat.to_owned(), SelectedBrowser { run, beside: false, group: s.assistant_browser_pane(chat).map(BrowserPane::tab_group) });
        request(acts, chat, "open", json!({}));
    }

    /// The chat's views as tabs: Chat and Browser, and Agents where `agents` is given (the
    /// expanded assistant's: whether it's shown).
    pub(super) fn tabs(&mut self, s: &Session, ui: &mut Ui, chat: &str, mut agents: Option<&mut bool>, acts: &mut Vec<Action>) {
        let browsing = self.selected.contains_key(chat);
        let on_agents = agents.as_deref().copied().unwrap_or(false);
        let strip = ui.horizontal(|ui| {
            for (browser, label) in [(false, tl!("Chat")), (true, tl!("Browser"))] {
                let selected = !on_agents && browser == browsing;
                let tab = ui.selectable_label(selected, label);
                if !browser && selected && self.focus_after_switch.as_deref() == Some(chat) {
                    tab.request_focus();
                    self.focus_after_switch = None;
                }
                ui.ctx().accesskit_node_builder(tab.id, |node| {
                    node.set_role(egui::accesskit::Role::Tab);
                    node.set_label(label);
                    node.set_selected(selected);
                });
                if tab.clicked() && !selected {
                    if let Some(shown) = agents.as_deref_mut() {
                        *shown = false;
                    }
                    // From the Agents view, the view the chat had is shown again as it was.
                    if browser == browsing {
                        continue;
                    }
                    // Pages open only while scripts may use the internet and a browser: said,
                    // where the request would be turned down without a word.
                    if browser && !(s.prefs.ai.script_web_enabled && s.prefs.ai.active_browser_endpoint().is_some()) {
                        acts.push(Action::Notice(
                            tl!("To open pages in a chat, turn on Allow scripts to use the internet and Allow scripts to use a local browser in AI settings.").to_owned(),
                        ));
                    } else if browser {
                        self.open(s, chat, acts);
                    } else {
                        // Switching tabs leaves the chat's page and its script running.
                        self.select_chat_tab(chat);
                    }
                }
            }
            if let Some(shown) = agents {
                super::agents::tab(ui, shown);
            }
        });
        ui.ctx().accesskit_node_builder(strip.response.id, |node| node.set_role(egui::accesskit::Role::TabList));
        ui.separator();
    }

    pub(super) fn show(&mut self, ui: &mut Ui, session: &Session, chat: &str, acts: &mut Vec<Action>) {
        let Some(pane) = session.assistant_browser_pane(chat) else { return };
        let pages: Vec<_> = session.browser_pages(chat).collect();
        let active = pane.run_id();
        let focus_requested = self.focus_after_switch.take_if(|owner| owner == chat).is_some();
        let position = pages.iter().position(|p| p.run_id() == active).unwrap_or_default();
        let step = ui.input_mut(|i| {
            if i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Tab) {
                -1
            } else if i.consume_key(egui::Modifiers::CTRL, egui::Key::Tab) {
                1
            } else {
                0
            }
        });
        if step != 0 && pages.len() > 1 {
            let next = (position as isize + step).rem_euclid(pages.len() as isize) as usize;
            self.focus_after_switch = Some(chat.to_owned());
            request(acts, chat, "focusTab", json!({"page":pages[next].run_id()}));
        }
        ui.horizontal(|ui| {
            if ui.button(tl!("New tab")).clicked() {
                self.focus_after_switch = Some(chat.to_owned());
                request(acts, chat, "newTab", json!({}));
            }
            let strip = egui::ScrollArea::horizontal()
                .id_salt(("browser-tabs", chat))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (i, page) in pages.iter().enumerate() {
                            let label = page
                                .page_title()
                                .map(|s| s.chars().filter(|c| !c.is_control()).take(32).collect())
                                .unwrap_or_else(|| tf!("Page {n}", n = i + 1));
                            let selected = page.run_id() == active;
                            let label = strip::tab_label(page, label);
                            let tab = ui.push_id(page.run_id(), |ui| ui.selectable_label(selected, &label)).inner;
                            if selected && (focus_requested || self.display.run != Some(active)) {
                                tab.scroll_to_me(Some(egui::Align::Center));
                                if focus_requested {
                                    tab.request_focus();
                                }
                            }
                            ui.ctx().accesskit_node_builder(tab.id, |node| {
                                node.set_role(egui::accesskit::Role::Tab);
                                node.set_label(&label);
                                node.set_selected(selected);
                            });
                            if tab.clicked() && !selected {
                                request(acts, chat, "focusTab", json!({"page":page.run_id()}));
                            }
                        }
                    })
                })
                .inner;
            ui.ctx().accesskit_node_builder(strip.response.id, |node| node.set_role(egui::accesskit::Role::TabList));
        });
        if self.display.run != Some(active) {
            self.display = BrowserDisplay { run: Some(active), ..Default::default() };
        }
        let begin = acts.len();
        let address = self.drafts.entry((chat.to_owned(), active)).or_default();
        let view = self.views.entry(chat.to_owned()).or_default();
        ui.push_id(("browser-page", chat, active), |ui| self.display.show(ui, session, pane, chat, address, view, acts));
        // Bind every action generated by the frame to that frame's page, including a delayed pointer click.
        for action in &mut acts[begin..] {
            if let Action::Run("assistant.browserPane", params) = action {
                if params["action"] == "close" {
                    self.focus_after_switch = Some(chat.to_owned());
                }
                params["page"] = json!(active);
            }
        }
    }
}

impl BrowserDisplay {
    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        ui: &mut Ui,
        session: &Session,
        pane: &BrowserPane,
        chat: &str,
        address: &mut AddressDraft,
        view: &mut internals::View,
        acts: &mut Vec<Action>,
    ) {
        let frame = pane.frame.as_ref();
        let field = |key: &str| frame.and_then(|v| v.get(key));
        let url = field("url").and_then(Value::as_str).unwrap_or_default();
        address.observe(url);
        // Taking control is beside the address; once taken, handing it back is here.
        if pane.script_active() && pane.manual {
            if pane.user_action_required() {
                ui.label(tl!("The script is waiting for you to finish on this page."));
            }
            if ui.add_enabled(pane.resume_ready(), egui::Button::new(tl!("Resume script"))).clicked() {
                request(acts, chat, "resume", json!({}));
            }
            if !pane.manual_ready() {
                ui.label(tl!("Waiting for the browser action to finish."));
            }
        }
        if let Some(title) = field("title").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            ui.add(egui::Label::new(title).truncate());
        }
        let can_interact = !pane.script_active() || pane.manual_ready();
        let before = acts.len();
        let mut closed = false;
        ui.horizontal_wrapped(|ui| {
            for (action, text, flag) in [("back", tl!("Back"), "canBack"), ("forward", tl!("Next"), "canForward")] {
                if ui.add_enabled(can_interact && field(flag).and_then(Value::as_bool) == Some(true), egui::Button::new(text)).clicked() {
                    request(acts, chat, action, json!({}));
                }
            }
            if ui.add_enabled(can_interact, egui::Button::new(tl!("Refresh"))).clicked() {
                request(acts, chat, "reload", json!({}));
            }
            if ui.add_enabled(!url.is_empty(), egui::Button::new(tl!("Quote selection"))).clicked() {
                request(acts, chat, "quote", json!({"url":url}));
            }
            if internals::toggle(ui, view) {
                request(acts, chat, "inspect", json!({"on":view.open}));
            } else if view.open && pane.internals().capture() == mailcraft_engine::browser_internals::Capture::Off {
                // Another page of the chat came to the front with the panel open.
                request(acts, chat, "inspect", json!({"on":true}));
            }
            if ui.button(tl!("Close tab")).clicked() {
                request(acts, chat, "close", json!({}));
                closed = true;
            }
        });
        if closed {
            return;
        }
        if !url.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak(pane.provider().to_string());
                ui.label(url);
            });
        }
        let take_control = pane.script_active() && !pane.manual;
        let (go, new_tab) = ui
            .horizontal(|ui| {
                strip::connection(ui, pane);
                let spacing = ui.spacing().item_spacing.x;
                let taking = if take_control { strip::button_width(ui, tl!("Take control")) + spacing } else { 0.0 };
                let width = (ui.available_width() - crate::sizes::BUTTON_MIN_W - spacing - taking).max(1.0);
                let edit = ui.add_enabled(can_interact, crate::widgets::line_edit(&mut address.text).desired_width(width).hint_text(tl!("Address")));
                ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(tl!("Address")));
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let button = ui.add_enabled(can_interact, egui::Button::new(tl!("Open link")));
                let go = button.clicked() || enter;
                let mut new_tab = false;
                crate::menus::right_click(&button, |ui| {
                    if ui.button(tl!("Open in new tab")).clicked() {
                        new_tab = true;
                        ui.close();
                    }
                });
                if take_control && ui.button(tl!("Take control")).clicked() {
                    request(acts, chat, "takeControl", json!({}));
                }
                (go, new_tab)
            })
            .inner;
        if can_interact && (go || new_tab) && !address.text.trim().is_empty() {
            let input = address.text.trim();
            let url = if input.contains(':') { input.to_owned() } else { format!("https://{input}") };
            request(acts, chat, if new_tab { "newTab" } else { "navigate" }, json!({"url":url}));
            if go {
                address.submitted = Some(address.text.clone());
            }
        }
        strip::driving(ui, session, pane);
        if let Some(error) = pane.quote_error.as_deref() {
            ui.label(error);
        }
        if let Some(error) = pane.error.as_deref() {
            ui.label(error);
            if error == mailcraft_engine::model::job::BrowserResult::AT_CAPACITY && ui.button(tl!("Try again")).clicked() {
                request(acts, chat, "retryCapacity", json!({}));
            }
            return;
        }
        if !view.open {
            self.page(ui, pane, chat, can_interact, before, acts);
            return;
        }
        // The panel goes beside the page where there's room, under it where there isn't.
        let (page, panel, beside) = internals::split(ui.available_rect_before_wrap(), crate::i18n::current().rtl());
        ui.scope_builder(egui::UiBuilder::new().max_rect(page), |ui| self.page(ui, pane, chat, can_interact, before, acts));
        ui.scope_builder(egui::UiBuilder::new().max_rect(panel), |ui| internals::show(ui, session, pane, chat, view, beside, acts));
        ui.advance_cursor_after_rect(page.union(panel));
    }

    /// The page itself: its picture, and the pointer and keys that go to it.
    fn page(&mut self, ui: &mut Ui, pane: &BrowserPane, chat: &str, can_interact: bool, before: usize, acts: &mut Vec<Action>) {
        let frame = pane.frame.as_ref();
        let field = |key: &str| frame.and_then(|v| v.get(key));
        let url = field("url").and_then(Value::as_str).unwrap_or_default();
        if let Some(image) = field("image").and_then(Value::as_str) {
            self.update_image(ui, image);
        } else {
            // A new run in this chat may still be opening. Its predecessor's page must
            // disappear before input can reach the new run.
            self.texture = None;
            self.frame_key = None;
            self.viewport = None;
        }
        let space = ui.available_size();
        let viewport = [space.x.round().clamp(64., 4096.) as u32, space.y.round().clamp(64., 4096.) as u32];
        if !pane.pending() && self.viewport != Some(viewport) && before == acts.len() {
            self.viewport = Some(viewport);
            request(acts, chat, "resize", json!({"width":viewport[0],"height":viewport[1]}));
        }
        if let Some(texture) = &self.texture {
            let dimensions =
                Vec2::new(field("width").and_then(Value::as_u64).unwrap_or(0) as f32, field("height").and_then(Value::as_u64).unwrap_or(0) as f32);
            let size = texture.size_vec2();
            let displayed = size * (space.x / size.x).min(space.y / size.y).max(0.0);
            let page = ui.add(egui::Image::new((texture.id(), displayed)).sense(egui::Sense::click_and_drag()));
            let hint = tl!("Drag to select text, or focus the page and press Shift with Left or Right.");
            ui.ctx().accesskit_node_builder(page.id, |node| {
                node.set_label(tl!("Browser"));
                node.set_description(hint);
            });
            let page = page.on_hover_text(hint);
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()).and_then(|p| page_position(page.rect, dimensions, p))
                && page.secondary_clicked()
            {
                ui.data_mut(|d| d.insert_temp(page.id.with("link-point"), (url.to_owned(), pointer)));
            }
            crate::menus::right_click(&page, |ui| {
                if ui.button(tl!("Open in new tab")).clicked() {
                    if let Some((from, point)) = ui.data(|d| d.get_temp::<(String, Pos2)>(page.id.with("link-point")))
                        && from == url
                    {
                        request(acts, chat, "linkAt", json!({"url":url,"x":point.x as u32,"y":point.y as u32}));
                    }
                    ui.close();
                }
            });
            if can_interact && page.drag_stopped() {
                let origin = ui.input(|i| i.pointer.press_origin()).or_else(|| ui.data(|d| d.get_temp::<Pos2>(page.id)));
                if let (Some(from), Some(to)) = (
                    origin.and_then(|p| page_position(page.rect, dimensions, p)),
                    page.interact_pointer_pos().and_then(|p| page_position(page.rect, dimensions, p)),
                ) {
                    request(acts, chat, "drag", json!({"x":from.x as u32,"y":from.y as u32,"to_x":to.x as u32,"to_y":to.y as u32}));
                    page.request_focus();
                }
            } else if page.drag_started()
                && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            {
                ui.data_mut(|d| d.insert_temp(page.id, origin));
            }
            if can_interact
                && page.clicked()
                && let Some(pos) = page.interact_pointer_pos().and_then(|p| page_position(page.rect, dimensions, p))
            {
                page.request_focus();
                request(acts, chat, "click", json!({"x":pos.x as u32,"y":pos.y as u32}));
            }
            if can_interact
                && page.hovered()
                && let Some(pos) = ui.input(|i| i.pointer.hover_pos()).and_then(|p| page_position(page.rect, dimensions, p))
            {
                let delta = ui.input(|i| i.smooth_scroll_delta);
                if delta != Vec2::ZERO {
                    request(
                        acts,
                        chat,
                        "wheel",
                        json!({"x":pos.x as u32,"y":pos.y as u32,"dx":-delta.x.round() as i32,"dy":-delta.y.round() as i32}),
                    );
                }
            }
            if can_interact && page.has_focus() {
                ui.input(|i| {
                    for event in &i.events {
                        match event {
                            egui::Event::Text(text) | egui::Event::Paste(text) => request(acts, chat, "type", json!({"text":text})),
                            egui::Event::Key { key: key @ (egui::Key::ArrowLeft | egui::Key::ArrowRight), pressed: true, modifiers, .. }
                                if modifiers.shift =>
                            {
                                request(acts, chat, "extendSelection", json!({"forward": *key == egui::Key::ArrowRight}));
                            }
                            egui::Event::Key { key, pressed: true, .. }
                                if matches!(
                                    key,
                                    egui::Key::Enter
                                        | egui::Key::Tab
                                        | egui::Key::Backspace
                                        | egui::Key::Escape
                                        | egui::Key::Delete
                                        | egui::Key::ArrowUp
                                        | egui::Key::ArrowDown
                                        | egui::Key::ArrowLeft
                                        | egui::Key::ArrowRight
                                ) =>
                            {
                                request(acts, chat, "key", json!({"key":format!("{key:?}")}))
                            }
                            _ => {}
                        }
                    }
                });
            }
        } else {
            ui.spinner();
        }
        let now = ui.input(|i| i.time);
        if acts.len() == before && !pane.pending() && now >= self.next_frame {
            request(acts, chat, "frame", json!({}));
            self.next_frame = now + 0.25;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }

    fn update_image(&mut self, ui: &Ui, encoded: &str) {
        if encoded.len() > 8 * 1024 * 1024 {
            return;
        }
        let mut hasher = DefaultHasher::new();
        encoded.hash(&mut hasher);
        let key = hasher.finish();
        if self.frame_key == Some(key) {
            return;
        }
        self.frame_key = Some(key);
        let Some(bytes) = mailcraft_engine::mime::decode_base64(encoded) else {
            return;
        };
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(64 << 20);
        reader.limits(limits);
        let Ok(image) = reader.decode() else { return };
        let rgba = image.to_rgba8();
        let pixels = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
        if let Some(texture) = self.texture.as_mut() {
            texture.set(pixels, egui::TextureOptions::LINEAR);
        } else {
            self.texture = Some(ui.ctx().load_texture("assistant-browser-page", pixels, egui::TextureOptions::LINEAR));
        }
    }
}

fn request(acts: &mut Vec<Action>, chat: &str, action: &str, mut params: Value) {
    params["chat"] = json!(chat);
    params["action"] = json!(action);
    acts.push(Action::Run("assistant.browserPane", params));
}

fn page_position(rect: Rect, viewport: Vec2, pointer: Pos2) -> Option<Pos2> {
    if !rect.contains(pointer) || rect.width() <= 0.0 || rect.height() <= 0.0 || viewport.x < 1.0 || viewport.y < 1.0 {
        return None;
    }
    let relative = (pointer - rect.min) / rect.size();
    Some((relative * viewport).min(viewport - Vec2::splat(1.0)).to_pos2())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_uses_only_the_image_rect_and_browser_css_dimensions() {
        let rect = Rect::from_min_size(egui::pos2(30.0, 80.0), egui::vec2(300.0, 200.0));
        let viewport = egui::vec2(900.0, 600.0);
        assert_eq!(page_position(rect, viewport, rect.center()), Some(egui::pos2(450.0, 300.0)));
        assert_eq!(page_position(rect, viewport, rect.max), Some(egui::pos2(899.0, 599.0)));
        assert_eq!(page_position(rect, viewport, egui::pos2(20.0, 90.0)), None);
    }
    #[test]
    fn pending_address_survives_frames_and_commit_never_overwrites_a_later_edit() {
        let mut draft = AddressDraft::default();
        draft.observe("https://one.example");
        draft.text = "two.example".into();
        draft.submitted = Some(draft.text.clone());
        draft.observe("https://one.example");
        assert_eq!(draft.text, "two.example");
        draft.observe("https://two.example/");
        assert_eq!(draft.text, "https://two.example/");
        draft.text = "three.example".into();
        draft.submitted = Some(draft.text.clone());
        draft.text = "four.example".into();
        draft.observe("https://three.example/");
        assert_eq!(draft.committed, "https://three.example/");
        assert_eq!(draft.text, "four.example");
    }
}
