//! Filtering, ordering and inspecting the scripts kept in AI settings.

use super::*;

#[derive(Clone, Copy, Default, PartialEq)]
enum Order {
    #[default]
    Name,
    Pinned,
    Enabled,
    LastUse,
}

const MONTH: i64 = 30 * 86_400;

#[derive(Clone, Copy, Default, PartialEq)]
enum UseHistory {
    #[default]
    All,
    Recorded,
    Recent,
    Older,
    Unknown,
}

impl UseHistory {
    fn includes(self, last: Option<i64>, now: i64) -> bool {
        let boundary = now.saturating_sub(MONTH);
        match self {
            Self::All => true,
            Self::Recorded => last.is_some(),
            Self::Recent => last.is_some_and(|at| at >= boundary),
            Self::Older => last.is_some_and(|at| at < boundary),
            Self::Unknown => last.is_none(),
        }
    }
}

#[derive(Clone, Default, PartialEq)]
struct Filters {
    query: String,
    pinned: Option<bool>,
    enabled: Option<bool>,
    history: UseHistory,
    order: Order,
}

impl Filters {
    fn matches<'a>(&self, scripts: &'a [KeptScript], now: i64) -> Vec<&'a KeptScript> {
        let needle = self.query.trim().to_lowercase();
        let mut found: Vec<_> = scripts
            .iter()
            .filter(|s| {
                self.pinned.is_none_or(|v| v == s.pinned)
                    && self.enabled.is_none_or(|v| v != s.off)
                    && self.history.includes(s.last_use(), now)
                    && (needle.is_empty() || s.name.to_lowercase().contains(&needle) || s.about.to_lowercase().contains(&needle))
            })
            .collect();
        found.sort_by(|a, b| {
            match self.order {
                Order::Name => std::cmp::Ordering::Equal,
                Order::Pinned => b.pinned.cmp(&a.pinned),
                Order::Enabled => a.off.cmp(&b.off),
                Order::LastUse => b.last_use().cmp(&a.last_use()),
            }
            .then_with(|| a.name.cmp(&b.name))
        });
        found
    }
}

fn picker<T: Copy + PartialEq, const N: usize>(ui: &mut Ui, label: &str, value: &mut T, choices: &[(T, &str); N]) {
    ui.vertical(|ui| {
        ui.label(label);
        let selected = choices.iter().find(|(item, _)| item == value).map_or("", |(_, text)| *text);
        let response = egui::ComboBox::from_id_salt(label).selected_text(selected).show_choices(ui, |ui| {
            for &(item, text) in choices {
                ui.selectable_value(value, item, text);
            }
        });
        let response = response.response.accessible_name(label);
        crate::drop_down::keys(ui, &response, value, &choices.map(|(item, _)| item));
    });
}

