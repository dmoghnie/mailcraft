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
pub(crate) mod agents;
mod browser;
mod composer;
mod draft_card;
mod facts;
mod markdown;
mod pickers;
mod plan;
mod reasoning;
mod switcher;
#[cfg(test)]
mod tests;
mod trail;
mod turns;
mod waiting;

pub(crate) use agents::account_said as agent_account_said;
pub(crate) use browser::ready as browser_ready;
#[cfg(test)]
pub(crate) use composer::short_tokens;
pub(crate) use pickers::where_it_is;
pub(crate) use turns::always::offer_said as allowed_offer_said;
pub(crate) use turns::always::why_said;
pub(crate) use turns::always::{accounts_said as allowed_accounts_said, action_said as allowed_action_said, source_said as allowed_source_said};
pub(crate) use turns::run_line;
#[cfg(test)]
#[cfg(test)]
pub(crate) use turns::step_said;
pub(crate) use turns::usage::more_lines as usage_more;
pub(crate) use turns::who::{Who, show as who_show};
pub(crate) use waiting::{Batch, Segment, ToDecision, count as decisions_count, listed_now as decisions_listed};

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
    /// The skill a new chat goes by, by name (none: none).
    pub(crate) skill: Option<String>,
    /// The Agents view is shown in place of the chat (fork issue 143), and what it holds.
    pub(crate) agents_open: bool,
    pub(crate) agents: agents::AgentsView,
    /// Jump to latest was pressed: the chat scrolls to its end (this offset) next frame.
    jump_to_latest: Option<f32>,
    /// The replies' trails seen working (by chat and first turn): each folds as it ends.
    trails_live: std::collections::HashSet<(String, usize)>,
    /// The expanded assistant has its rail of what waits for the person this frame, so the
    /// chat has no banner of it.
    rail: bool,
    /// What waits for the person, as the engine lists it (the review inbox, the cards' "Always
    /// allow this", Activity), and what the review inbox shows and has ticked.
    pub(crate) review: waiting::Review,
    pub(crate) picked: waiting::Picked,
    /// Which decision is selected in Waiting for you, and whether its row takes the keyboard.
    pub(crate) route: waiting::Route,
    /// The chat shown and how its reply stood last frame: what it comes to is said once.
    stood: Option<(String, composer::status::Stood)>,
    /// The proposal's card Waiting for you led to, by chat and call: its chat scrolls to it,
    /// once.
    pub(crate) card_shown: Option<(String, String)>,
    /// Delete all chats was pressed once: pressed again, they go.
    delete_all: bool,
    new_chat_alternate_browser: bool,
    new_browser_route: Option<String>,
    /// Memory is left out of the chat about to begin (the box's Memory switch, off).
    new_chat_memory_out: bool,
    /// Use Chrome here was pressed: the chat holding it, to move from once the person says so.
    chrome_move: Option<String>,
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
    /// What approving each open loop proposed in the chat shown would do, for its card.
    loop_starts: crate::panes::loops::start::Audiences,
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

    /// The person chose chat `next` (none: a new one): it's shown, in place of the Agents view.
    pub(crate) fn show_chat(&mut self, next: Option<String>) {
        self.agents_open = false;
        self.select_chat(next);
    }

    pub(crate) fn select_chat(&mut self, next: Option<String>) {
        self.history_open = false;
        if self.chat == next {
            return;
        }
        self.chrome_move = None;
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
            self.new_chat_memory_out = false;
            self.skill = None;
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
    st.assistant.rail = false;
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
    // Expanded with room to spare: what waits for the person, from every chat, in a rail beside
    // the chat (at its end, its left in a right-to-left interface).
    // With no model set up, where an outside AI agent asks: its requests are answered from
    // here all the same.
    let listed = !s.prefs.ai.profiles.is_empty() || waiting::agents_listed(st);
    st.assistant.rail = st.assistant.expanded && listed && ui.available_width() >= waiting::rail_room();
    if st.assistant.rail {
        let side = if crate::i18n::current().rtl() { egui::Panel::left("assistant-rail") } else { egui::Panel::right("assistant-rail") };
        let t = st.tokens;
        side.resizable(false)
            .exact_size(waiting::rail_width())
            .frame(egui::Frame::new().fill(t.chrome).stroke(egui::Stroke::new(1.0, t.border)))
            .show(ui, |ui| waiting::rail(s, st, ui, acts));
    }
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
    // The Agents view is there only where AI is on: a model added.
    if s.prefs.ai.profiles.is_empty() {
        st.assistant.agents_open = false;
    }
    egui::Frame::new().inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        let chat = st.assistant.chat.as_deref().and_then(|id| s.ai.assistant.chat(id));
        let opening = head(st, ui, chat, acts);
        if st.assistant.history_open {
            chats_menu(s, st, ui, acts, opening);
            return;
        }
        if s.prefs.ai.profiles.is_empty() {
            // What outside AI agents ask is answered here though no model is set up.
            if !st.assistant.rail {
                waiting::banner(s, st, ui, acts);
            }
            set_up(ui, &t, acts);
            return;
        }
        switcher::show(s, &mut st.assistant, ui);
        if !st.assistant.rail {
            waiting::banner(s, st, ui, acts);
        }
        // The narrow pane's Agents view, reached from the switcher, has no tabs.
        let expanded = st.assistant.expanded;
        if st.assistant.agents_open && !expanded {
            agents::show(s, st, ui, acts);
            return;
        }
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
            // A page shown, or quoted into the box: the chat's view, not the Agents view.
            if s.take_browser_reveal(&id) {
                st.assistant.agents_open = false;
                st.assistant.browser.open(s, &id, acts);
            }
            if let Some(quote) = s.take_browser_quote(&id) {
                st.assistant.agents_open = false;
                st.assistant.take_back(&serde_json::json!({"text":quote}));
                st.assistant.browser.select_chat_tab(&id);
            }
            let a = &mut st.assistant;
            a.browser.tabs(s, ui, &id, expanded.then_some(&mut a.agents_open), acts);
            if st.assistant.agents_open {
                agents::show(s, st, ui, acts);
                return;
            }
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
        } else if expanded {
            agents::tabs(ui, &mut st.assistant.agents_open);
            if st.assistant.agents_open {
                agents::show(s, st, ui, acts);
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
    st.assistant.loop_starts.keep_up(s, st.assistant.chat.clone().as_deref());
    let chat = st.assistant.chat.as_deref().and_then(|id| s.ai.assistant.chat(id));
    agents::of_chat(s, st, ui, chat);
    pickers::notices(s, st, ui, chat, acts);
    ui.add_space(4.0);
    // A helper's chat is read-only: the way back to the chat that started it, and no box.
    if let Some(c) = chat.filter(|c| c.helper.is_some()) {
        let t = st.tokens;
        turns::helpers::back(ui, s, &t, &mut st.assistant, c);
        composer::status::show(ui, s, &t, c, false, acts);
    } else {
        egui::Panel::bottom("assistant-box").frame(egui::Frame::new().inner_margin(Margin::symmetric(0, 6))).show(ui, |ui| {
            composer::show(s, st, ui, acts);
        });
    }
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
        let title = match chat {
            _ if st.assistant.agents_open => tl!("Agents").to_string(),
            Some(c) => c.title.clone(),
            None => tl!("New chat").to_string(),
        };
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
                st.assistant.show_chat(None);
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
    let total = s.assistant_history().listed().count();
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
                let name = switcher::chat_name(h);
                if widgets::tiny_icon_button_named(ui, Icon::Delete, &tf!("Delete {name}", name = &name), &st.tokens).clicked() {
                    acts.push(Action::Run("assistant.delete", json!({"chat": h.id})));
                    st.assistant.dismiss_history();
                }
                let on = st.assistant.chat.as_deref() == Some(h.id.as_str());
                // A locked chat can't be read here: listed to be deleted, not opened.
                let row = ui.add(egui::Button::selectable(on, &name).truncate()).on_hover_text(if h.locked { switcher::locked_why() } else { &name });
                ui.ctx().accesskit_node_builder(row.id, |node| node.set_label(&name));
                if on && opening {
                    row.request_focus();
                }
                if row.clicked() && !h.locked {
                    st.assistant.show_chat(Some(h.id.clone()));
                    st.assistant.history_open = false;
                    st.assistant.focus_chats = true;
                }
                if h.locked {
                    ui.small(tl!("Locked"));
                } else {
                    ui.small(crate::i18n::date(&mailcraft_engine::model::dates::when_text(h.updated, &s.clock)));
                }
                if let Some(origin) = h.automation_origin {
                    use mailcraft_engine::AutomationOrigin;
                    ui.small(match origin {
                        AutomationOrigin::Schedule => tl!("Schedule"),
                        AutomationOrigin::MailArrival => tl!("As mail arrives in the Inbox"),
                        AutomationOrigin::RunNow => tl!("Run now"),
                        AutomationOrigin::Loop => tl!("Open loop"),
                    });
                }
                if h.unread && !on {
                    ui.small(tl!("Unread"));
                }
                if h.waits_on_you == Some(true) {
                    ui.label(tl!("Needs your approval"));
                } else if s.ai.assistant.asking(&h.id).is_some() {
                    crate::progress::busy(ui, st.tokens.dim);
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

/// A new chat: what it may be asked to begin with, about what's selected or open.
fn suggestions(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    ui.add_space(16.0);
    ui.label(RichText::new(tl!("Ask about your mail: it can find, read, sum up, answer and tidy it")).color(t.dim));
    // What it may change unasked, as things are set: not a promise the rules make untrue.
    ui.label(RichText::new(waiting::new_chat_changes(s, st)).color(t.dim));
    // Where a reply may reach, folded: the rail says it beside the chat where there's room.
    if !st.assistant.rail {
        egui::CollapsingHeader::new(RichText::new(tl!("This chat")).small().color(t.dim)).id_salt("assistant-new-chat-facts").show(ui, |ui| {
            waiting::facts(s, st, ui);
        });
    }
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
