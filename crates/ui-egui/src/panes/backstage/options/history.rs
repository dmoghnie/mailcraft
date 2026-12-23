//! Filter the retained records and page by the last visible sequence number.
use super::*;
use mailcraft_engine::{AI_LOG_KEPT, AiLogEntry};
use std::collections::VecDeque;

#[derive(Default, Clone)]
struct Filters {
    query: String,
    today: bool,
    boundaries: Vec<u64>,
}

impl Filters {
    fn page<'a>(&self, rows: &'a VecDeque<(u64, AiLogEntry)>, s: &Session) -> Vec<(u64, &'a AiLogEntry)> {
        let query = self.query.trim().to_lowercase();
        rows.iter()
            .rev()
            .filter(|(id, _)| self.boundaries.last().is_none_or(|before| id < before))
            .filter(|(_, e)| !self.today || s.clock.local_day(e.at) == s.clock.local_day(s.clock.now))
            .filter(|(_, e)| {
                query.is_empty()
                    || [&e.purpose, &e.outcome, &e.profile, &e.model, &e.server].iter().any(|s| s.to_lowercase().contains(&query))
                    || outcome(&e.outcome).to_lowercase().contains(&query)
                    || purpose(&e.purpose).to_lowercase().contains(&query)
            })
            .take(21)
            .map(|(id, e)| (*id, e))
            .collect()
    }
}

pub(super) fn outcome(code: &str) -> &str {
    match code {
        "read" => tl!("Looked, changed nothing"),
        "ran" => tl!("Ran"),
        "denied" => tl!("You didn't allow it"),
        "waiting" => tl!("Waiting"),
        "answered" => tl!("Answered"),
        "failed" => tl!("Failed"),
        "saved" => tl!("Saved"),
        other => other,
    }
}

/// What a question was for, as the record keeps it (`AI_PURPOSES`), in the window's language;
/// one MailCraft didn't name (an outside agent's) as it came.
pub(super) fn purpose(p: &str) -> String {
    let label = match p {
        "assistant" => tl!("Chat"),
        "assistant helper" => tl!("Chat helper"),
        "assistant pictures" => tl!("Pictures in a chat"),
        "assistant summary" => tl!("Chat summary"),
        "assistant script" => tl!("Scripts' questions"),
        "automation" => tl!("Automation"),
        "automation helper" => tl!("Automation helper"),
        "needs me" => tl!("Needs me"),
        "triage" => tl!("Arriving mail"),
        "spam check" => tl!("Spam check"),
        "spam check: likeness to Junk" => tl!("Spam check: likeness to Junk Email"),
        "writing a rule" => tl!("Writing a rule"),
        "a rule's question" => tl!("A rule's question"),
        "writing" => tl!("Writing"),
        "drafting a reply" => tl!("Drafting a reply"),
        "writing style" => tl!("Writing style"),
        "summary" => tl!("Summary"),
        "translation" => tl!("Translation"),
        "facts" => tl!("Facts in a message"),
        "attachment" => tl!("What's in a file"),
        "digest" => tl!("Digest"),
        "search by meaning" => tl!("Search by meaning"),
        "memory" => tl!("Memory"),
        "commitments" => tl!("Commitments"),
        "MCP tool" => tl!("MCP tool"),
        "web search" => tl!("Web search"),
        "web page" => tl!("Web page"),
        "script browser" => tl!("Script browser"),
        "chrome tab" => tl!("Chrome tab"),
        "chrome download" => tl!("Chrome download"),
        "chrome upload" => tl!("Chrome upload"),
        "save to folder" => tl!("Saved to a folder"),
        "index documents" => tl!("Indexed documents"),
        "file as message" => tl!("Filed as a message"),
        "script HTTP" => tl!("Script web request"),
        "test" => tl!("A test"),
        "question" => tl!("A question"),
        other => {
            return match other.strip_prefix("MCP sampling for ") {
                Some(server) => tf!("MCP sampling for {server}", server = server),
                None => other.to_string(),
            };
        }
    };
    label.to_string()
}

