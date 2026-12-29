//! A rule whose conditions the rule editor can't show: said in words in the Rules list and in
//! the editor, and kept as they were.

use super::*;

/// A rule whose conditions the editor can't show (nested, "not", or comparing otherwise than by
/// what a text contains) is said in words, in the list and in the editor, and saved with them as
/// they were when what the editor shows is changed.
#[test]
fn a_rule_the_editor_cant_show_is_said_and_kept() {
    use crate::dialogs::{RuleDo, RuleForm};
    use mailcraft_engine::model::organize::{Condition, Rule, RuleAction, TextOp};
    let filter = Condition::all(vec![
        Condition::from("printshop"),
        Condition::Any { of: vec![Condition::subject("receipt"), Condition::subject("invoice")] },
        Condition::Not { of: Box::new(Condition::Bulk) },
    ]);
    let rule = Rule {
        name: "Receipts".into(),
        enabled: true,
        account: None,
        filter: filter.clone(),
        actions: vec![RuleAction::Flag],
        stop: false,
        sent: false,
    };
    let mut f = RuleForm::from_rule(0, &rule);
    assert!(f.conditions_fixed());
    (f.action, f.target) = (RuleDo::MarkRead, String::new());
    let saved = f.to_rule().unwrap();
    assert_eq!((saved.filter, saved.actions), (filter, vec![RuleAction::MarkRead]));
    let starts = Rule { name: "Replies".into(), filter: Condition::Subject { value: "Re:".into(), op: TextOp::StartsWith }, ..rule.clone() };
    assert!(RuleForm::from_rule(1, &starts).conditions_fixed());
    // A question to MailCraft's AI is said, and kept as it is.
    let asks =
        Rule { name: "Contracts".into(), filter: Condition::all(vec![Condition::Asks { question: "Is it a contract?".into() }]), ..rule.clone() };
    let f = RuleForm::from_rule(2, &asks);
    assert!(f.conditions_fixed());
    assert_eq!(f.to_rule().map(|r| r.filter), Ok(asks.filter.clone()));

    let (mut a, _) = app("rules-said");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    // Mail to someone, said as "If it is sent to".
    let sent =
        Rule { name: "Sent".into(), filter: Condition::all(vec![Condition::To { value: "ana@".into(), op: TextOp::Contains }]), ..rule.clone() };
    a.session.rules = vec![rule, starts, asks, sent];
    let texts: Vec<String> = rules_drawn(&ctx, &mut a, "").into_iter().map(|(t, _)| t).collect();
    let said = "If it is from “printshop” and (has “receipt” in its subject or has “invoice” in its subject) and not (is list mail): flag";
    assert!(texts.iter().any(|t| *t == format!("Receipts{said}")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "RepliesIf it has a subject that starts with “Re:”: flag"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "ContractsIf it gets a yes from MailCraft's AI to “Is it a contract?”: flag"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "SentIf it is sent to “ana@”: flag"), "{texts:?}");
    a.ui.dialog = Some(Dialog::EditRule(Box::new(RuleForm::from_rule(0, &a.session.rules[0]))));
    // A frame for the dialog to settle: a window is sized before it's drawn.
    frame(&ctx, &mut a, vec![]);
    let words = said.trim_start_matches("If it ").trim_end_matches(": flag");
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 800.0));
    assert!(texts.iter().any(|t| t == words), "the editor says them: {texts:?}");
}
