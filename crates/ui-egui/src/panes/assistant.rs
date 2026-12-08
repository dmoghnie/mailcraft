//! MailCraft's AI assistant beside the mail (Home › Ask AI): a chat with a model, what it read
//! and what it proposes, each change approved or declined here, and the messages and text the
//! person points at going with what they say. The engine runs the chat (`assistant.*`); this
//! pane shows it and says what the person does.

use crate::menus::Choices as _;
use std::collections::HashMap;

use egui::{Margin, RichText, Ui};
use mailcraft_engine::{AiProfile, Chat, ContextItem, Session};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, UiState, widgets};

pub(crate) mod about;
mod browser;
mod composer;
mod facts;
mod markdown;
mod reasoning;
mod switcher;
#[cfg(test)]
mod tests;
mod turns;

#[derive(Default)]
struct ChatDraft {
    text: String,
    context: Vec<ContextItem>,
    editing: Option<(String, usize)>,
}

/// The assistant's pane as the window keeps it between frames.
#[derive(Default)]
pub(crate) struct AssistantUi {
    /// The assistant fills the main workspace until docked or closed.
    pub(crate) expanded: bool,
    /// Mail navigation takes the main area if its destination and the assistant cannot fit together.
    pub(crate) reveal_destination: bool,
    focus_workspace_button: bool,
    /// The chat shown; none: a new one, begun by what's said next.
    pub(crate) chat: Option<String>,
    /// What's typed, and what it points at.
    pub(crate) draft: String,
    pub(crate) context: Vec<ContextItem>,
    /// The model a new chat asks (none: the one chat work goes to).
    pub(crate) profile: Option<String>,
    /// The text box takes the keyboard next frame.
    pub(crate) focus: bool,
    /// What the person said that the box holds to be changed and sent again: its chat, and its
    /// turn there.
    pub(crate) editing: Option<(String, usize)>,
    /// Delete all chats was pressed once: pressed again, they go.
    delete_all: bool,
    new_chat_alternate_browser: bool,
    new_browser_route: Option<String>,
    chrome_code: String,
    browser: browser::BrowserUi,
    history_open: bool,
    switcher: switcher::Switcher,
    focus_chats: bool,
    history_query: String,
    history_pages: Vec<(i64, u64, String)>,
    drafts: HashMap<Option<String>, ChatDraft>,
    /// The answers' formatting, laid out.
    markdown: egui_commonmark::CommonMarkCache,
    /// What the things pointed at are called, by [`key`], as they were first found (none: a
    /// message no longer here).
    names: HashMap<String, Option<String>>,
}

impl AssistantUi {
    pub(crate) fn dismiss_history(&mut self) -> bool {
        if !self.history_open {
            return false;
        }
        self.history_open = false;
        self.focus_chats = true;
        self.delete_all = false;
        true
    }

    pub(crate) fn select_chat(&mut self, next: Option<String>) {
        self.history_open = false;
        if self.chat == next {
            return;
        }
        self.chrome_code.clear();
        if !self.draft.is_empty() || !self.context.is_empty() || self.editing.is_some() {
            let draft = ChatDraft { text: std::mem::take(&mut self.draft), context: std::mem::take(&mut self.context), editing: self.editing.take() };
            self.drafts.insert(self.chat.take(), draft);
        }
        let draft = self.drafts.remove(&next).unwrap_or_default();
        self.chat = next;
        self.draft = draft.text;
        self.context = draft.context;
        self.editing = draft.editing;
        self.delete_all = false;
    }

    pub(crate) fn forget_chat(&mut self, id: &str) {
        if self.chat.as_deref() == Some(id) {
            self.sent();
            self.select_chat(None);
        }
        self.drafts.remove(&Some(id.to_string()));
    }

    pub(crate) fn forget_saved_chats(&mut self) {
        self.drafts.retain(|key, _| key.is_none());
        if let Some(id) = self.chat.clone() {
            self.forget_chat(&id);
        }
    }

    pub(crate) fn sent_from(&mut self, origin: Option<String>) {
        if origin.is_none() {
            self.new_chat_alternate_browser = false;
            self.new_browser_route = None;
        }
        if origin == self.chat {
            self.sent();
        } else {
            self.drafts.remove(&origin);
        }
    }