pub(super) fn list(s: &Session, t: &Tokens, ui: &mut Ui, scripts: &[KeptScript], acts: &mut Vec<Action>) {
    // A settings search shows the scripts it finds (each row is a setting it matches or not),
    // without the library's own filter, pages and empty message, which it found nothing in.
    if finding(ui).is_some() {
        let mut found: Vec<&KeptScript> = scripts.iter().collect();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        for k in found {
            ui.push_id(&k.name, |ui| kept_script(s, t, ui, k, acts));
        }
        return;
    }
    let id = ui.make_persistent_id("saved-script-search");
    let (mut filters, mut page) = ui.data(|d| d.get_temp::<(Filters, usize)>(id)).unwrap_or_default();
    let previous = filters.clone();
    let filter = tl!("Filter");
    let field = ui.add(widgets::line_edit(&mut filters.query).hint_text(filter).char_limit(160));
    ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(filter));
    ui.horizontal_wrapped(|ui| {
        let all = (None, tl!("All"));
        picker(ui, tl!("Pinned"), &mut filters.pinned, &[all, (Some(true), tl!("Yes")), (Some(false), tl!("No"))]);
        picker(ui, tl!("Status"), &mut filters.enabled, &[all, (Some(true), tl!("On")), (Some(false), tl!("Off"))]);
        picker(
            ui,
            tl!("Last used"),
            &mut filters.history,
            &[
                (UseHistory::All, tl!("All")),
                (UseHistory::Recorded, tl!("Recorded")),
                (UseHistory::Recent, tl!("Last 30 days")),
                (UseHistory::Older, tl!("Over 30 days ago")),
                (UseHistory::Unknown, tl!("Not known")),
            ],
        );
        picker(
            ui,
            tl!("Sort by"),
            &mut filters.order,
            &[(Order::Name, tl!("Name")), (Order::LastUse, tl!("Last used")), (Order::Pinned, tl!("Pinned")), (Order::Enabled, tl!("Status"))],
        );
    });
    if filters != previous {
        page = 0;
    }
    let matches = filters.matches(scripts, s.clock.now);
    const PAGE_SIZE: usize = 20;
    let last = matches.len().saturating_sub(1) / PAGE_SIZE;
    page = page.min(last);
    if last > 0 {
        ui.horizontal(|ui| {
            if ui.add_enabled(page > 0, egui::Button::new(tl!("Previous"))).clicked() {
                page = page.saturating_sub(1);
            }
            ui.label(format!("{} / {}", page + 1, last + 1));
            if ui.add_enabled(page < last, egui::Button::new(tl!("Next"))).clicked() {
                page += 1;
            }
        });
    }
    if matches.is_empty() {
        ui.label(tl!("Nothing yet"));
    }
    for k in matches.into_iter().skip(page * PAGE_SIZE).take(PAGE_SIZE) {
        // Keep keyboard focus and expanded details attached to the script when rows move.
        ui.push_id(&k.name, |ui| kept_script(s, t, ui, k, acts));
    }
    ui.data_mut(|d| d.insert_temp(id, (filters, page)));
}

