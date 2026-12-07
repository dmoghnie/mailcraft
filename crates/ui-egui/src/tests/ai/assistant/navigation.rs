//! A chat can reveal the mail destination at every window width.
use super::*;

/// The classic ribbon scrolls horizontally at narrow widths. Activate its Ask AI control from
/// the keyboard so the test never clicks a clipped button outside the window.
fn ask_ai(ctx: &egui::Context, app: &mut MailApp, size: egui::Vec2) {
    use egui::accesskit::{Action as AxAction, ActionRequest, TreeId};
    let tree = sized_frame(ctx, app, size, vec![]).platform_output.accesskit_update.unwrap();
    let target_node = tree.nodes.iter().find(|(_, n)| n.label() == Some("Ask AI")).unwrap().0;
    frame(
        ctx,
        app,
        vec![egui::Event::AccessKitActionRequest(ActionRequest { action: AxAction::Focus, target_node, target_tree: TreeId::ROOT, data: None })],
    );
    frame(ctx, app, vec![]);
    frame(ctx, app, vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    frame(ctx, app, vec![]);
    assert!(app.ui.panes.iter().any(|(pane, _)| *pane == crate::Pane::Assistant));
}

#[test]
fn following_a_chat_mail_link_reveals_the_destination_and_keeps_the_draft() {
    for (width, docked) in [(800., false), (1500., true)] {
        let size = egui::vec2(width, 780.);
        let _dressed = windows::layout::Dressed::new(size, "en");
        let (mut app, ctx) = ready(&format!("assistant-mail-link-{width}"));
        let message = app.session.list.first().cloned().unwrap();
        app.run("list.select", json!({"key":message.key.to_id()}));
        ask_ai(&ctx, &mut app, size);
        click_named(&ctx, &mut app, "Sum up the selected messages");
        let chat = app.ui.assistant.chat.clone().unwrap();
        let link = mailcraft_engine::assistant_message_link(&message.key.to_id());
        answers(&mut app, &chat, &format!("See [Open original message]({link})."), &[]);
        app.ui.assistant.draft = "Question about this message".into();
        click_named(&ctx, &mut app, "Open original message");
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.session.reading.as_ref().map(|reading| &reading.key), Some(&message.key));
        assert!(app.ui.panes.iter().any(|(pane, _)| *pane == crate::Pane::List));
        assert_eq!(app.ui.panes.iter().any(|(pane, _)| *pane == crate::Pane::Assistant), docked);
        if !docked {
            ask_ai(&ctx, &mut app, size);
        }
        assert_eq!(app.ui.assistant.chat.as_ref(), Some(&chat));
        assert_eq!(app.ui.assistant.draft, "Question about this message");
    }
}

#[test]
fn narrow_assistant_yields_to_a_folder_and_module_from_navigation() {
    let size = egui::vec2(800., 780.);
    let _dressed = windows::layout::Dressed::new(size, "en");
    let (mut app, ctx) = ready("narrow-assistant-navigation");
    ask_ai(&ctx, &mut app, size);
    // The Home ribbon also contains Archive. Choose the folder inside the navigation pane.
    let archive = named(&ctx, &mut app, size)
        .into_iter()
        .filter(|n| n.name() == Some("Archive"))
        .filter_map(|n| n.centre())
        .max_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap();
    click(&ctx, &mut app, archive);
    frame(&ctx, &mut app, vec![]);
    assert!(matches!(&app.session.view, mailcraft_engine::View::Folder { folder, .. } if folder == "Archive"));
    assert!(app.ui.panes.iter().any(|(pane, _)| *pane == crate::Pane::List));

    ask_ai(&ctx, &mut app, size);
    click_named(&ctx, &mut app, "Calendar");
    frame(&ctx, &mut app, vec![]);
    assert_eq!(app.session.module, mailcraft_engine::Module::Calendar);
    assert!(app.ui.panes.iter().any(|(pane, _)| *pane == crate::Pane::Reading));
}
