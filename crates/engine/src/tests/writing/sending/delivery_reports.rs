//! Engine tests: delivery reports (RFC 3461) asked for on a message go with it to the network
//! layer, and into the Outbox when it's held; an ordinary message asks for none.

use mailcraft_model::DsnAsk;

use super::*;

/// Write a message from the session's account and send it, its compose asking for `dsn`.
fn send_asking(s: &mut Session, dsn: Option<DsnAsk>, send_after: Option<i64>) {
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@example.org", "subject": "Plans", "body": "See you"})).unwrap();
    if let Some(at) = send_after {
        s.run("compose.update", &json!({ "sendAfter": at })).unwrap();
    }
    s.compose.as_mut().unwrap().dsn = dsn;
    s.run("compose.send", &json!({})).unwrap();
}

/// The ask of the one [`Job::Send`] queued.
fn asked(s: &mut Session) -> Option<DsnAsk> {
    let jobs = s.take_jobs();
    let mut sends = jobs.into_iter().filter_map(|j| if let Job::Send { dsn, .. } = j { Some(dsn) } else { None });
    let dsn = sends.next().expect("a message sent");
    assert!(sends.next().is_none());
    dsn
}

#[test]
fn delivery_reports_asked_for_go_with_the_message() {
    let store = temp("delivery-reports");
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    send_asking(&mut s, None, None);
    assert_eq!(asked(&mut s), None, "an ordinary message asks for none");
    let ask = DsnAsk { envid: "mc.l0a1b2c3d4e.1".into(), success: true, ret_headers: true };
    send_asking(&mut s, Some(ask.clone()), None);
    assert_eq!(asked(&mut s), Some(ask.clone()));
    // Held to go later: the Outbox keeps the ask for when it goes.
    send_asking(&mut s, Some(ask.clone()), Some(NOW + 3600));
    let kept = store.outbox(&id);
    assert_eq!(kept.iter().map(|i| i.dsn.clone()).collect::<Vec<_>>(), [Some(ask)]);
    // What came of it is noted, and changes nothing the person sees.
    let notices = s.notices.len();
    s.apply(Event::DeliveryReports { account: id, id: 1, offered: false });
    assert_eq!(s.notices.len(), notices);
}
