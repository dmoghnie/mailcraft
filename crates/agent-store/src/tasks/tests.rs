use super::*;

#[test]
fn every_state_reads_back_from_its_word() {
    for state in State::ALL {
        assert_eq!(State::from_code(state.code()), Some(state));
    }
    assert_eq!(State::from_code("lapsed"), None);
}

#[test]
fn an_offer_is_checked_before_the_store_is_asked() {
    let offer = |title, for_whom| Offer { title, body: "", for_whom, origin: None, parent: None };
    assert!(check_offer(1, &offer("Summarise the thread", For::Anyone)).is_ok());
    assert!(check_offer(1, &offer("  ", For::Anyone)).is_err());
    let long_title = "x".repeat(MAX_TITLE_CHARS + 1);
    assert!(check_offer(1, &offer(&long_title, For::Anyone)).is_err());
    assert!(check_offer(1, &offer("Line\nbreak", For::Anyone)).is_err());
    // Not to itself, and not to a session or conversation that can't be.
    assert!(check_offer(1, &offer("Mine", For::Session(1))).is_err());
    assert!(check_offer(1, &offer("Nobody", For::Conversation(0))).is_err());
    let long = "x".repeat(MAX_TEXT_BYTES + 1);
    assert!(check_offer(1, &Offer { body: &long, ..offer("Long", For::Anyone) }).is_err());
}
