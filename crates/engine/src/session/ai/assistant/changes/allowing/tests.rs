//! What Always allow can never cover, whatever rule the person made.

use mailcraft_model::dates::Clock;
use mailcraft_model::loops::LoopOutgoing;

use super::*;

/// A message the agent sends in an open loop goes out through that conversation's approval
/// alone (owner decision 1): Always allow never sends it, as sending is always asked otherwise.
#[test]
fn a_message_in_a_loop_is_never_sent_by_always_allow() {
    let s = Session::open(Some(mailcraft_store::Store::memory()), Clock::new(0, 0));
    let out = LoopOutgoing { loop_id: "l0000000001".into(), body: "Any news?".into(), ..LoopOutgoing::default() };
    assert!(matches!(s.allowable(&Change::LoopSend(Box::new(out))), Err(Why::NotReversible)));
}
