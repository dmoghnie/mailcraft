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
        other => other,
    }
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
