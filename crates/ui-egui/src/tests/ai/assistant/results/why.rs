//! UI tests (fork issue 190): **Why this action?** under a proposal says where each of its
//! values is found in the chat, and marks the one nothing supports; a draft written again says
//! what changed from the one before, its text marked word by word. Light, dark and German.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 1000.0);

/// The fold named `label` opened, and what's drawn then: its card takes its place in its second
/// frame, and a fold opens over a few.
fn opened(ctx: &egui::Context, a: &mut MailApp, label: &str) -> Vec<String> {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
    click_named(ctx, a, label);
    for _ in 0..8 {
        frame(ctx, a, vec![]);
    }
    texts(ctx, a)
}

/// A chat begun in the pane by `said`: its id.
fn begun(a: &mut MailApp, said: &str) -> String {
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": said}));
    a.ui.assistant.chat.clone().expect("the pane shows the chat begun")
}

/// A draft proposed to someone the person named and someone they didn't.
fn proposed(a: &mut MailApp) -> String {
    let chat = begun(a, "Write to zoe@sample.mailcraft that 1,200 is fine");
    let write = json!({"to": "zoe@sample.mailcraft, eve@elsewhere.example", "subject": "The quote", "body": "Hi Zoe, 1,200 is fine."});
    answers(a, &chat, "Here is a draft.", &[("write_message", write)]);
    chat
}

/// Folded until asked for; opened, each value of the proposal says where it's found: the
/// address the person typed, the one found nowhere (to be checked), and the model's own wording.
#[test]
fn why_this_action_says_where_each_value_of_a_proposal_is_found() {
    let (mut a, ctx) = ready("assistant-why");
    let _sized = windows::layout::Dressed::new(SIZE, "");
    proposed(&mut a);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Why this action?") && has(&t, "Open draft"), "{t:?}");
    assert!(!has(&t, "You typed it") && !has(&t, "No source found"), "folded: {t:?}");
    let t = opened(&ctx, &mut a, "Why this action?");
    for said in [
        "Where each value of this proposal is found in this chat. It says where a value is, not that it's right",
        "To: zoe@sample.mailcraft",
        "You typed it",
        "To: eve@elsewhere.example",
        "No source found: not in what you typed or what this chat read. Check it",
        "Subject: The quote",
        "Body: Hi Zoe, 1,200 is fine.",
        "Written by the model: not in what you typed or what this chat read",
    ] {
        assert!(has(&t, said), "{said}: {t:?}");
    }
    // Decided, the card no longer asks, and no longer explains.
    click_named(&ctx, &mut a, "Decline");
    let t = texts(&ctx, &mut a);
    assert!(!has(&t, "Why this action?") && !has(&t, "No source found"), "{t:?}");
}

/// A value a step of the chat read says which step, and opens the message it's in.
#[test]
fn a_value_a_step_read_names_the_step_and_opens_its_message() {
    let (mut a, ctx) = ready("assistant-why-read");
    let _sized = windows::layout::Dressed::new(SIZE, "");
    let m = a.session.list.first().cloned().expect("a message in the sample Inbox");
    let chat = begun(&mut a, "Answer the newest message");
    answers(&mut a, &chat, "", &[("read_message", json!({"id": m.key.to_id()}))]);
    answers(&mut a, &chat, "", &[("write_message", json!({"reply_to": m.key.to_id(), "body": "Thank you, received."}))]);
    let t = opened(&ctx, &mut a, "Why this action?");
    assert!(has(&t, "Reply to:") && has(&t, "From a step of this chat: ") && has(&t, "Open where it's found"), "{t:?}");
    assert!(!has(&t, &m.key.to_id()), "named by its link, not by what the tools call it: {t:?}");
    a.run("folder.open", json!({"account": "sample", "folder": "Archive"}));
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.reading.as_ref().is_none_or(|r| r.key != m.key));
    click_named(&ctx, &mut a, "Open where it's found");
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.clone()), Some(m.key.clone()), "its message is gone to");
}