    /// Point at `items` in what's said next (each once), and give the text box the keyboard.
    pub(crate) fn point_at(&mut self, items: Vec<ContextItem>) {
        for item in items {
            if !self.context.contains(&item) && self.context.len() < mailcraft_engine::CONTEXT_ITEMS_MOST {
                self.context.push(item);
            }
        }
        self.focus = true;
    }

    /// What waited to be said (`assistant.unqueue`'s answer) back in the box, after what's
    /// typed there, with what it pointed at.
    pub(crate) fn take_back(&mut self, v: &serde_json::Value) {
        let text = v.get("text").and_then(serde_json::Value::as_str).unwrap_or_default();
        if !text.is_empty() {
            self.draft = if self.draft.trim().is_empty() { text.to_string() } else { format!("{}\n\n{text}", self.draft.trim_end()) };
        }
        let items: Vec<ContextItem> = v.get("context").and_then(|c| serde_json::from_value(c.clone()).ok()).unwrap_or_default();
        self.point_at(items);
    }

    /// What was typed went to the chat: the box is empty again, and keeps the keyboard.
    pub(crate) fn sent(&mut self) {
        self.draft.clear();
        self.editing = None;
        self.context.clear();
        self.focus = true;
    }

    /// What `item` is called, as found.
    fn name(&self, item: &ContextItem) -> Option<&str> {
        self.names.get(&key(item)).and_then(Option::as_deref)
    }
}

/// An item pointed at, as its name is kept by.
fn key(item: &ContextItem) -> String {
    match item {
        ContextItem::Message { id } => id.clone(),
        ContextItem::Quote { id, text } => format!("{id}\u{1}{}", text.len()),
        ContextItem::Folder { account, folder } => format!("{account}\u{1}{folder}\u{1}"),
    }
}

/// The pane at the window's end (its left in a right-to-left interface), when it's shown and the
/// window has room for it beside the `least` the mail needs. Dragged wider or narrower, its
/// width is kept.
pub fn panel(s: &mut Session, st: &mut UiState, ui: &mut Ui, least: f32, acts: &mut Vec<Action>) {
    st.assistant.browser.sync(s);
    let pane = s.prefs.assistant_pane;
    let range = mailcraft_engine::ASSISTANT_WIDTH;
    let (narrowest, widest) = (f32::from(*range.start()), f32::from(*range.end()));
    let room = ui.available_width() - least;
    let visible = pane.shown && room >= narrowest && !st.assistant.history_open;
    s.watch_browser_chat(if visible { st.assistant.chat.as_deref() } else { None });
    if !pane.shown || room < narrowest {
        return;
    }
    let t = st.tokens;
    let side = if crate::i18n::current().rtl() { egui::Panel::left("assistant") } else { egui::Panel::right("assistant") };
    let shown = side
        .resizable(true)
        .default_size(f32::from(pane.width).min(room))
        .size_range(narrowest..=widest.min(room))
        .frame(egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)))
        .show(ui, |ui| show(s, st, ui, acts));
    st.panes.push((crate::Pane::Assistant, shown.response.rect));
    let width = shown.response.rect.width().round().clamp(narrowest, widest);
    if (width - f32::from(pane.width)).abs() >= 1.0 && width < room && !ui.input(|i| i.pointer.any_down()) {
        acts.push(Action::Run("assistant.pane", json!({"width": width})));
    }
}

pub(crate) fn workspace(s: &mut Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    st.assistant.browser.sync(s);
    s.watch_browser_chat(if st.assistant.history_open { None } else { st.assistant.chat.as_deref() });
    let frame = egui::Frame::new().fill(st.tokens.surface);
    let shown = egui::CentralPanel::default().frame(frame).show(ui, |ui| show(s, st, ui, acts));
    st.panes.push((crate::Pane::Assistant, shown.response.rect));
}

