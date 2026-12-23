//! AI settings › Memory: the switch that lets MailCraft's AI remember, what waits for the
//! person's review (written during runs arriving mail started, and preferences learned from their
//! decisions) with Keep and Delete, everything it remembers to find, change and delete (with
//! Undo), the latest changes MailCraft's AI made with Undo, and Delete all memory, which asks
//! first. Nothing here is asked but that: what can be undone happens at once.

use super::*;
use crate::dialogs::{MemoryForm, memory_account_said, memory_kind_said};
use mailcraft_engine::memory::{Book, By, Change, Fact, Kind, Review, Scope};

/// The most memories listed at once, and the most recent changes.
const LISTED_MOST: usize = 100;
const CHANGES_SHOWN: usize = 20;
/// The longest a fact's text is shown in a change's line, in characters.
const CHANGE_TEXT_SHOWN: usize = 80;

/// The switch, the locked state, and Delete all memory.
pub(in crate::panes::backstage::options) fn memory(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let about = tl!("What MailCraft's AI keeps between chats: facts about your work, the people you deal with and how you like things done");
    card(ui, t, tl!("Memory"), Some(about), |ui| {
        let remember = Switch {
            label: tl!("Let MailCraft's AI remember"),
            about: Some(tl!(
                "It writes memories as it works, without asking. Each is listed here, to change, undo or delete. A memory from an account's mail goes only to a model that account's mail may go to"
            )),
            on: !s.prefs.ai.memory_off,
            cmd: "ai.memory",
        };
        switch_row(s, ui, t, true, remember, acts);
        if s.memory_shown_locked() {
            ui.add(egui::Label::new(RichText::new(locked_said()).color(t.warn)).wrap());
            return;
        }
        let held = s.memory_shown().is_some_and(|b| !b.facts.is_empty() || b.writing_style().is_some());
        let about = tl!("Everything it remembers, your writing style and the record of its changes. This can't be undone");
        setting(ui, t, false, tl!("Delete all memory"), Some(about), |ui| {
            if widgets::dialog_button(ui, widgets::ButtonKind::Danger, "Delete all…", t, held).clicked() {
                acts.push(Action::Dialog(Dialog::ClearMemory));
            }
        });
    });
}

/// Why memory can't be read here: sealed with a key this computer's keychain hasn't.
fn locked_said() -> &'static str {
    tl!("Memory is encrypted with a key this computer's keychain doesn't have. It opens only on the computer it was kept on.")
}

/// What waits for the person to keep or delete: none of it is given a model until it's kept.
pub(in crate::panes::backstage::options) fn to_review(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let Some(book) = s.memory_shown() else { return };
    let mut waiting: Vec<&Fact> = book.facts.values().filter(|f| f.review != Review::Kept).collect();
    if waiting.is_empty() {
        return;
    }
    waiting.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
    let about = tl!("Written during runs that arriving mail started, or learned from your decisions. None is used until you keep it");
    card(ui, t, tl!("To review"), Some(about), |ui| {
        for (i, fact) in waiting.into_iter().enumerate() {
            ui.push_id(&fact.id, |ui| {
                let said = said_of(s, fact);
                setting(ui, t, i == 0, &fact.text, Some(said.as_str()), |ui| {
                    if button(ui, &fact.text, tl!("Delete"), true).clicked() {
                        acts.push(Action::Run("memory.review", json!({"id": fact.id, "keep": false})));
                    }
                    if button(ui, &fact.text, tl!("Keep"), true).clicked() {
                        acts.push(Action::Run("memory.review", json!({"id": fact.id, "keep": true})));
                    }
                });
            });
        }
    });
}

/// What's looked for among the memories: words, and a kind.
#[derive(Clone, Default, PartialEq)]
struct Filters {
    query: String,
    kind: Option<Kind>,
}

