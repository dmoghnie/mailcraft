//! What a compaction left out, as kept with a chat, held to the chat as it is now.

use super::*;

fn turn(role: AiRole, text: &str) -> AiTurn {
    AiTurn { role, text: text.into(), calls: Vec::new(), results: Vec::new(), images: Vec::new(), thoughts: Vec::new() }
}

/// The person, the model, the person, the model, the person, and a turn carrying only what tools
/// gave: six turns, the person's latest words at 4.
fn chat() -> Vec<AiTurn> {
    vec![
        turn(AiRole::User, "one"),
        turn(AiRole::Assistant, "a"),
        turn(AiRole::User, "two"),
        turn(AiRole::Assistant, "b"),
        turn(AiRole::User, "three"),
        turn(AiRole::User, ""),
    ]
}

/// From a damaged file, or after an edit, what was left out never takes the person's latest
/// words, never notes the last turn's results, and what's sent begins with the person.
#[test]
fn what_was_left_out_is_kept_within_the_chat_as_it_is() {
    let sent = chat();
    let cases = [
        (LeftOut { dropped: usize::MAX, noted: usize::MAX }, LeftOut { dropped: 4, noted: 5 }),
        (LeftOut { dropped: 1, noted: 0 }, LeftOut { dropped: 2, noted: 2 }),
        (LeftOut { dropped: 3, noted: 1 }, LeftOut { dropped: 4, noted: 4 }),
        (LeftOut { dropped: 2, noted: 3 }, LeftOut { dropped: 2, noted: 3 }),
        (LeftOut::default(), LeftOut::default()),
    ];
    for (kept, held) in cases {
        assert_eq!(clamped(&sent, kept), held, "{kept:?}");
    }
    assert_eq!(clamped(&[], LeftOut { dropped: 9, noted: 9 }), LeftOut::default());
    let (turns, told) = apply(&Chat::default(), &sent, LeftOut { dropped: 1, noted: 1 });
    assert_eq!((turns.first().map(|t| t.text.as_str()), turns.len()), (Some("two"), 4));
    assert!(told.starts_with("The start of this chat was left out for room"), "{told}");
}

/// The share and what a compaction brings a chat to, kept within the room however small.
#[test]
fn the_shares_of_the_room() {
    let s = Shares::of(10_000, 80);
    assert_eq!((s.at, s.to), (8_000, 5_000));
    let s = Shares::of(usize::MAX, COMPACT_AT_MOST);
    assert!(s.to < s.at);
    let s = Shares::of(0, 10);
    assert_eq!((s.at, s.to), (0, 0));
}