/// The sections of the text drawn that holds `all`, each with whether it's underlined and
/// whether it's struck through.
fn marks(ctx: &egui::Context, a: &mut MailApp, all: &str) -> Vec<(String, bool, bool)> {
    let out = sized_frame(ctx, a, SIZE, vec![]);
    let job = out.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.job.text.contains(all) => Some(t.galley.job.clone()),
        _ => None,
    });
    let Some(job) = job else { return Vec::new() };
    job.sections
        .iter()
        .map(|s| {
            let text = job.text.get(s.byte_range.start.0..s.byte_range.end.0).unwrap_or_default().trim().to_string();
            (text, s.format.underline != egui::Stroke::NONE, s.format.strikethrough != egui::Stroke::NONE)
        })
        .collect()
}

/// A first draft says nothing of changes. Written again, its card says who is no longer
/// copied, and its text is marked: what was removed struck through, what was added underlined.
#[test]
fn a_draft_written_again_says_what_changed() {
    let (mut a, ctx) = ready("assistant-draft-changed");
    let _sized = windows::layout::Dressed::new(SIZE, "");
    let chat = begun(&mut a, "Thank Zoe");
    let first = json!({"to": "zoe@sample.mailcraft", "cc": "ana@sample.mailcraft", "subject": "Frames", "body": "Hi Zoe, thanks for the frames."});
    answers(&mut a, &chat, "Here is a draft.", &[("write_message", first)]);
    assert!(!has(&texts(&ctx, &mut a), "What changed from the draft before"), "a first draft");
    a.run("assistant.send", json!({"chat": chat, "text": "Change the draft: warmer, and don't copy Ana"}));
    let again = json!({"to": "zoe@sample.mailcraft", "subject": "Frames", "body": "Hi Zoe, thank you so much for the frames."});
    answers(&mut a, &chat, "Warmer.", &[("write_message", again)]);
    let t = texts(&ctx, &mut a);
    for said in [
        "What changed from the draft before",
        "Cc: was ana@sample.mailcraft",
        "Hi Zoe, thanks thank you so much for the frames.",
        "Added text is underlined, removed text is struck through",
    ] {
        assert!(has(&t, said), "{said}: {t:?}");
    }
    assert!(!has(&t, "To: was") && !has(&t, "Subject: was"), "only what changed: {t:?}");
    let marks = marks(&ctx, &mut a, "thanks thank you so much");
    let of = |word: &str| marks.iter().find(|(text, ..)| text == word).map(|(_, under, struck)| (*under, *struck));
    // Words marked alike are drawn as one run.
    assert_eq!(of("thanks"), Some((false, true)), "removed: {marks:?}");
    assert_eq!(of("thank you so much"), Some((true, false)), "added: {marks:?}");
    assert_eq!(of("Hi Zoe,"), Some((false, false)), "kept: {marks:?}");
}

/// Light, dark and German: the fold opened and a changed draft are drawn, in German in
/// German, nothing cut or over other text.
#[test]
fn why_this_action_reads_in_dark_and_in_german() {
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de")] {
        let (mut a, ctx) = ready(&format!("assistant-why-{lang}-{dark}"));
        a.ui.dark = Some(dark);
        let _dressed = windows::layout::Dressed::new(SIZE, lang);
        proposed(&mut a);
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let header = if lang == "de" { "Warum diese Aktion?" } else { "Why this action?" };
        let t = opened(&ctx, &mut a, header);
        let said = if lang == "de" { ["Warum diese Aktion?", "Von Ihnen eingegeben"] } else { ["Why this action?", "You typed it"] };
        for line in said {
            assert!(has(&t, line), "{lang} dark {dark}: {line}: {t:?}");
        }
        if lang == "de" {
            assert!(!has(&t, "Why this action?") && !has(&t, "You typed it") && !has(&t, "No source found"), "{t:?}");
        }
        let findings: Vec<String> = super::super::chat::layout_findings(&ctx, &mut a)
            .into_iter()
            .filter(|f| said.iter().any(|o| f.contains(o)) || f.contains("eve@elsewhere.example"))
            .collect();
        assert!(findings.is_empty(), "{lang} dark {dark}: {findings:?}");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}
