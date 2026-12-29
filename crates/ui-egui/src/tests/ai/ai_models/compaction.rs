//! The share of a chat's room that it's compacted at, set in its model's dialog (fork issue
//! 145).

use super::*;

/// Its box hints the usual share and says what it does; what's typed is kept, a share it can't
/// take is refused with the dialog left open, and an empty box goes back to the usual.
#[test]
fn the_share_a_chat_is_compacted_at_is_set_on_a_model() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-compaction", "models");
    click_named(&ctx, &mut a, "Add…");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("the model's dialog: {:?}", a.ui.dialog) };
    (f.name, f.api, f.url, f.model) = ("Local".into(), AiApi::Ollama, "http://localhost:11434".into(), "qwen3".into());
    f.compact_at = "99".into();
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Compact a chat at, in percent of its room"), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("down to 30 points below") && t.ends_with("From 50 to 95.")), "{texts:?}");
    click_named(&ctx, &mut a, "Save");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("still open: {:?}", a.ui.dialog) };
    assert!(f.error.as_deref().is_some_and(|e| e.contains("compactAt")), "{:?}", f.error);
    f.compact_at = "70".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let p = a.session.prefs.ai.profiles[0].clone();
    assert_eq!((p.compact_at, p.compacts_at()), (Some(70), 70));
    let mut f = crate::dialogs::AiModelForm::of(&p);
    assert_eq!(f.compact_at, "70");
    f.compact_at = String::new();
    a.ui.dialog = Some(Dialog::AiModel(Box::new(f)));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    assert_eq!(a.session.prefs.ai.profiles[0].compacts_at(), 80);
}
