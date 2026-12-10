//! Gap 24: a rule on a header by its name, made in the rule editor (its name in a box of its
//! own), said in the Rules dialog, opened again as it was; never offered for an Exchange
//! server's rules.

use mailcraft_engine::model::organize::{Condition, Rule, RuleAction, TextOp};

use super::*;
use crate::dialogs::{RuleForm, RuleTest};

fn editing(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    for _ in 0..3 {
        let _ = drawn_strings(ctx, a, egui::vec2(1280.0, 900.0));
    }
    drawn_strings(ctx, a, egui::vec2(1280.0, 900.0))
}

#[test]
fn a_rule_on_a_header_is_made_in_the_editor() {
    let (mut a, _) = app("header-rule-editor");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.ui.dialog = Some(Dialog::rule_from("alerts@monitor.example", None));
    if let Some(Dialog::EditRule(f)) = a.ui.dialog.as_mut() {
        (f.test, f.text, f.name, f.run_now) = (RuleTest::HeaderContains, "Acme".into(), "Acme alerts".into(), false);
    }
    let shown = editing(&ctx, &mut a);
    assert!(has(&shown, "Header contains"), "{shown:?}");
    // No name, or one that isn't a header's: said, nothing saved.
    let rules = a.session.rules.len();
    for bad in ["", "X Mailer:"] {
        if let Some(Dialog::EditRule(f)) = a.ui.dialog.as_mut() {
            f.header = bad.into();
        }
        click_named(&ctx, &mut a, "Save");
        let Some(Dialog::EditRule(f)) = a.ui.dialog.as_ref() else { panic!("still open") };
        assert!(f.error.as_deref().is_some_and(|e| e.contains("header's name")), "{:?}", f.error);
        assert_eq!(a.session.rules.len(), rules);
    }
    if let Some(Dialog::EditRule(f)) = a.ui.dialog.as_mut() {
        f.header = " X-Mailer ".into();
    }
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let r = a.session.rules.last().cloned().expect("a rule");
    let want = Condition::Header { name: "X-Mailer".into(), value: "Acme".into(), op: TextOp::Contains };
    assert_eq!(r.filter, Condition::all(vec![want]));
    a.ui.dialog = Some(Dialog::Rules);
    let shown = editing(&ctx, &mut a);
    assert!(shown.iter().any(|t| t.contains("the header X-Mailer") && t.contains("Acme")), "{shown:?}");
}

/// Each header test opens in the editor as it is, and is saved again the same; an Exchange
/// server's rules can't look at one header, so none is offered for them.
#[test]
fn header_rules_open_as_they_are() {
    let rule = |filter: Condition| Rule {
        name: "Mailer".into(),
        enabled: true,
        account: None,
        filter: Condition::all(vec![filter]),
        actions: vec![RuleAction::MarkRead],
        stop: false,
        sent: false,
    };
    let is = rule(Condition::Header { name: "X-Mailer".into(), value: "Acme 2".into(), op: TextOp::Is });
    let f = RuleForm::from_rule(0, &is);
    assert_eq!((f.test, f.text.as_str(), f.header.as_str()), (RuleTest::HeaderIs, "Acme 2", "X-Mailer"));
    assert_eq!(f.to_rule().unwrap(), is);
    let there = rule(Condition::HeaderExists { name: "X-Spam-Flag".into() });
    let mut f = RuleForm::from_rule(0, &there);
    assert_eq!((f.test, f.header.as_str()), (RuleTest::HeaderExists, "X-Spam-Flag"));
    assert_eq!(f.to_rule().unwrap(), there);
    f.header = "X-Other".into();
    assert_eq!(f.to_rule().unwrap().filter, Condition::all(vec![Condition::HeaderExists { name: "X-Other".into() }]));
    assert!(RuleTest::ALL.iter().filter(|t| t.needs_header()).all(|t| !t.on_server()));
}