/// The pane: its head, the chat, and the box to say something in.
fn show(s: &mut Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    // A new chat offers the skills: read the first time.
    s.assistant_skills();
    if s.prefs.ai.script_browser_on && s.ai.mcp_tools.is_none() {
        s.mcp_tools();
    }
    let t = st.tokens;
    egui::Frame::new().inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        let chat = st.assistant.chat.as_deref().and_then(|id| s.ai.assistant.chat(id));
        let opening = head(st, ui, chat, acts);
        if st.assistant.history_open {
            chats_menu(s, st, ui, acts, opening);
            return;
        }
        if s.prefs.ai.profiles.is_empty() {
            set_up(ui, &t, acts);
            return;
        }
        switcher::show(s, &mut st.assistant, ui);
        let chat = st.assistant.chat.as_deref().and_then(|id| s.ai.assistant.chat(id));
        if s.prefs.ai.script_browser_on
            && let Some(id) = st.assistant.chat.clone()
            && (s.assistant_browser_pane(&id).is_some()
                || !chat.is_some_and(|c| {
                    matches!(
                        c.browser_override.as_ref().cloned().or_else(|| s.prefs.ai.browser_for_chat(c)),
                        Some(mailcraft_engine::model::job::BrowserTarget::Mcp(_) | mailcraft_engine::model::job::BrowserTarget::ChromeTab)
                    )
                }))
        {
            if s.take_browser_reveal(&id) {
                st.assistant.browser.open(s, &id, acts);
            }
            if let Some(quote) = s.take_browser_quote(&id) {
                st.assistant.take_back(&serde_json::json!({"text":quote}));
                st.assistant.browser.select_chat_tab(&id);
            }
            st.assistant.browser.tabs(s, ui, &id, acts);
            if let Some(beside) = st.assistant.browser.beside(&id) {
                let wide = ui.available_width() >= 2.0 * f32::from(*mailcraft_engine::ASSISTANT_WIDTH.start());
                if wide {
                    ui.checkbox(beside, tl!("Show beside chat"));
                }
                if wide && *beside {
                    ui.columns(2, |columns| {
                        conversation(s, st, &mut columns[0], acts, None);
                        st.assistant.browser.show(&mut columns[1], s, &id, acts);
                    });
                } else {
                    conversation(s, st, ui, acts, Some(&id));
                }
                return;
            }
        }
        conversation(s, st, ui, acts, None);
    });
}

fn conversation(s: &mut Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>, browser: Option<&str>) {
    if let Some(id) = st.assistant.chat.clone()
        && s.assistant_shown(&id).is_none()
    {
        st.assistant.forget_chat(&id);
    }
    find_names(s, st);
    let chat = st.assistant.chat.as_deref().and_then(|id| s.ai.assistant.chat(id));
    model(s, st, ui, chat, acts);
    ui.add_space(4.0);
    egui::Panel::bottom("assistant-box").frame(egui::Frame::new().inner_margin(Margin::symmetric(0, 6))).show(ui, |ui| {
        composer::show(s, st, ui, acts);
    });
    egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
        if let Some(id) = browser {
            if let Some(chat) = chat {
                let notice = if chat.runs.iter().any(|run| run.state == mailcraft_engine::RunState::Proposed) {
                    Some(tl!("Needs your approval").to_owned())
                } else {
                    chat.turns
                        .last()
                        .filter(|turn| turn.turn.role == mailcraft_engine::model::AiRole::Assistant)
                        .and_then(|turn| turn.turn.text.trim().lines().next())
                        .map(|line| widgets::shorten(line, 80))
                };
                if let Some(notice) = notice
                    && ui.link(format!("{} · {notice}", tf!("Open in {app}", app = tl!("Chat")))).clicked()
                {
                    st.assistant.browser.select_chat_tab(id);
                    return;
                }
            }
            st.assistant.browser.show(ui, s, id, acts);
        } else if let Some(chat) = chat.filter(|chat| !chat.turns.is_empty()) {
            turns::show(s, st, ui, chat, acts);
        } else {
            suggestions(s, st, ui, acts);
        }
    });
}

