//! What a reply used, a line each (fork issue 193): the model profile last asked and where it
//! is, the tokens it read and wrote, what they cost where its model's prices are known, how it
//! stands against what a reply may cost, how long it worked and how long it waited on the
//! person, and each time another model was asked in place of the one wanted, with why. The
//! engine sums it up ([`Session::run_usage`]): a helper's tokens and cost are in its parent's
//! reply already, which says so, and nothing here adds them again.
//!
//! Shown folded under a reply's steps (**Usage**), in the panel the context line beside Send
//! opens, with who is behind a change on its card, and in **How the replies went**: each a
//! fold or a button the keyboard opens.

use egui::{RichText, Ui};
use mailcraft_engine::{CapStatus, FallbackCause, ModelFallback, ReplyLimit, ReplyTrace, RunUsage, Session, ai_server, money_said};

use super::super::{pickers, reasoning};
use crate::i18n::number;
use crate::theme::Tokens;

/// The model profile last asked, by its name then and its model.
fn asked(used: &RunUsage) -> Option<String> {
    let named: Vec<&str> = [used.profile.as_str(), used.model.as_str()].into_iter().filter(|x| !x.is_empty()).collect();
    (!named.is_empty()).then(|| named.join(" · "))
}

/// Where that model is: as its profile says now while it's still at the server the record
/// kept (on this computer or its network, or a cloud provider's), else that server alone.
fn where_asked(s: &Session, used: &RunUsage) -> Option<String> {
    let profile = s.prefs.ai.profiles.iter().find(|p| p.name == used.profile && ai_server(&p.endpoint.url) == used.server);
    match profile {
        Some(p) => Some(pickers::where_it_is(p)),
        None => (!used.server.is_empty()).then(|| used.server.clone()),
    }
}

/// How it stands against what a reply may cost.
fn held(used: &RunUsage) -> String {
    match used.cap {
        CapStatus::Reached(ReplyLimit::Tokens) => tl!("Stopped: too many tokens").to_string(),
        CapStatus::Reached(ReplyLimit::Time) => tl!("Stopped: it took too long").to_string(),
        CapStatus::Reached(ReplyLimit::Money) => tl!("Stopped: it cost too much").to_string(),
        CapStatus::Reached(ReplyLimit::Steps) => tl!("Stopped: too many steps").to_string(),
        CapStatus::Within { most } => tf!("Limit for one reply: {cost}", cost = money_said(most)),
        CapStatus::OfParent => tl!("Held to the limits of the reply it works for").to_string(),
        CapStatus::NoCostCap => tl!("No cost limit for one reply").to_string(),
    }
}

/// Another model asked in place of the one wanted, and why.
fn fell_back(f: &ModelFallback) -> String {
    let (from, to) = (f.from.as_str(), f.to.as_str());
    match f.cause {
        FallbackCause::Failed => tf!("{from} failed: {to} was asked instead", from = from, to = to),
        FallbackCause::ContextFull => tf!("{from} couldn't take the chat in: {to} was asked instead", from = from, to = to),
        FallbackCause::OverBudget => tf!("{from} had used its budget: {to} was asked instead", from = from, to = to),
        FallbackCause::MailNotAllowed => tf!("{from} may not have this chat's mail: {to} was asked instead", from = from, to = to),
    }
}

/// What's said of a reply beyond its tokens and cost: where its model is, the helpers its
/// figures include, its limit, how long it waited on the person, and its fallbacks.
fn beyond(s: &Session, used: &RunUsage, counted: bool) -> Vec<String> {
    let mut out = Vec::new();
    out.extend(where_asked(s, used));
    if counted {
        out.push(format!("{} · {}", tf!("Tokens read: {n}", n = number(used.read)), tf!("Tokens written: {n}", n = number(used.written))));
        out.push(match used.cost {
            Some(c) => tf!("Cost: {cost}", cost = money_said(c)),
            None => tl!("Cost not known: no prices are set for this model").to_string(),
        });
    }
    match used.helpers {
        0 => {}
        1 => out.push(tl!("Includes its helper's tokens and cost").to_string()),
        n => out.push(tf!("Includes its {n} helpers' tokens and cost", n = n)),
    }
    out.push(held(used));
    if counted {
        out.push(tf!("Worked for {time}", time = reasoning::said(used.active)));
    }
    if used.waited > 0 {
        out.push(tf!("Waited for you for {time}", time = reasoning::said(used.waited)));
    }
    out.extend(used.fallbacks.iter().map(fell_back));
    out
}

/// Reply `r`'s usage, a line each, its model first.
pub(crate) fn lines(s: &Session, r: &ReplyTrace) -> Vec<String> {
    let used = s.run_usage(r);
    asked(&used).into_iter().chain(beyond(s, &used, true)).collect()
}

/// What **How the replies went** says of reply `r` beside its model, counts and cost, which it
/// lists itself.
pub(crate) fn more_lines(s: &Session, r: &ReplyTrace) -> Vec<String> {
    beyond(s, &s.run_usage(r), false)
}

/// The lines, small, each wrapped.
pub(in crate::panes::assistant) fn listed(ui: &mut Ui, t: &Tokens, lines: &[String]) {
    for line in lines {
        ui.add(egui::Label::new(RichText::new(line).small().color(t.dim)).wrap());
    }
}

/// Reply `r`'s usage folded under **Usage**: opened with the pointer or the keyboard, as any
/// fold.
pub(in crate::panes::assistant) fn fold(ui: &mut Ui, s: &Session, t: &Tokens, r: &ReplyTrace) {
    egui::CollapsingHeader::new(RichText::new(tl!("Usage")).small().color(t.dim))
        .id_salt(("assistant-usage", &r.chat, r.began))
        .show(ui, |ui| listed(ui, t, &lines(s, r)));
}
