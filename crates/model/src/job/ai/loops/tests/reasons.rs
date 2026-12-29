//! A loop's reasons in MailCraft's own words, filled in and read back.

use super::super::reasons::*;

/// A reason filled in reads back as what filled it; another text, or one cut short, doesn't.
#[test]
fn a_filled_reason_reads_back() {
    let text = fill(WAKES_FAILED, &[("n", "3"), ("why", STRANGER)]);
    assert_eq!(text, "3 wakes failed in a row: someone else wrote");
    assert_eq!(filled_by(WAKES_FAILED, &text), Some(vec![("n", "3"), ("why", STRANGER)]));
    assert_eq!(filled_by(RECIPIENT_DAILY, "too many sent to dana@client.example today"), Some(vec![("to", "dana@client.example")]));
    assert_eq!(filled_by(RECIPIENT_DAILY, "too many sent to dana@client.example"), None);
    assert_eq!(filled_by(NOT_DELIVERED, "not delivered: "), None, "nothing named");
    assert_eq!(filled_by(NOT_DELIVERED, STRANGER), None);
    let lookalike = fill(CHECK_LOOKALIKE, &[("address", "dana@c1ient.example"), ("like", "client.example")]);
    assert_eq!(filled_by(CHECK_LOOKALIKE, &lookalike), Some(vec![("address", "dana@c1ient.example"), ("like", "client.example")]));
    for t in TEMPLATES {
        assert!(filled_by(t, t).is_some(), "{t}: its own names fill it");
    }
}
