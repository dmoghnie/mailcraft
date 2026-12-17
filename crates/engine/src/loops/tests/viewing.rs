//! What the window shows of the loops: their own view in place of the message list, the loops
//! by what they wait for, and the loops that came to need the person, told of once.

use serde_json::json;

use super::approving::proposed;
use super::*;
use crate::{Module, View};
use mailcraft_model::MessageKey;

/// A loop whose message comes to wait for approval is told of once; declined, nothing more is.
#[test]
fn a_loop_that_comes_to_need_the_person_is_told_of_once() {
    let (mut s, account, l) = proposed("loops-attention");
    let told = s.take_loop_attention();
    assert_eq!(told, [LoopAttention { id: l.id.clone(), goal: l.goal.clone(), account, approve: true }]);
    assert!(s.take_loop_attention().is_empty(), "told once");
    assert_eq!(s.loops_need_you(), 1);
    s.run("loop.decline", &json!({"loop": l.id})).unwrap();
    assert!(s.take_loop_attention().is_empty(), "drafting again, it needs no one");
    assert_eq!(s.loops_need_you(), 0);
}

/// Open loops is a view of its own in Mail, listing the loops by what they wait for; a message
/// gone to from it leaves it for the message's folder.
#[test]
fn open_loops_is_a_view_of_its_own() {
    let (mut s, account, l) = proposed("loops-view");
    s.run("view.module", &json!({"name": "calendar"})).unwrap();
    let got = s.run("folder.loops", &json!({})).unwrap();
    assert_eq!((got["open"].as_u64(), got["needsYou"].as_u64()), (Some(1), Some(1)), "{got}");
    assert_eq!((s.module, &s.view), (Module::Mail, &View::Loops));
    assert_eq!(s.view_title(), "Open loops");
    assert!(s.list.is_empty(), "no message list");
    let v = s.loops_view();
    assert_eq!(v.needs_you.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), [l.id.as_str()]);
    assert!(v.working.is_empty() && v.waiting.is_empty() && v.recently_done.is_empty() && !v.locked);
    // Mail it waits on is gone to: its folder open, and it selected.
    let dana = MessageKey { account: account.clone(), folder: "INBOX".into(), validity: 1, uid: 1 };
    s.run("mail.goTo", &json!({"key": dana.to_id()})).unwrap();
    assert_eq!(s.view, View::Folder { account, folder: "INBOX".into() });
    assert_eq!(s.selection, [dana]);
}

/// Sent mail nobody answered is worked out while Open loops is on view, a little each tick, as
/// the Inbox's No answer yet is: the sample's order to the print shop, three days old.
#[test]
fn open_loops_works_out_the_mail_nobody_answered() {
    let mut s = crate::tests::sample_session("loops-view-no-answer");
    s.prefs.no_answer = true;
    s.clock.now += 2 * DAY;
    s.run("folder.loops", &json!({})).unwrap();
    assert!(s.loops_view().waiting_on.is_empty(), "not worked out yet");
    for _ in 0..200 {
        s.tick();
    }
    let waited: Vec<String> =
        s.loops_view().waiting_on.iter().filter_map(|w| if let WaitingOn::NoAnswer(m) = w { Some(m.subject.clone()) } else { None }).collect();
    assert_eq!(waited, ["Festival poster order"]);
}