/// Look up what the things pointed at, in the chat and in the box, are called, once each.
fn find_names(s: &mut Session, st: &mut UiState) {
    let a = &st.assistant;
    let in_chat = a.chat.as_deref().and_then(|id| s.ai.assistant.chat(id)).into_iter().flat_map(|c| c.turns.iter().flat_map(|t| &t.context));
    let wanted: Vec<ContextItem> = in_chat.chain(&a.context).filter(|i| !a.names.contains_key(&key(i))).cloned().collect();
    for item in wanted {
        let name = s.assistant_item_name(&item);
        st.assistant.names.insert(key(&item), name);
    }
}

/// The head: the chat's title, and New chat, the chats kept, and Close.
fn head(st: &mut UiState, ui: &mut Ui, chat: Option<&Chat>, acts: &mut Vec<Action>) -> bool {
    let mut opening = false;
    let t = st.tokens;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
        icons::paint(ui.painter(), r, Icon::Sparkle, t.accent);
        let title = chat.map_or_else(|| tl!("New chat").to_string(), |c| c.title.clone());
        let buttons = 5.0 * (widgets::tiny_icon_button_width(ui) + ui.spacing().item_spacing.x);
        let w = (ui.available_width() - buttons).max(0.0);
        ui.allocate_ui_with_layout(egui::vec2(w, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(title).font(theme::bold(crate::sizes::BODY)).color(t.text)).truncate());
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::tiny_icon_button(ui, Icon::Close, "Close the AI assistant", &t).clicked() {
                acts.push(Action::Run("assistant.pane", json!({"on": false})));
            }
            let (icon, label) =
                if st.assistant.expanded { (Icon::DockPane, tl!("Dock assistant")) } else { (Icon::ExpandPane, tl!("Expand assistant")) };
            let resize = widgets::tiny_icon_button_named(ui, icon, label, &t);
            if std::mem::take(&mut st.assistant.focus_workspace_button) {
                resize.request_focus();
            }
            if resize.clicked() {
                st.assistant.expanded = !st.assistant.expanded;
                st.assistant.focus_workspace_button = true;
            }
            if widgets::tiny_icon_button(ui, Icon::Gear, "AI settings", &t).clicked() {
                acts.push(Action::Run("ui.aiSettings", json!({})));
            }
            let chats = widgets::tiny_icon_button(ui, Icon::Conversation, "Chats", &t);
            if std::mem::take(&mut st.assistant.focus_chats) {
                chats.request_focus();
            }
            if chats.clicked() {
                st.assistant.history_open = !st.assistant.history_open;
                opening = st.assistant.history_open;
            }
            if widgets::tiny_icon_button(ui, Icon::Plus, "New chat", &t).clicked() {
                st.assistant.history_open = false;
                st.assistant.select_chat(None);
                st.assistant.focus = true;
            }
        });
    });
    opening
}

/// A visible status announced when its text changes.
fn history_status(ui: &mut Ui, label: &str) {
    let response = ui.label(label);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::Status);
        node.set_live(egui::accesskit::Live::Polite);
        node.set_label(label);
    });
}