impl Filters {
    /// The kept memories found, the latest changed first.
    fn found<'a>(&self, book: &'a Book) -> Vec<&'a Fact> {
        let words: Vec<String> = self.query.to_lowercase().split_whitespace().map(str::to_string).collect();
        let mut found: Vec<&Fact> = book
            .facts
            .values()
            .filter(|f| f.review == Review::Kept && self.kind.is_none_or(|k| f.kind == k))
            .filter(|f| {
                let text = format!("{} {}", f.text, f.scope.label()).to_lowercase();
                words.iter().all(|w| text.contains(w.as_str()))
            })
            .collect();
        found.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
        found
    }
}

/// Everything kept: found by its words and kind, each changed or deleted; and one added.
pub(in crate::panes::backstage::options) fn remembered(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let Some(book) = s.memory_shown() else { return };
    let about = tl!("Pinned ones are told to every chat; the others MailCraft's AI looks up when it needs them");
    card(ui, t, tl!("Memories"), Some(about), |ui| {
        let searching = finding(ui).is_some();
        let id = ui.make_persistent_id("memory-filters");
        let mut filters = ui.data(|d| d.get_temp::<Filters>(id)).unwrap_or_default();
        if !searching {
            filter_row(ui, &mut filters);
            ui.data_mut(|d| d.insert_temp(id, filters.clone()));
        }
        // A settings search finds memories by their words, as it finds settings.
        let found = if searching { Filters::default().found(book) } else { filters.found(book) };
        let any = book.facts.values().any(|f| f.review == Review::Kept);
        if !searching && found.is_empty() {
            let said = if any { tl!("No memory matches that") } else { tl!("Nothing remembered yet") };
            ui.add_space(8.0);
            ui.label(RichText::new(said).color(t.dim));
        }
        for (i, fact) in found.iter().take(LISTED_MOST).enumerate() {
            ui.push_id(&fact.id, |ui| row(s, t, ui, i == 0, fact, acts));
        }
        let more = found.len().saturating_sub(LISTED_MOST);
        if more > 0 && !searching {
            ui.label(RichText::new(tf!("{n} more: narrow what's looked for", n = more)).small().color(t.dim));
        }
        let about = tl!("Something for MailCraft's AI to keep in mind, in your own words");
        setting(ui, t, found.is_empty(), tl!("Add a memory"), Some(about), |ui| {
            if ui.button(tl!("Add…")).clicked() {
                acts.push(Action::Dialog(Dialog::Memory(Box::default())));
            }
        });
    });
}

/// The words looked for, and the kind.
fn filter_row(ui: &mut Ui, filters: &mut Filters) {
    ui.horizontal_wrapped(|ui| {
        let find = tl!("Find a memory");
        let field = ui.add(widgets::line_edit(&mut filters.query).hint_text(find).char_limit(160).desired_width(280.0));
        ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(find));
        let all = tl!("All kinds");
        let shown = filters.kind.map_or(all, memory_kind_said);
        let picked = egui::ComboBox::from_id_salt("memory-kind-filter").selected_text(shown).show_choices(ui, |ui| {
            ui.selectable_value(&mut filters.kind, None, all);
            for k in Kind::ALL {
                ui.selectable_value(&mut filters.kind, Some(k), memory_kind_said(k));
            }
        });
        let response = picked.response.accessible_name(tl!("Kind"));
        let kinds = [None, Some(Kind::Business), Some(Kind::Person), Some(Kind::Preference), Some(Kind::Commitment)];
        crate::drop_down::keys(ui, &response, &mut filters.kind, &kinds);
    });
}

/// A memory: its text, then what kind it is, what it's about, whose mail it came from, who
/// wrote it and when; pinned shown; changed or deleted (with Undo) from its buttons.
fn row(s: &Session, t: &Tokens, ui: &mut Ui, first: bool, fact: &Fact, acts: &mut Vec<Action>) {
    let said = said_of(s, fact);
    setting(ui, t, first, &fact.text, Some(said.as_str()), |ui| {
        if button(ui, &fact.text, tl!("Delete"), true).clicked() {
            acts.push(Action::Run("memory.delete", json!({"id": fact.id})));
        }
        if button(ui, &fact.text, tl!("Change…"), true).clicked() {
            acts.push(Action::Dialog(Dialog::Memory(Box::new(MemoryForm::of(fact)))));
        }
        if fact.pinned {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Pin, t.dim);
            let pinned = tl!("Pinned: told to every chat");
            widgets::named(ui, &resp, pinned, true, None);
            let _ = resp.on_hover_text(pinned);
        }
    });
}