pub(super) fn evidence(ui: &mut Ui, k: &KeptScript, scripts: &[KeptScript]) {
    let unknown = tl!("Not known");
    use mailcraft_engine::ScriptCreator;
    let author = match k.creator {
        ScriptCreator::Person => tl!("Person"),
        ScriptCreator::MailCraft => tl!("MailCraft"),
        ScriptCreator::Assistant => tl!("Assistant"),
        ScriptCreator::Agent => tl!("Agent"),
        ScriptCreator::Unknown => unknown,
    };
    ui.label(format!("{} · {author}", tl!("Created by")));
    // A script kept from agents' draft names who wrote that draft and who reviewed it.
    if let Some(by) = &k.authorship {
        let who = crate::app::agent_who(by.author.session, &by.author.agent);
        ui.add(egui::Label::new(tf!("Written by {who}", who = who)).wrap());
        for review in &by.reviews {
            let who = crate::app::agent_who(review.reviewer.session, &review.reviewer.agent);
            let verdict = crate::app::verdict_words(&review.verdict);
            ui.add(egui::Label::new(tf!("Reviewed by {who}: {verdict}", who = who, verdict = verdict)).wrap());
        }
    }
    if let Some(chat) = k.origin_chat.as_deref().filter(|_| k.creator == ScriptCreator::Assistant) {
        ui.add(egui::Label::new(format!("{} · {chat}", tl!("Chat"))).wrap());
    }
    let callers: Vec<_> = scripts.iter().filter(|s| s.observed_helpers.contains(&k.name)).map(|s| s.name.as_str()).collect();
    let helpers: Vec<_> = k.observed_helpers.iter().map(String::as_str).collect();
    for (label, names) in [(tl!("Observed callers"), callers), (tl!("Observed helpers"), helpers)] {
        let names = names.join(", ");
        ui.add(egui::Label::new(format!("{label} · {}", if names.is_empty() { unknown } else { &names })).wrap());
    }
    let assessment = k.reviewed_outcome();
    let solved = assessment.map_or(unknown, |(solved, _, _)| if solved { tl!("Yes") } else { tl!("No") });
    let version = assessment.filter(|(_, _, current)| !current).map(|_| tl!("Previous version"));
    let mut outcome = format!("{} · {solved}", tl!("Task solved"));
    if let Some(version) = version {
        outcome.push_str(&format!(" ({version})"));
    }
    ui.label(outcome);
    if let Some((_, lesson, _)) = assessment.filter(|(_, lesson, _)| !lesson.is_empty()) {
        ui.add(egui::Label::new(format!("{} · {lesson}", tl!("Lesson"))).wrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_library_orders_and_filters_nested_and_unknown_use() {
        let make = |name: &str| KeptScript { name: name.to_owned(), about: "Description".into(), ..Default::default() };
        let scripts = [
            KeptScript { pinned: true, last_direct_use: Some(4), ..make("a") },
            KeptScript { pinned: true, off: true, last_direct_use: Some(2), last_nested_use: Some(5), ..make("b") },
            KeptScript { off: true, ..make("c") },
        ];
        let names = |f: Filters| f.matches(&scripts, MONTH + 5).into_iter().map(|s| s.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names(Filters { order: Order::LastUse, ..Default::default() }), ["b", "a", "c"]);
        assert_eq!(
            names(Filters {
                pinned: Some(true),
                enabled: Some(false),
                history: UseHistory::Recorded,
                query: "desCRIPTion".into(),
                ..Default::default()
            }),
            ["b"]
        );
        assert_eq!(names(Filters { history: UseHistory::Unknown, ..Default::default() }), ["c"]);
        assert_eq!(names(Filters { history: UseHistory::Recent, ..Default::default() }), ["b"]);
        assert_eq!(names(Filters { history: UseHistory::Older, ..Default::default() }), ["a"]);
        assert_eq!(names(Filters { enabled: Some(true), ..Default::default() }), ["a"]);
        assert_eq!(names(Filters { pinned: Some(false), ..Default::default() }), ["c"]);
    }
    #[test]
    fn a_script_kept_from_agents_names_its_writer_and_reviewers() {
        let kept: KeptScript = serde_json::from_value(json!({
            "name": "sum", "code": "1", "creator": "agent",
            "authorship": {"draft": 4, "author": {"session": 3, "agent": "Writer"},
                "reviews": [{"reviewer": {"session": 5, "agent": ""}, "verdict": "change", "notes": "Say how"}]}
        }))
        .unwrap();
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| evidence(ui, &kept, std::slice::from_ref(&kept)));
        out.textures_delta.clear();
        let texts = crate::tests::texts_in(&out.shapes).into_iter().map(|drawn| drawn.text).collect::<Vec<_>>();
        for text in ["Created by · Agent", "Written by Writer", "Reviewed by Session 5: Needs changes"] {
            assert!(crate::tests::has(&texts, text), "{texts:?}");
        }
    }

    #[test]
    fn script_library_keeps_the_lesson_with_the_reviewed_version() {
        let reviewed: KeptScript = serde_json::from_value(json!({
            "name": "report", "code": "2", "creator":"assistant", "originChat":"test-chat", "observedHelpers": ["lookup"],
            "assessment": {"at":1, "revision":"earlier", "solved":false, "lesson":"Check the returned date."}
        }))
        .unwrap();
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| evidence(ui, &reviewed, std::slice::from_ref(&reviewed)));
        out.textures_delta.clear();
        let texts = crate::tests::texts_in(&out.shapes).into_iter().map(|drawn| drawn.text).collect::<Vec<_>>();
        for text in [
            "Created by · Assistant",
            "Chat · test-chat",
            "Task solved · No (Previous version)",
            "Lesson · Check the returned date.",
            "Observed helpers · lookup",
        ] {
            assert!(crate::tests::has(&texts, text), "{texts:?}");
        }
    }
}
