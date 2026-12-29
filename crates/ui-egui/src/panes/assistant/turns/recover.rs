//! What the chat says once its reply is no longer going (fork issue 191), as the engine's
//! `chat_standing` has it: the cap that stopped it (a limit of one reply, or its model's own
//! budget) with what's allowed then; what the reply read and changed before that, and what's
//! left of its plan; that an answer it had begun is kept; and one thing to do, named by what
//! failed: **Retry answer** (saying which model is asked, and that what was changed stays),
//! **Run automation again**, or **Check sending status** where a send's outcome isn't known,
//! which comes before anything else is asked.

use egui::{RichText, Ui};
use mailcraft_engine::{BudgetUsed, Chat, ChatStanding, Recover, ReplyDid, ReplyEnd, ReplyLimit, Session, money_said};
use serde_json::json;

use crate::theme::Tokens;
use crate::{Action, sizes};

/// The steps of a plan still to do named in the line, at most; the rest are counted.
const LEFT_SHOWN: usize = 3;

/// The cap that stopped it, said: nothing for a reply the person stopped, one whose question
/// failed (the chat says why over this), or one that isn't stopped.
fn cap_said(end: &ReplyEnd) -> Option<String> {
    let n = crate::i18n::number;
    Some(match end {
        ReplyEnd::Limit { limit: ReplyLimit::Steps, cap } => tf!("It stopped at the {n} steps one reply may take", n = n(*cap)),
        ReplyEnd::Limit { limit: ReplyLimit::Tokens, cap } => tf!("It stopped at the {n} tokens one reply may read and write", n = n(*cap)),
        ReplyEnd::Limit { limit: ReplyLimit::Time, cap } if cap / 60 == 1 => tl!("It stopped at the 1 minute one reply may take").to_string(),
        ReplyEnd::Limit { limit: ReplyLimit::Time, cap } => tf!("It stopped at the {n} minutes one reply may take", n = n(cap / 60)),
        ReplyEnd::Limit { limit: ReplyLimit::Money, cap } => {
            tf!("It stopped at {money}, the most one reply may cost with its model", money = money_said(*cap))
        }
        ReplyEnd::Budget { model, budget: BudgetUsed::MonthTokens(cap), .. } => {
            tf!("{model} has used its {n} tokens for this month", model = model.as_str(), n = n(*cap))
        }
        ReplyEnd::Budget { model, budget: BudgetUsed::DayTokens(cap), .. } => {
            tf!("{model} has used its {n} tokens for today", model = model.as_str(), n = n(*cap))
        }
        ReplyEnd::Budget { model, budget: BudgetUsed::MonthSpend(cap), .. } => {
            tf!("{model} has spent its {money} for this month", model = model.as_str(), money = money_said(*cap))
        }
        ReplyEnd::Budget { model, budget: BudgetUsed::DaySpend(cap), .. } => {
            tf!("{model} has spent its {money} for today", model = model.as_str(), money = money_said(*cap))
        }
        ReplyEnd::Settled | ReplyEnd::Stopped | ReplyEnd::Failed => return None,
    })
}

/// What the reply did before it ended, in a line: its counts, then what's left of its plan.
fn did_said(did: &ReplyDid) -> Option<String> {
    if did.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    let mut count = |n: usize, said: fn(usize) -> String| {
        if n > 0 {
            parts.push(said(n));
        }
    };
    count(did.made.len(), |n| tf!("Changes made: {n}", n = n));
    count(did.undone, |n| tf!("Undone: {n}", n = n));
    count(did.read, |n| tf!("Read: {n}", n = n));
    count(did.failed.len(), |n| tf!("Failed: {n}", n = n));
    count(did.waiting, |n| tf!("Waiting for you: {n}", n = n));
    count(did.declined, |n| tf!("Declined: {n}", n = n));
    if !did.left.is_empty() {
        let named = did.left.iter().take(LEFT_SHOWN).map(String::as_str).collect::<Vec<_>>().join("; ");
        let more = did.left.len().saturating_sub(LEFT_SHOWN);
        let steps = if more > 0 { tf!("{names} and {n} more", names = named, n = more) } else { named };
        parts.push(tf!("Still to do: {steps}", steps = steps));
    }
    Some(tf!("So far in this reply: {what}", what = parts.join(" · ")))
}

/// A model as a button's line names it: its name and where it runs.
fn model_said(s: &Session, profile: &str) -> String {
    match s.prefs.ai.profile(profile) {
        Some(p) => format!("{} ({})", p.name, crate::panes::assistant::where_it_is(p)),
        None => profile.to_string(),
    }
}