/// The chats kept, newest first: each opened, or deleted; and all of them deleted, asked twice.
fn chats_menu(s: &mut Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>, opening: bool) {
    // Keep the controls in the window’s accessible tree on macOS. Floating popup layers can disappear from it.
    let total = s.assistant_history().heads().count();
    if total == 0 {
        ui.label(RichText::new(tl!("No chats yet")).color(st.tokens.faint));
        return;
    }
    let search = ui.add(widgets::line_edit(&mut st.assistant.history_query).hint_text(tl!("Search")).char_limit(256));
    ui.ctx().accesskit_node_builder(search.id, |node| node.set_label(tl!("Search")));
    if search.changed() {
        st.assistant.history_pages.clear();
    }
    let (heads, next) = s.ai.assistant.history_page(&st.assistant.history_query, st.assistant.history_pages.last(), 12);
    if opening && !heads.iter().any(|h| Some(h.id.as_str()) == st.assistant.chat.as_deref()) {
        search.request_focus();
    }
    if heads.is_empty() {
        history_status(ui, tl!("No results. Try fewer words."));
    }
    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
        for h in &heads {
            ui.horizontal_wrapped(|ui| {
                if widgets::tiny_icon_button_named(ui, Icon::Delete, &tf!("Delete {name}", name = &h.title), &st.tokens).clicked() {
                    acts.push(Action::Run("assistant.delete", json!({"chat": h.id})));
                    st.assistant.dismiss_history();
                }
                let on = st.assistant.chat.as_deref() == Some(h.id.as_str());
                let row = ui.add(egui::Button::selectable(on, &h.title).truncate()).on_hover_text(&h.title);
                ui.ctx().accesskit_node_builder(row.id, |node| node.set_label(&h.title));
                if on && opening {
                    row.request_focus();
                }
                if row.clicked() {
                    st.assistant.select_chat(Some(h.id.clone()));
                    st.assistant.history_open = false;
                    st.assistant.focus_chats = true;
                }
                ui.small(crate::i18n::date(&mailcraft_engine::model::dates::when_text(h.updated, &s.clock)));
                if let Some(origin) = h.automation_origin {
                    use mailcraft_engine::AutomationOrigin;
                    ui.small(match origin {
                        AutomationOrigin::Schedule => tl!("Schedule"),
                        AutomationOrigin::MailArrival => tl!("As mail arrives in the Inbox"),
                        AutomationOrigin::RunNow => tl!("Run now"),
                    });
                }
                if h.unread && !on {
                    ui.small(tl!("Unread"));
                }
                if h.waits_on_you == Some(true) {
                    ui.label(tl!("Needs your approval"));
                } else if s.ai.assistant.asking(&h.id).is_some() {
                    ui.spinner();
                }
            });
        }
    });
    if !st.assistant.history_pages.is_empty() || next.is_some() {
        ui.horizontal(|ui| {
            if ui.add_enabled(!st.assistant.history_pages.is_empty(), egui::Button::new(tl!("Previous"))).clicked() {
                st.assistant.history_pages.pop();
            }
            history_status(ui, &tf!("Page {n}", n = st.assistant.history_pages.len() + 1));
            if ui.add_enabled(next.is_some(), egui::Button::new(tl!("Next"))).clicked()
                && let Some(cursor) = next
            {
                st.assistant.history_pages.push(cursor);
            }
        });
    }
    ui.separator();
    // How the replies went: the chat shown's, or every chat's.
    if ui.button(tl!("How the replies went…")).clicked() {
        acts.push(Action::Dialog(crate::Dialog::Replies { chat: st.assistant.chat.clone() }));
        st.assistant.history_open = false;
    }
    let label = if st.assistant.delete_all { tf!("Click again to delete all {n} chats", n = total) } else { tl!("Delete all chats").to_string() };
    if ui.button(label).clicked() {
        if std::mem::take(&mut st.assistant.delete_all) {
            acts.push(Action::Run("assistant.deleteAll", json!({})));
            st.assistant.history_open = false;
        } else {
            st.assistant.delete_all = true;
        }
    }
}

/// No model yet: where one is set up.
fn set_up(ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
        icons::paint(ui.painter(), r, Icon::Sparkle, t.border);
        ui.add_space(8.0);
        ui.label(RichText::new(tl!("Add a model to ask about your mail: one on this computer, or a cloud provider's.")).color(t.dim));
        ui.add_space(8.0);
        if widgets::primary_button(ui, tl!("Set up AI"), t, true).clicked() {
            acts.push(Action::Run("ui.aiSettings", json!({})));
        }
    });
}

