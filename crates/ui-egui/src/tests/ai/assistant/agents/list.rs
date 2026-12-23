//! The docked Agents list's rows: what ends a row's lines (its state, its instances counted) is
//! read whole wherever the row holds it, and what starts them takes the room that's left.

use super::*;

/// Whether each text a frame draws that says `text` was cut short (ends with an ellipsis).
fn cut_short(ctx: &egui::Context, a: &mut MailApp, text: &str) -> Vec<bool> {
    let out = sized_frame(ctx, a, size(), vec![]);
    let texts = out.shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.job.text == text => Some(t.galley.elided),
        _ => None,
    });
    texts.collect()
}

/// In the docked pane at its narrowest, an agent's count line was cut off at the row's end
/// ("0 running · 0 waiting · 12 do…") though the line had room at its start: it's said whole,
/// and the agent's name with it.
#[test]
fn a_rows_count_line_is_said_whole_in_the_docked_list() {
    let (mut a, ctx) = ready_agents("agents-list-counts");
    for n in 0..11 {
        a.run("assistant.send", json!({"text": format!("Errand {n}")}));
        let chat = a.ui.assistant.chat.clone().expect("the chat begun");
        answers(&mut a, &chat, "Done.", &[]);
    }
    a.session.prefs.assistant_pane.width = *mailcraft_engine::ASSISTANT_WIDTH.start();
    settle(&ctx, &mut a);
    assert!(!a.ui.assistant.expanded, "the docked pane");
    press(&ctx, &mut a, Role::Button, "Agents");
    settle(&ctx, &mut a);
    assert_eq!(cut_short(&ctx, &mut a, "0 running · 0 waiting · 12 done"), [false], "the Assistant's count line, whole");
    assert_eq!(cut_short(&ctx, &mut a, "0 running · 0 waiting · 0 done"), [false], "the automation's agent's");
    assert_eq!(cut_short(&ctx, &mut a, "Assistant"), [false], "its name beside its state");
}
