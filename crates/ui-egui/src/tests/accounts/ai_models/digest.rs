//! Whose mail the digest goes over, chosen beside its schedule in AI settings (fork issue 44):
//! only where there's more than one account; kept when the schedule changes.

use super::*;
use mailcraft_engine::DigestWhen;

/// The box is there with a second account, at Every account; an account picked from it is
/// saved, and kept when the schedule is changed after.
#[test]
fn the_digests_account_is_chosen_beside_its_schedule() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-digest-account", "automations");
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "llama3.2"}));
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Morning and evening") && !has(&texts, "Mail in the digest"), "one account, no choice: {texts:?}");

    let home =
        a.session.run("account.add", &json!({"email": "riley@home.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.take_jobs();
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Mail in the digest") && has(&texts, "Every account"), "{texts:?}");

    let boxed = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::ComboBox && n.label.as_deref() == Some("Mail in the digest"))
        .and_then(|n| n.centre())
        .expect("the box, named for a screen reader");
    crate::tests::click(&ctx, &mut a, boxed);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "riley@home.example");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.prefs.ai.digest_account.as_deref(), Some(home.as_str()), "picked");
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "riley@home.example"), "shown in the box");

    click_named(&ctx, &mut a, "Each morning");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.prefs.ai.digest, DigestWhen::Mornings);
    assert_eq!(a.session.prefs.ai.digest_account.as_deref(), Some(home.as_str()), "kept with the schedule");
}

/// Home's Digest has a drop-down with a second account: a digest of one account's mail, asked
/// for at once.
#[test]
fn homes_digest_asks_for_one_accounts_mail() {
    // Wide enough for the whole of Home's row, the Digest's arrow at its end.
    const WIDE: egui::Vec2 = egui::vec2(1600.0, 900.0);
    let _wide = crate::tests::windows::layout::Dressed::new(WIDE, "");
    let (mut a, _) = app("ai-home-digest-account");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "llama3.2"}));
    let home =
        a.session.run("account.add", &json!({"email": "riley@home.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.run("ai.allow", &json!({"account": home, "reach": "local"})).unwrap();
    a.session.take_jobs();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Digest of one account");
    frame(&ctx, &mut a, vec![]);
    // The menu's line, drawn over the folder pane's account of the same name.
    let drawn = crate::tests::drawn_text(&ctx, &mut a, WIDE);
    let at = drawn.into_iter().rev().find(|d| d.text == "riley@home.example").map(|d| d.rect.center());
    crate::tests::click(&ctx, &mut a, at.expect("the account in the menu"));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.digest().and_then(|d| d.account.as_deref()), Some(home.as_str()), "{:?}", a.session.digest());
}