/// The model the chat asks, picked from those set up, and where it is; or why none may be asked.
fn model(s: &Session, st: &mut UiState, ui: &mut Ui, chat: Option<&Chat>, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let mut new = Chat::default();
    new.profile.clone_from(&st.assistant.profile);
    let asked = s.assistant_model(chat.unwrap_or(&new));
    let named = chat.map_or(&new.profile, |c| &c.profile).clone();
    let current = asked
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_else(|_| named.as_deref().and_then(|id| s.prefs.ai.profile(id)).map_or_else(|| tl!("No model").to_string(), |p| p.name.clone()));
    ui.horizontal(|ui| {
        let picked = egui::ComboBox::from_id_salt("assistant-model").selected_text(current).show_choices(ui, |ui| pick_model(s, ui, &named));
        widgets::named(ui, &picked.response, tl!("Model"), true, None);
        if let Some(Some(id)) = picked.inner {
            match chat {
                Some(c) => acts.push(Action::Run("assistant.model", json!({"chat": c.id, "profile": id}))),
                None => st.assistant.profile = Some(id).filter(|id| !id.is_empty()),
            }
        }
        // Cut short to fit, whole on hover: a long model's name (Ollama's `owner/Name:tag`)
        // stretched the pane past its width.
        if let Ok(p) = &asked {
            ui.add(egui::Label::new(RichText::new(where_it_is(p)).small().color(t.faint)).truncate());
        }
    });
    let alternate = chat.map_or(st.assistant.new_chat_alternate_browser, |c| c.alternate_browser);
    if s.prefs.ai.script_browser_on {
        let mut routes = vec![(s.prefs.ai.browser_endpoint().to_string(), false)];
        if let Some(other) = s.prefs.ai.alternate_browser() {
            routes.push((other.to_string(), true));
        }
        if routes[0].0.starts_with("mcp:") {
            for native in ["cef", "agent-browser"] {
                if !routes.iter().any(|(r, _)| r == native) {
                    routes.push((native.into(), true));
                }
            }
        }
        if cfg!(target_os = "macos") && !routes.iter().any(|(r, _)| r == "chrome-tab") {
            routes.push(("chrome-tab".into(), true));
        }
        for server in s.browser_mcp_servers() {
            let route = format!("mcp:{}", server.name);
            if !routes.iter().any(|(r, _)| r == &route) {
                routes.push((route, true));
            }
        }
        let pinned = chat
            .and_then(|c| c.browser_override.as_ref().map(ToString::to_string))
            .or_else(|| if chat.is_none() { st.assistant.new_browser_route.clone() } else { None });
        let selected = pinned.or_else(|| s.prefs.ai.chat_browser_endpoint(alternate).map(|r| r.to_string())).unwrap_or_default();
        let label = |route: &str| match route.strip_prefix("mcp:") {
            Some(name) => tf!("MCP tools · {name}", name = name),
            None if route == "chrome-tab" => tl!("Chrome tab").to_string(),
            None if route == "cef" => "CEF".to_string(),
            None => route.to_owned(),
        };
        ui.horizontal(|ui| {
            ui.label(tl!("Browser for this chat"));
            let route_label = |route: &str, follows_default: bool| {
                if follows_default { format!("{} · {}", tl!("Default browser"), label(route)) } else { label(route) }
            };
            let title = route_label(&selected, !alternate);
            let picker = egui::ComboBox::from_id_salt("assistant-browser-picker").selected_text(&title).show_choices(ui, |ui| {
                for (route, override_default) in &routes {
                    let chosen = route == &selected && *override_default == alternate;
                    if ui.selectable_label(chosen, route_label(route, !override_default)).clicked() && !chosen {
                        if let Some(chat) = chat {
                            let params = if *override_default {
                                json!({"chat":chat.id,"browserRoute":route})
                            } else {
                                json!({"chat":chat.id,"alternate":false})
                            };
                            acts.push(Action::Run("assistant.browser", params));
                        } else {
                            st.assistant.new_chat_alternate_browser = *override_default;
                            st.assistant.new_browser_route = override_default.then(|| route.clone());
                        }
                    }
                }
            });
            // Named by its label, its choice its value, as the other drop-downs are.
            let response = picker.response.accessible_name(tl!("Browser for this chat"));
            ui.ctx().accesskit_node_builder(response.id, |node| node.set_value(title.clone()));
        });
        if selected == "chrome-tab"
            && let Some(chat) = chat
        {
            match s.chrome_tab(&chat.id) {
                Some(origin) => {
                    if let Some(origin) = origin {
                        ui.label(origin);
                    } else {
                        ui.spinner();
                    }
                    if ui.button(tl!("Disconnect tab")).clicked() {
                        acts.push(Action::DisconnectChromeTab(chat.id.clone()));
                    }
                }
                None => {
                    let code = &mut st.assistant.chrome_code;
                    ui.label(tl!("Pairing code from the MailCraft extension"));
                    let edit = ui.add(widgets::line_edit(code).password(true).char_limit(65));
                    ui.ctx().accesskit_node_builder(edit.id, |n| n.set_label(tl!("Pairing code from the MailCraft extension")));
                    if ui.add_enabled(!code.is_empty(), egui::Button::new(tl!("Connect"))).clicked() {
                        acts.push(Action::ConnectChromeTab(chat.id.clone(), mailcraft_engine::model::job::Secret(std::mem::take(code))));
                    }
                }
            }
        }
        if let Some(name) = selected.strip_prefix("mcp:")
            && let Some(error) = s.browser_mcp_error(name)
        {
            ui.label(error);
        }
    }
    if let Err(e) = asked {
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::Warning, t.warn);
            ui.label(RichText::new(e.to_string()).small().color(t.dim));
        });
    }
}

