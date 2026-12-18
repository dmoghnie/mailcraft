//! Options' spending report (AI settings › Spending): what MailCraft's AI used and cost, today,
//! this month by day, or the months kept by month; by model and by feature. From the history
//! the engine keeps in `ai-usage.json` ([`mailcraft_engine::UsageReport`]).

use super::*;
use mailcraft_engine::model::dates;
use mailcraft_engine::{AiFeature, UsageRange, Used};

/// The ranges offered, in order.
const RANGES: [UsageRange; 3] = [UsageRange::Today, UsageRange::Month, UsageRange::Year];

fn range_said(r: UsageRange) -> &'static str {
    match r {
        UsageRange::Today => tl!("Today"),
        UsageRange::Month => tl!("This month"),
        UsageRange::Year => tl!("Last 13 months"),
    }
}

fn feature_said(f: AiFeature) -> &'static str {
    match f {
        AiFeature::Chat => tl!("Chats"),
        AiFeature::Automations => tl!("Automations"),
        AiFeature::Scripts => tl!("Scripts' questions"),
        AiFeature::Triage => tl!("Arriving mail"),
        AiFeature::SpamSweep => tl!("Spam check"),
        AiFeature::Rules => tl!("Rules"),
        AiFeature::Writing => tl!("Writing"),
        AiFeature::Reading => tl!("Summaries and translations"),
        AiFeature::Digest => tl!("Digest"),
        AiFeature::Meaning => tl!("Search by meaning"),
        AiFeature::Other => tl!("Other"),
    }
}

/// What was used, in a line: questions, tokens (from a cache), and cost where it's known.
fn used_said(u: &Used) -> String {
    let n = crate::i18n::number;
    let mut parts = vec![tf!("Questions: {n}", n = n(u.asks)), tf!("Tokens: {n}", n = n(u.tokens))];
    if u.cached > 0 {
        parts.push(tf!("From the server's cache: {n}", n = n(u.cached)));
    }
    if u.cost > 0 {
        parts.push(tf!("Cost: {cost}", cost = mailcraft_engine::money_said(u.cost)));
    }
    parts.join(" · ")
}

/// A day (`Month`'s) or a month (`Year`'s), as the report keys them, as the lists write it.
fn time_said(range: UsageRange, key: i64, clock: &dates::Clock) -> String {
    match range {
        UsageRange::Year => {
            let (y, m) = (key / 100, u32::try_from(key % 100).unwrap_or(1));
            crate::i18n::date(&format!("{} {y}", dates::month_short(m)))
        }
        _ => {
            let (y, m, d) = (key / 10_000, u32::try_from((key / 100) % 100).unwrap_or(1), u32::try_from(key % 100).unwrap_or(1));
            crate::i18n::date(&dates::day_short(dates::days_from_civil(y, m, d), clock))
        }
    }
}

pub(in crate::panes::backstage::options) fn report(s: &Session, t: &Tokens, ui: &mut Ui) {
    let about =
        tl!("What MailCraft's AI used and cost, by model, by what it was for and over time. Costs are counted only for models whose prices you gave");
    card(ui, t, tl!("What was used"), Some(about), |ui| {
        let id = egui::Id::unique("ai-spending-range");
        let mut chosen = ui.data_mut(|d| d.get_temp::<usize>(id)).unwrap_or(1).min(RANGES.len() - 1);
        // Three choices: segments (docs/interface.md).
        let options: Vec<&str> = RANGES.iter().map(|r| range_said(*r)).collect();
        if let Some(i) = widgets::segmented(ui, t, "ai-spending-range", &options, chosen) {
            chosen = i;
            ui.data_mut(|d| d.insert_temp(id, chosen));
        }
        let range = RANGES.get(chosen).copied().unwrap_or(UsageRange::Month);
        let r = s.ai_usage_report(range);
        if r.all.asks == 0 {
            ui.add_space(4.0);
            ui.label(RichText::new(tl!("Nothing used yet.")).color(t.faint).small());
            return;
        }
        setting(ui, t, true, tl!("In all"), Some(&used_said(&r.all)), |_| {});
        ui.label(RichText::new(tl!("By model")).color(t.dim));
        for (i, (profile, u)) in r.profiles.iter().enumerate() {
            let name = s.prefs.ai.profile(profile).map_or(tl!("A model taken off"), |p| p.name.as_str());
            setting(ui, t, i == 0, name, Some(&used_said(u)), |_| {});
        }
        ui.label(RichText::new(tl!("By what it was for")).color(t.dim));
        for (i, (feature, u)) in r.features.iter().enumerate() {
            setting(ui, t, i == 0, feature_said(*feature), Some(&used_said(u)), |_| {});
        }
        if range != UsageRange::Today {
            ui.label(RichText::new(if range == UsageRange::Year { tl!("By month") } else { tl!("By day") }).color(t.dim));
            for (i, (key, u)) in r.times.iter().rev().enumerate() {
                setting(ui, t, i == 0, &time_said(range, *key, &s.clock), Some(&used_said(u)), |_| {});
            }
        }
    });
}
