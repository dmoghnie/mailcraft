//! File › Options: the app's settings, a card per subject.

use super::*;

/// MailCraft's own colour, the accent when none is chosen ([`theme::APP_COLOR`]).
const APP_RGB: [u8; 3] = [theme::APP_COLOR.r(), theme::APP_COLOR.g(), theme::APP_COLOR.b()];

mod agents;
mod ai;
pub(crate) use ai::memory_said_of;
mod automations;
pub(crate) use automations::{missed_said, when_said};
mod backups;
pub(super) use backups::{
    about as backups_about, now_button as backup_now_button, restore_about, restore_button, restore_waiting, said_under as backup_said_under,
};
mod calendar;
pub(crate) use calendar::utc_text;
mod directories;
mod general;
mod history;
mod inbox;
mod mail;
mod safety;
mod spam_check;
pub(super) use agents::{LogView as AgentsLog, log as agents_log};

/// The parts of Options, each a page of its own under it in the rail (one page of thirteen cards
/// ran seven screens or more, with no way to a part but scrolling).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    Mail,
    Calendar,
    DataFiles,
    Safety,
    Ai,
    Agents,
}

impl Section {
    pub const ALL: [Section; 7] =
        [Section::General, Section::Mail, Section::Calendar, Section::DataFiles, Section::Safety, Section::Ai, Section::Agents];

    pub fn label(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Mail => "Mail",
            Section::Calendar => "Calendar",
            Section::DataFiles => "Data files",
            Section::Safety => "Privacy and safety",
            Section::Ai => "AI",
            Section::Agents => "AI agents",
        }
    }
}

pub use mailcraft_engine::AiSection;