/// The models to pick from: the one chat work goes to (""), then each set up. The one picked.
fn pick_model(s: &Session, ui: &mut Ui, named: &Option<String>) -> Option<String> {
    let mut picked = None;
    if ui.selectable_label(named.is_none(), tl!("Default model")).clicked() {
        picked = Some(String::new());
    }
    for p in &s.prefs.ai.profiles {
        let label = format!("{} · {}", p.name, where_it_is(p));
        if ui.selectable_label(named.as_deref() == Some(p.id.as_str()), label).clicked() {
            picked = Some(p.id.clone());
        }
    }
    picked
}

/// Where a model runs: on this computer or its network, or the cloud provider's server.
pub(crate) fn where_it_is(p: &AiProfile) -> String {
    let server = mailcraft_engine::ai_server(&p.endpoint.url);
    if p.local() { tf!("{model} at {server}", model = p.endpoint.model, server = server) } else { tf!("Cloud: {server}", server = server) }
}

/// A new chat: what it may be asked to begin with, about what's selected or open.
fn suggestions(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    ui.add_space(16.0);
    ui.label(
        RichText::new(tl!("Ask about your mail: it can find, read, sum up, answer and tidy it. Nothing changes until you approve it.")).color(t.dim),
    );
    ui.add_space(12.0);
    let selected: Vec<ContextItem> = s.selection.iter().map(|k| ContextItem::Message { id: k.to_id() }).collect();
    // Each sent as it reads, in the interface's language: the model answers in it.
    let mut ask = |ui: &mut Ui, icon: Icon, text: &str, items: Vec<ContextItem>| {
        if widgets::pill_button(ui, icon, text, &t).clicked() {
            let mut context = st.assistant.context.clone();
            context.extend(items.into_iter().filter(|i| !st.assistant.context.contains(i)));
            acts.push(composer::send(st, text, &context));
        }
        ui.add_space(6.0);
    };
    if !selected.is_empty() {
        ask(ui, Icon::ListBullet, tl!("Sum up the selected messages"), selected.clone());
    }
    if let [one] = selected.as_slice() {
        ask(ui, Icon::Reply, tl!("Write a reply to this message"), vec![one.clone()]);
    }
    ask(ui, Icon::Flag, tl!("What needs my attention today?"), Vec::new());
    ask(ui, Icon::Search, tl!("Find the mail I haven't answered"), Vec::new());
    skills(s, st, ui, acts);
}

/// The skills that are on, each beginning a chat with it, said in the window's language (the
/// model answers in it), about what's pointed at.
fn skills(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let on: Vec<_> = s.skills().iter().filter(|k| !k.off).collect();
    if on.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.label(RichText::new(tl!("Or begin with a skill")).color(t.dim));
    ui.add_space(6.0);
    for k in on {
        let name = crate::dialogs::skill_said(&k.name);
        let pill = widgets::pill_button(ui, Icon::Sparkle, name, &t);
        let pill = if k.about.is_empty() { pill } else { pill.on_hover_text(crate::dialogs::skill_said(&k.about)) };
        if pill.clicked() {
            acts.push(composer::begin(st, &k.name, name, &st.assistant.context));
        }
        ui.add_space(6.0);
    }
}