/// Where `chat` stands and what can be done, under its last turn; nothing for one that answers,
/// waits on the person, or simply ended.
pub(in crate::panes::assistant) fn show(ui: &mut Ui, s: &Session, t: &Tokens, chat: &Chat, acts: &mut Vec<Action>) {
    let Some(ChatStanding { end, did, partial, recover }) = s.chat_standing(&chat.id) else { return };
    if end == ReplyEnd::Settled && recover == Recover::Nothing {
        return;
    }
    let line = |ui: &mut Ui, said: String, ink: egui::Color32| {
        ui.add(egui::Label::new(RichText::new(said).small().color(ink)).wrap());
    };
    ui.add_space(sizes::GAP_S / 2.0);
    if let Some(cap) = cap_said(&end) {
        line(ui, cap, t.text);
    }
    if end != ReplyEnd::Settled {
        if let Some(said) = did_said(&did) {
            line(ui, said, t.dim);
        }
        // Stopped as it came and asked again since: what came of it is a version to go back to,
        // by the arrows over the answer that took its place (once there is one).
        let reached = chat.forks.iter().any(|f| f.at < chat.turns.len() && f.versions.iter().any(|v| v.turns.last().is_some_and(|x| x.stopped)));
        if partial && reached {
            line(ui, tl!("The answer it had begun is kept: the arrows over the answer go back to it").to_string(), t.dim);
        }
    }
    match &recover {
        Recover::CheckSend { loop_id } => crate::panes::loops::unsettled::show(ui, t, loop_id, acts),
        Recover::RunAgain { automation } => {
            line(ui, tl!("Runs the automation again from its start, in a run of its own").to_string(), t.dim);
            if ui.button(tl!("Run automation again")).clicked() {
                acts.push(Action::Run("automation.run", json!({"name": automation})));
            }
        }
        Recover::RetryAnswer { profile } => {
            let said = tf!("Asks {model} again. What this reply already changed stays as it is", model = model_said(s, profile));
            line(ui, said, t.dim);
            if ui.button(tl!("Retry answer")).clicked() {
                acts.push(Action::Run("assistant.retry", json!({"chat": chat.id})));
            }
        }
        Recover::Nothing => allowed(ui, s, t, chat, &end, acts),
    }
}

/// What's allowed once a cap stopped it and its model can't simply be asked again: for a limit
/// of one reply, what to say next; for its model's budget, the model it may go to instead, with
/// where that one runs, and where its limits are changed.
fn allowed(ui: &mut Ui, s: &Session, t: &Tokens, chat: &Chat, end: &ReplyEnd, acts: &mut Vec<Action>) {
    match end {
        ReplyEnd::Limit { .. } => {
            let said = tl!("Say what to do next to go on from here, or ask for a smaller part of it");
            ui.add(egui::Label::new(RichText::new(said).small().color(t.dim)).wrap());
        }
        ReplyEnd::Budget { fallback, .. } => {
            ui.horizontal_wrapped(|ui| {
                match fallback {
                    Some(profile) => {
                        let name = s.prefs.ai.profile(profile).map_or(profile.as_str(), |p| p.name.as_str());
                        let to = ui.button(tf!("Ask {model} instead", model = name)).on_hover_text(model_said(s, profile));
                        if to.clicked() {
                            acts.push(Action::Run("assistant.model", json!({"chat": chat.id, "profile": profile})));
                            if chat.can_ask_again() {
                                acts.push(Action::Run("assistant.retry", json!({"chat": chat.id})));
                            }
                        }
                    }
                    None => {
                        let said =
                            tl!("No model it falls back to may have this chat's mail: change its limits, or choose another model for this chat");
                        ui.add(egui::Label::new(RichText::new(said).small().color(t.dim)).wrap());
                    }
                }
                if ui.button(tl!("Change its limits")).clicked() {
                    acts.push(Action::Run("ui.aiSettings", json!({"section": "spending"})));
                }
            });
        }
        ReplyEnd::Settled | ReplyEnd::Stopped | ReplyEnd::Failed => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cap that stopped a reply is said by which it was, with its number; a reply the person
    /// stopped, or whose question failed, names none.
    #[test]
    fn the_cap_that_stopped_a_reply_is_said() {
        let limit = |limit, cap| cap_said(&ReplyEnd::Limit { limit, cap });
        assert_eq!(limit(ReplyLimit::Steps, 24).as_deref(), Some("It stopped at the 24 steps one reply may take"));
        assert_eq!(limit(ReplyLimit::Time, 600).as_deref(), Some("It stopped at the 10 minutes one reply may take"));
        assert_eq!(limit(ReplyLimit::Time, 60).as_deref(), Some("It stopped at the 1 minute one reply may take"), "one, said as one");
        assert!(limit(ReplyLimit::Tokens, 400_000).is_some_and(|said| said.contains("tokens one reply may read and write")));
        let budget = |budget| cap_said(&ReplyEnd::Budget { model: "Small".into(), budget, fallback: None });
        assert_eq!(budget(BudgetUsed::MonthTokens(100)).as_deref(), Some("Small has used its 100 tokens for this month"));
        assert_eq!(budget(BudgetUsed::DayTokens(100)).as_deref(), Some("Small has used its 100 tokens for today"));
        assert!(
            budget(BudgetUsed::MonthSpend(5_000_000))
                .is_some_and(|said| said.starts_with("Small has spent its ") && said.ends_with(" for this month"))
        );
        assert_eq!(cap_said(&ReplyEnd::Stopped), None);
        assert_eq!(cap_said(&ReplyEnd::Failed), None);
    }

    /// What a reply did before it ended is said by its counts, with what's left of its plan (the
    /// first few steps named); nothing of a reply that did nothing.
    #[test]
    fn what_a_reply_did_is_said_with_what_is_left() {
        assert_eq!(did_said(&ReplyDid::default()), None);
        let did = ReplyDid { made: vec!["k1".into(), "k2".into()], read: 3, failed: vec!["k3".into()], ..ReplyDid::default() };
        assert_eq!(did_said(&did).as_deref(), Some("So far in this reply: Changes made: 2 · Read: 3 · Failed: 1"));
        let left =
            ReplyDid { left: ["Sum them up", "File them", "Tell Dana", "Archive"].map(String::from).to_vec(), waiting: 1, ..ReplyDid::default() };
        assert_eq!(
            did_said(&left).as_deref(),
            Some("So far in this reply: Waiting for you: 1 · Still to do: Sum them up; File them; Tell Dana and 1 more")
        );
    }
}
