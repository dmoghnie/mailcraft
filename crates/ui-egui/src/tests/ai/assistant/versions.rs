//! A chat's versions in the pane: Edit puts what was said back in the box, and sending it answers
//! it again; ‹ › switches between the versions; Regenerate asks for the last answer again.

use super::*;

fn answered(a: &mut MailApp, chat: &str, text: &str) {
    let q = a.session.ai.assistant.asking(chat).expect("the chat waits on its model");
    a.session.apply(MailEvent::Ai {
        done: AiDone::Answered { id: q, answer: Some(mailcraft_engine::model::AiAnswer { text: text.into(), ..Default::default() }), error: None },
    });
}

#[test]
fn a_message_is_edited_and_its_versions_switched_from_the_pane() {
    let (mut a, ctx) = ready("assistant-versions");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What came in today?"}));
    let chat = a.ui.assistant.chat.clone().expect("the pane shows the chat begun");
    answered(&mut a, &chat, "Two messages.");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Edit");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.assistant.draft, "What came in today?", "back in the box");
    assert!(has(&texts(&ctx, &mut a), "Editing your message: the chat goes on from it again"));
    a.ui.assistant.draft = "What came in yesterday?".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Send");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.assistant.editing.is_none() && a.ui.assistant.draft.is_empty());
    answered(&mut a, &chat, "One message.");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "2/2") && has(&t, "One message.") && !has(&t, "Two messages."), "{t:?}");
    click_named(&ctx, &mut a, "Previous version");
    frame(&ctx, &mut a, vec![]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "1/2") && has(&t, "Two messages.") && !has(&t, "One message."), "{t:?}");
    click_named(&ctx, &mut a, "Regenerate");
    frame(&ctx, &mut a, vec![]);
    answered(&mut a, &chat, "Still two.");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Still two.") && has(&t, "2/2"), "{t:?}");
}