fn ai_cards(section: AiSection) -> &'static [Card] {
    match section {
        AiSection::Models => &[|s, st, ui, acts| ai::models(s, &st.tokens, ui, acts)],
        AiSection::Tasks => &[|s, st, ui, acts| ai::tasks(s, &st.tokens, ui, acts)],
        AiSection::Accounts => &[|s, st, ui, acts| ai::accounts(s, &st.tokens, ui, acts)],
        AiSection::Spending => &[|s, st, ui, acts| ai::budgets(s, &st.tokens, ui, acts), |s, st, ui, _| ai::spending_report(s, &st.tokens, ui)],
        AiSection::Assistant => &[
            |s, st, ui, acts| ai::assistant(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::instructions(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::skills(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::scripts(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::servers(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::web(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::secrets(s, &st.tokens, ui, acts),
        ],
        AiSection::Memory => &[
            |s, st, ui, acts| ai::memory(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::memory_to_review(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::memories(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::memory_changes(s, &st.tokens, ui, acts),
        ],
        AiSection::Automations => &[
            |s, st, ui, acts| ai::arriving(s, &st.tokens, ui, acts),
            |s, st, ui, acts| automations::automations(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::loops(s, &st.tokens, ui, acts),
        ],
        AiSection::Allowed => &[
            |s, st, ui, acts| ai::allowed(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::allowed_rules(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::chrome(s, &st.tokens, ui, acts),
            |s, st, ui, acts| ai::folders(s, &st.tokens, ui, acts),
        ],
        AiSection::Library => &[|s, st, ui, acts| ai::library(s, &st.tokens, ui, acts)],
        AiSection::Record => &[|s, st, ui, _| ai::record(s, &st.tokens, ui), |s, st, ui, acts| ai::replies(s, &st.tokens, ui, acts)],
    }
}

/// Where the MCP servers card is among the Assistant section's cards ([`ai_cards`]).
const MCP_SERVERS_CARD: usize = 4;

impl Backstage {
    /// AI settings at the MCP servers card: where a chat's MCP browser that's unavailable is
    /// turned on, listed again or changed.
    pub fn mcp_servers() -> Backstage {
        let opened = Some((MCP_SERVERS_CARD, tl!("MCP servers").to_lowercase()));
        Backstage { opened_card: opened, ..Backstage::new(Page::Ai(AiSection::Assistant)) }
    }
}

/// A card of Options.
type Card = fn(&Session, &UiState, &mut Ui, &mut Vec<Action>);

/// Each section's cards, in order.
fn cards(section: Section) -> &'static [Card] {
    match section {
        Section::General => &[|s, st, ui, acts| general::general(s, st, ui, acts)],
        Section::Mail => &[
            |s, st, ui, acts| mail::reading(s, &st.tokens, ui, acts),
            |s, st, ui, acts| inbox::inbox(s, &st.tokens, ui, acts),
            |s, st, ui, acts| mail::checking(s, &st.tokens, ui, acts),
            |s, st, ui, acts| mail::receipts(s, &st.tokens, ui, acts),
            |s, st, ui, acts| mail::kept(s, &st.tokens, ui, acts),
            |s, st, ui, acts| directories::directories(s, &st.tokens, ui, acts),
        ],
        Section::Calendar => {
            &[|s, st, ui, acts| calendar::calendar(s, &st.tokens, ui, acts), |s, st, ui, acts| super::meetings::meetings(s, st, ui, acts)]
        }
        Section::DataFiles => &[|s, st, ui, acts| general::data_files(s, st, ui, acts), |s, st, ui, acts| backups::backups(s, st, ui, acts)],
        Section::Safety => &[
            |s, st, ui, acts| safety::safety(s, &st.tokens, ui, acts),
            |s, st, ui, acts| safety::senders(s, &st.tokens, ui, acts),
            |s, st, ui, acts| safety::privacy(s, &st.tokens, ui, acts),
        ],
        Section::Ai => &[|_, st, ui, acts| {
            setting(ui, &st.tokens, true, tl!("AI"), None, |ui| {
                if ui.link(tl!("AI settings")).clicked() {
                    acts.push(Action::Run("ui.aiSettings", json!({})));
                }
            });
        }],
        Section::Agents => &[|s, st, ui, acts| agents::agents(s, st, ui, acts)],
    }
}

/// What's being looked for among the settings (lower case), while a search is typed.
fn finding(ui: &Ui) -> Option<String> {
    ui.data(|d| d.get_temp::<String>(find_id())).filter(|q| !q.is_empty())
}

fn find_id() -> egui::Id {
    egui::Id::unique("options-find")
}

/// How many settings a search matched, as a card is drawn.
fn found_id() -> egui::Id {
    egui::Id::unique("options-found")
}

pub(super) fn options(s: &Session, st: &UiState, ui: &mut Ui, b: &mut Backstage, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let (section, title, current) = match b.page {
        Page::Ai(section) => (section.label(), "AI settings", ai_cards(section)),
        _ => (b.section.label(), "Options", cards(b.section)),
    };
    let find = &mut b.find;
    heading(ui, &t, if find.trim().is_empty() { section } else { title });
    ui.set_max_width(ui.available_width().min(760.0));
    // A setting found by its name or what it does, in any section.
    ui.add(crate::widgets::line_edit(find).hint_text(tl!("Find a setting")).desired_width(320.0));
    ui.add_space(12.0);
    let query = find.trim().to_lowercase();
    ui.data_mut(|d| d.insert_temp(find_id(), query.clone()));
    if query.is_empty() {
        let opened = b.opened_card.take();
        for (index, card) in current.iter().enumerate() {
            if let Some((_, query)) = opened.as_ref().filter(|(selected, _)| *selected == index) {
                ui.data_mut(|d| d.insert_temp(scroll_to_setting_id(), query.clone()));
            }
            card(s, st, ui, acts);
            ui.data_mut(|d| d.remove::<String>(scroll_to_setting_id()));
        }
        return;
    }
    // Searching: each card that has a setting found, with only those settings (counted in a pass
    // that draws nothing first).
    let mut any = false;
    let file_sections = Section::ALL.into_iter().map(|section| (Page::Options, section, section.label(), cards(section)));
    let assistant_sections = AiSection::ALL.into_iter().map(|section| (Page::Ai(section), b.section, section.label(), ai_cards(section)));
    let mut opened = None;
    for (page, section, label, section_cards) in file_sections.chain(assistant_sections) {
        for (index, card) in section_cards.iter().enumerate() {
            ui.data_mut(|d| d.insert_temp(found_id(), 0usize));
            // Measuring a card must not reserve space above the visible results.
            let mut probe = ui.new_child(egui::UiBuilder::new().invisible().sizing_pass());
            card(s, st, &mut probe, &mut Vec::new());
            if ui.data(|d| d.get_temp::<usize>(found_id())).unwrap_or(0) == 0 {
                continue;
            }
            any = true;
            let parent = if page == Page::Options { tl!("Options") } else { tl!("AI settings") };
            if ui.link(format!("{parent} › {}", tl!(label))).clicked() {
                opened = Some((page, section, index));
            }
            card(s, st, ui, acts);
        }
    }
    if let Some((page, section, index)) = opened {
        b.page = page;
        b.section = section;
        b.opened_card = Some((index, query.clone()));
        b.find.clear();
    }
    if !any {
        ui.label(RichText::new(tl!("No setting matches that.")).color(t.dim));
    }
    ui.data_mut(|d| d.remove::<String>(find_id()));
}

fn scroll_to_setting_id() -> egui::Id {
    egui::Id::unique("options-scroll-to-setting")
}

/// A card can be reached by the translated heading the person sees, even when it has no rows.
pub(super) fn match_card_title(ui: &mut Ui, title: &str) {
    if finding(ui).is_some_and(|query| title.to_lowercase().contains(&query)) {
        ui.data_mut(|d| *d.get_temp_mut_or_default::<usize>(found_id()) += 1);
    }
    if ui.data(|d| d.get_temp::<String>(scroll_to_setting_id())).is_some_and(|query| title.to_lowercase().contains(&query)) {
        ui.scroll_to_cursor(Some(egui::Align::TOP));
        ui.data_mut(|d| d.remove::<String>(scroll_to_setting_id()));
    }
}

/// One setting of a card, one per row, by its name and the line about it (in the rows Info and
/// Open & Export draw too).
fn setting(ui: &mut Ui, t: &Tokens, first: bool, label: &str, about: Option<&str>, control: impl FnOnce(&mut Ui)) {
    let matches = |q: &str| label.to_lowercase().contains(q) || about.is_some_and(|a| a.to_lowercase().contains(q));
    // While a search is typed: only the settings it finds, by their name or what they do.
    if let Some(q) = finding(ui) {
        if !matches(&q) {
            return;
        }
        ui.data_mut(|d| *d.get_temp_mut_or_default::<usize>(found_id()) += 1);
    }
    if ui.data(|d| d.get_temp::<String>(scroll_to_setting_id())).is_some_and(|q| matches(&q)) {
        ui.scroll_to_cursor(Some(egui::Align::TOP));
        ui.data_mut(|d| d.remove::<String>(scroll_to_setting_id()));
    }
    setting_row(ui, t, first, name(t, label), about.map(|a| note(t, a)), control);
}

/// [`setting`], for one the command `cmd` changes: its controls greyed out, and said, while the
/// organisation has it locked (issue #245; the command would be refused anyway).
fn setting_by(s: &Session, cmd: &str, ui: &mut Ui, t: &Tokens, first: bool, label: &str, about: Option<&str>, control: impl FnOnce(&mut Ui)) {
    setting_held(s.command_locked(cmd).is_some(), ui, t, first, label, about, control);
}

/// [`setting`], its controls greyed out and said to be the organisation's when `locked`.
fn setting_held(locked: bool, ui: &mut Ui, t: &Tokens, first: bool, label: &str, about: Option<&str>, control: impl FnOnce(&mut Ui)) {
    if !locked {
        setting(ui, t, first, label, about, control);
        return;
    }
    let locked = tl!("Set by your organisation");
    let said = about.map_or_else(|| locked.to_string(), |a| format!("{a} · {locked}"));
    setting(ui, t, first, label, Some(&said), |ui| {
        ui.add_enabled_ui(false, control);
    });
}

/// A setting that is a switch: its name, also the switch's to a screen reader; the line about
/// it; whether it's on; the command told whether it's turned on.
struct Switch<'a> {
    label: &'a str,
    about: Option<&'a str>,
    on: bool,
    cmd: &'static str,
}

/// A setting that is a switch, its name given once.
fn switch_row(s: &Session, ui: &mut Ui, t: &Tokens, first: bool, w: Switch<'_>, acts: &mut Vec<Action>) {
    let Switch { label, about, on, cmd } = w;
    setting_by(s, cmd, ui, t, first, label, about, |ui| {
        let mut v = on;
        if widgets::switch(ui, t, &mut v, label).changed() {
            acts.push(Action::Run(cmd, json!({"on": v})));
        }
    });
}

/// How wide the accent's picker of any colour is.
const ACCENT_PICKER_W: f32 = 240.0;

/// The accent colours as swatches (MailCraft's teal first), then any colour with a picker.
fn accent_choice(ui: &mut Ui, t: &Tokens, current: &str, acts: &mut Vec<Action>) {
    let names = [
        ("teal", tl!("Teal")),
        ("blue", tl!("Blue")),
        ("indigo", tl!("Indigo")),
        ("violet", tl!("Violet")),
        ("rose", tl!("Rose")),
        ("red", tl!("Red")),
        ("orange", tl!("Orange")),
        ("green", tl!("Green")),
    ];
    // The row is laid out from its end: the swatches go in the other way round, so teal reads
    // first (and the picker last).
    let from_end = ui.layout().prefer_right_to_left() != crate::i18n::current().rtl();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let picker = |ui: &mut Ui, acts: &mut Vec<Action>| {
            // Any colour: what's chosen now, or the accent in use, to start from.
            // A round swatch like the others, ringed only when it's the one chosen; a "+" on
            // it while it isn't (a block in the accent's colour read as a second chosen swatch).
            let rgb = mailcraft_engine::accent_rgb(current).unwrap_or(APP_RGB);
            let mine = current.starts_with('#');
            let (rect, r) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
            widgets::named(ui, &r, tl!("Any colour"), true, Some(mine));
            if mine {
                ui.painter().circle_stroke(rect.center(), 11.5, egui::Stroke::new(2.0, t.text));
                ui.painter().circle_filled(rect.center(), 8.5, egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            } else {
                ui.painter().circle_stroke(rect.center(), 8.5, egui::Stroke::new(1.0, if r.hovered() { t.text } else { t.dim }));
                let c = rect.center();
                let ink = egui::Stroke::new(1.5, t.dim);
                ui.painter().line_segment([c - vec2(4.0, 0.0), c + vec2(4.0, 0.0)], ink);
                ui.painter().line_segment([c - vec2(0.0, 4.0), c + vec2(0.0, 4.0)], ink);
            }
            let r = r.on_hover_text(tl!("Any colour"));
            crate::menus::drop_down(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                // MailCraft's own picker: egui's draws words and an emoji button no catalog
                // translates.
                ui.set_width(ACCENT_PICKER_W);
                let mut c = rgb;
                if widgets::colour_picker(ui, t, &mut c) {
                    acts.push(Action::Run("view.accent", json!({"color": format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])})));
                }
            });
        };
        if from_end {
            picker(ui, acts);
            ui.add_space(8.0);
        }
        let ordered: Vec<(&str, &str)> = if from_end { names.iter().rev().copied().collect() } else { names.to_vec() };
        for (code, label) in ordered {
            let rgb = mailcraft_engine::accent_rgb(code).unwrap_or(APP_RGB);
            let on = current == code || (code == "teal" && current.is_empty());
            let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
            widgets::named(ui, &resp, label, true, Some(on));
            let fill = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            if on {
                ui.painter().circle_stroke(rect.center(), 11.5, egui::Stroke::new(2.0, t.text));
            } else if resp.hovered() {
                ui.painter().circle_stroke(rect.center(), 11.5, egui::Stroke::new(1.0, t.border));
            }
            ui.painter().circle_filled(rect.center(), 8.5, fill);
            if resp.on_hover_text(label).clicked() && !on {
                acts.push(Action::Run("view.accent", json!({"color": code})));
            }
        }
        if !from_end {
            ui.add_space(8.0);
            picker(ui, acts);
        }
    });
}