pub(super) fn show(s: &Session, ui: &mut Ui, agents: bool, mut row: impl FnMut(&mut Ui, usize, &AiLogEntry)) {
    let id = ui.make_persistent_id(("retained-history", agents));
    let mut filters = ui.data(|d| d.get_temp::<Filters>(id)).unwrap_or_default();
    ui.small(tf!("Keeps the latest {count} records", count = AI_LOG_KEPT));
    ui.horizontal_wrapped(|ui| {
        if ui.add(widgets::line_edit(&mut filters.query).hint_text(tl!("Filter")).char_limit(160)).changed() {
            filters.boundaries.clear();
        }
        if ui.checkbox(&mut filters.today, tl!("Today")).changed() {
            filters.boundaries.clear();
        }
    });
    let source = if agents { &s.ai.agent_history } else { &s.ai.log };
    let rows = filters.page(source, s);
    ui.horizontal(|ui| {
        if ui.add_enabled(!filters.boundaries.is_empty(), egui::Button::new(tl!("Previous"))).clicked() {
            filters.boundaries.pop();
        }
        if ui.add_enabled(rows.len() > 20, egui::Button::new(tl!("Next"))).clicked()
            && let Some((boundary, _)) = rows.get(19)
        {
            filters.boundaries.push(*boundary);
        }
    });
    if rows.is_empty() && (agents || !source.is_empty()) {
        ui.label(tl!("Nothing yet"));
    }
    for (index, (_, entry)) in rows.iter().take(20).enumerate() {
        row(ui, index, entry);
    }
    ui.data_mut(|d| d.insert_temp(id, filters));
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Every purpose the engine records a question with has a label of its own: shown as the
    /// record keeps it ("assistant pictures"), it stayed English in every language.
    #[test]
    fn every_purpose_has_a_label_in_the_windows_language() {
        // Looked up in the catalogs: in the pseudo-language, each comes back marked.
        crate::i18n::pseudo::set(true);
        let unlabelled: Vec<&str> = mailcraft_engine::AI_PURPOSES.into_iter().filter(|p| !purpose(p).starts_with('⟦')).collect();
        crate::i18n::pseudo::set(false);
        assert!(unlabelled.is_empty(), "no label: {unlabelled:?}");
        assert_eq!(purpose("MCP sampling for Files"), "MCP sampling for Files");
        assert_eq!(purpose("an agent's own"), "an agent's own");
        crate::i18n::set_current(crate::i18n::Lang::from_code("de").unwrap());
        let shown = purpose("assistant pictures");
        crate::i18n::set_current(crate::i18n::Lang::EN);
        assert_ne!(shown, "Pictures in a chat");
    }

    #[test]
    fn retained_activity_page_buttons_open_older_and_newer_records() {
        use crate::tests::*;
        let (mut a, _) = app("history-page-buttons");
        a.ui.backstage = Some(Backstage::new(Page::Ai(AiSection::Record)));
        for id in 1..=24 {
            a.session.ai.log.push_back((id, AiLogEntry { at: a.session.clock.now, purpose: format!("test-record-{id:02}"), ..Default::default() }));
        }
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let size = egui::vec2(1280.0, 900.0);
        assert!(has(&drawn_strings(&ctx, &mut a, size), "test-record-24"));
        click_named(&ctx, &mut a, "Next");
        let older = drawn_strings(&ctx, &mut a, size);
        assert!(has(&older, "test-record-04"));
        assert!(!has(&older, "test-record-24"));
        click_named(&ctx, &mut a, "Previous");
        assert!(has(&drawn_strings(&ctx, &mut a, size), "test-record-24"));
    }

    #[test]
    fn retained_activity_filters_and_pagination_survive_new_arrivals() {
        let (app, _) = crate::tests::app("history-filter");
        let s = &app.session;
        let mut rows = VecDeque::new();
        for id in 1..=44 {
            rows.push_back((
                id,
                AiLogEntry {
                    at: s.clock.now,
                    purpose: "search_mail".into(),
                    outcome: if id % 2 == 0 { "failed" } else { "read" }.into(),
                    ..Default::default()
                },
            ));
        }
        rows.push_back((45, AiLogEntry { at: s.clock.now - 86400, purpose: "search_mail".into(), outcome: "failed".into(), ..Default::default() }));
        let mut filter = Filters { query: "failed".into(), today: true, ..Default::default() };
        let first = filter.page(&rows, s);
        assert_eq!(first.len(), 21);
        assert_eq!(first[0].0, 44);
        filter.boundaries.push(first[19].0);
        rows.push_back((46, AiLogEntry { at: s.clock.now, purpose: "search_mail".into(), outcome: "failed".into(), ..Default::default() }));
        assert_eq!(filter.page(&rows, s).into_iter().map(|(id, _)| id).collect::<Vec<_>>(), [4, 2]);
        filter.query = "no match".into();
        assert!(filter.page(&rows, s).is_empty());
    }
}