/// A memory's line under its text: its kind, what it's about, the accounts whose mail it came
/// from, who wrote it and when it last changed.
pub(crate) fn said_of(s: &Session, fact: &Fact) -> String {
    let mut parts = vec![memory_kind_said(fact.kind).to_string(), scope_said(s, &fact.scope)];
    if !fact.sources.is_empty() {
        let names: Vec<String> = fact.sources.iter().map(|a| memory_account_said(s, a)).collect();
        parts.push(tf!("From the mail of {accounts}", accounts = names.join(", ")));
    }
    parts.push(by_said(&fact.by));
    parts.push(crate::i18n::date(&dates::when_text(fact.updated, &s.clock)));
    parts.join(" · ")
}

/// What a memory is about, as the person knows it.
fn scope_said(s: &Session, scope: &Scope) -> String {
    match scope {
        Scope::Global => tl!("Everything").to_string(),
        Scope::Account { id } => memory_account_said(s, id),
        Scope::Contact { address } => address.clone(),
        Scope::Deal { uid } => s.hub.deal(uid).map_or_else(|| tl!("A deal").to_string(), |d| d.title.clone()),
        Scope::Project { label } => tf!("Project “{name}”", name = label),
    }
}

/// Who wrote a memory, or last changed it.
fn by_said(by: &By) -> String {
    match by {
        By::Person => tl!("Written by you").to_string(),
        By::Assistant { .. } => tl!("Written by MailCraft's AI").to_string(),
        By::Automation { name, .. } => tf!("Written by the automation “{name}”", name = name),
        By::Learned => tl!("Learned from your decisions").to_string(),
    }
}

/// The latest changes MailCraft's AI made to memory, the newest first, each undone while the
/// memory is still as it left it.
pub(in crate::panes::backstage::options) fn changes(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let Some(book) = s.memory_shown() else { return };
    let made: Vec<&Change> = book.changes.iter().rev().filter(|c| c.by != By::Person).take(CHANGES_SHOWN).collect();
    if made.is_empty() {
        return;
    }
    let about = tl!("What MailCraft's AI remembered, changed or forgot lately, to undo");
    card(ui, t, tl!("Recent changes"), Some(about), |ui| {
        for (i, change) in made.into_iter().enumerate() {
            ui.push_id(change.seq, |ui| {
                let what = change_said(change);
                let when = format!("{} · {}", by_said(&change.by), crate::i18n::date(&dates::when_text(change.at, &s.clock)));
                let undoable = book.undoable(change);
                let about = if undoable { when } else { format!("{when} · {}", tl!("Changed since")) };
                setting(ui, t, i == 0, &what, Some(about.as_str()), |ui| {
                    if undoable && button(ui, &what, tl!("Undo"), true).clicked() {
                        acts.push(Action::Run("memory.undo", json!({"change": change.seq})));
                    }
                });
            });
        }
    });
}

/// What a change did, in a line.
fn change_said(change: &Change) -> String {
    let text = |f: &Option<Fact>| {
        let text = f.as_ref().map(|f| f.text.as_str()).unwrap_or_default();
        widgets::shorten(text, CHANGE_TEXT_SHOWN)
    };
    match (&change.before, &change.after) {
        (None, Some(_)) => tf!("Remembered “{text}”", text = text(&change.after)),
        (Some(_), Some(_)) => tf!("Changed “{text}”", text = text(&change.after)),
        _ => tf!("Forgot “{text}”", text = text(&change.before)),
    }
}
