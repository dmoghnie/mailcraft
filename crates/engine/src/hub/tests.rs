use super::*;

fn deal(uid: &str, title: &str) -> Deal {
    Deal { uid: uid.into(), title: title.into(), ..Deal::default() }
}

fn task(uid: &str) -> Link {
    Link::task("sample", uid)
}

/// What's approved shows at once, goes to the store in one batch at a time, and what's
/// approved while one is on its way stays over the store's answer. A batch the store couldn't
/// keep is sent again later, before what came after it.
#[test]
fn approved_changes_show_at_once_and_reach_the_store_in_order() {
    let mut hub = Hub::default();
    assert!(hub.write(HubWrite::Save { deal: deal("d1", "Rebrand") }).is_err(), "no store, no hub");
    assert_eq!(hub.take(0), Some(Vec::new()), "the deals are read first");
    assert_eq!(hub.take(0), None, "one batch at a time");
    hub.stored(Ok(Vec::new()), 0);
    assert!(hub.loaded() && hub.take(0).is_none(), "nothing to send");
    hub.write(HubWrite::Save { deal: deal("d1", "Rebrand") }).unwrap();
    hub.write(HubWrite::Link { deal: "d1".into(), link: task("t1") }).unwrap();
    assert!(hub.write(HubWrite::Link { deal: "d9".into(), link: task("t1") }).is_err());
    assert_eq!(hub.deals()[0].links, [task("t1")]);
    let sent = hub.take(0).unwrap();
    assert_eq!(sent.len(), 2);
    hub.write(HubWrite::Link { deal: "d1".into(), link: task("t2") }).unwrap();
    hub.stored(Err(NotKept::Unavailable("the store stopped".into())), 100);
    assert_eq!(hub.error(), Some("the store stopped"));
    assert!(hub.take(110).is_none(), "tried again a little later");
    let again = hub.take(130).unwrap();
    assert_eq!(again.len(), 3);
    assert_eq!(again[..2], sent[..]);
    hub.write(HubWrite::Save { deal: Deal { stage: Stage::Won, ..deal("d1", "Rebrand") } }).unwrap();
    let kept = Deal { links: vec![task("t1"), task("t2")], ..deal("d1", "Rebrand") };
    hub.stored(Ok(vec![kept]), 130);
    assert_eq!(hub.deals()[0].stage, Stage::Won, "approved since, over the store's answer");
    assert_eq!(hub.deals()[0].links.len(), 2, "a save keeps the links");
    assert!(hub.error().is_none());
}

/// A batch the store refused is let go with the deals it gave, so what's approved after it
/// still reaches the store; one approved since that can't be made on them is let go too.
#[test]
fn a_refused_batch_holds_back_nothing_approved_after_it() {
    let mut hub = Hub::default();
    assert!(hub.take(0).is_some());
    hub.stored(Ok(vec![deal("d1", "Rebrand"), deal("d2", "Tidy")]), 0);
    hub.write(HubWrite::Link { deal: "d2".into(), link: task("t1") }).unwrap();
    let refused = hub.take(0).unwrap();
    // Approved while it's on its way: one for a deal the store no longer has, one it has.
    hub.write(HubWrite::Link { deal: "d2".into(), link: task("t2") }).unwrap();
    hub.write(HubWrite::Link { deal: "d1".into(), link: task("t3") }).unwrap();
    hub.stored(Err(NotKept::Refused { why: "deal unavailable".into(), deals: vec![deal("d1", "Rebrand")] }), 0);
    assert_eq!(hub.error(), None, "not sent again");
    assert!(hub.refused().is_some());
    assert_eq!(hub.deals().len(), 1);
    let next = hub.take(0).unwrap();
    assert_ne!(next, refused);
    assert_eq!(next, [HubWrite::Link { deal: "d1".into(), link: task("t3") }]);
    hub.stored(Ok(vec![Deal { links: vec![task("t3")], ..deal("d1", "Rebrand") }]), 0);
    assert!(hub.settled() && hub.refused().is_none());
}

/// After a restore, the window's copy and what's approved but not kept are of the store before
/// it: let go, with the answer on its way, and the deals read again before any is offered.
#[test]
fn a_restore_reads_the_deals_again_and_lets_go_of_what_was_before_it() {
    let mut hub = Hub::default();
    assert!(hub.take(0).is_some());
    hub.stored(Ok(vec![Deal { stage: Stage::Won, ..deal("d1", "Rebrand") }, deal("d2", "Later")]), 0);
    hub.write(HubWrite::Link { deal: "d2".into(), link: task("t1") }).unwrap();
    assert!(hub.take(0).is_some());
    hub.write(HubWrite::Save { deal: deal("d2", "Later still") }).unwrap();
    hub.restored();
    assert!(!hub.loaded() && hub.deals().is_empty() && !hub.settled());
    assert!(hub.write(HubWrite::Link { deal: "d2".into(), link: task("t2") }).is_err(), "no deal is offered meanwhile");
    // The answer to the batch sent before the restore is let go unread.
    hub.stored(Ok(vec![deal("d2", "Later")]), 0);
    assert!(!hub.loaded());
    assert_eq!(hub.take(0), Some(Vec::new()), "only read");
    hub.stored(Ok(vec![Deal { stage: Stage::Proposal, ..deal("d1", "Rebrand") }]), 0);
    assert!(hub.settled());
    assert_eq!((hub.deals().len(), hub.deals()[0].stage), (1, Stage::Proposal));
}

#[test]
fn a_deal_is_checked_as_the_store_checks_it() {
    let ok = Deal { value: Some("12500.50".into()), currency: Some("EUR".into()), next_step: Some("2024-02-29".into()), ..deal("d1", "Rebrand") };
    assert!(check(&ok).is_ok());
    for bad in [
        deal("d 1", "Rebrand"),
        deal("d1", " "),
        Deal { value: Some("12,500".into()), currency: Some("EUR".into()), ..ok.clone() },
        Deal { value: Some("12500".into()), currency: None, ..ok.clone() },
        Deal { next_step: Some("2026-02-29".into()), ..ok.clone() },
    ] {
        assert!(check(&bad).is_err(), "{bad:?}");
    }
    let message = |item: &str| Link { kind: LinkKind::Message, account: "sample".into(), item: item.into(), message_id: None };
    assert!(check_link(&message("sample:1:4:INBOX")).is_ok() && check_link(&message("work:1:4:INBOX")).is_err());
}

/// A link taken off goes; a message's link follows it to its new key, merged into a link to
/// that key the deal has already, and one changed meanwhile is left be.
#[test]
fn links_are_taken_off_and_follow_their_messages() {
    let mut hub = Hub::default();
    assert!(hub.take(0).is_some());
    let message = |item: &str, id: Option<&str>| Link {
        kind: LinkKind::Message,
        account: "sample".into(),
        item: item.into(),
        message_id: id.map(str::to_string),
    };
    let had = vec![task("t1"), message("sample:1:4:INBOX", None), message("sample:1:9:Archive", None)];
    hub.stored(Ok(vec![Deal { links: had, ..deal("d1", "Rebrand") }]), 0);
    // Known by its key alone, a link is the same whatever it knows of its Message-ID.
    hub.write(HubWrite::Link { deal: "d1".into(), link: message("sample:1:4:INBOX", Some("<a@studio.example>")) }).unwrap();
    assert_eq!(hub.deals()[0].links.len(), 3);
    hub.write(HubWrite::Unlink { deal: "d1".into(), link: task("t1") }).unwrap();
    assert!(hub.deals()[0].linked(LinkKind::Task).next().is_none());
    let follow =
        |from: &str, to: &str| HubWrite::Follow { deal: "d1".into(), from: from.into(), to: to.into(), message_id: "<a@studio.example>".into() };
    hub.write(follow("sample:1:4:INBOX", "sample:1:12:Projects")).unwrap();
    assert_eq!(hub.deals()[0].links[0], message("sample:1:12:Projects", Some("<a@studio.example>")));
    // Moved to where another link already is: one link, knowing its Message-ID.
    hub.write(follow("sample:1:12:Projects", "sample:1:9:Archive")).unwrap();
    assert_eq!(hub.deals()[0].links, [message("sample:1:9:Archive", Some("<a@studio.example>"))]);
    // Changed meanwhile: nothing to follow.
    hub.write(follow("sample:1:4:INBOX", "sample:1:20:INBOX")).unwrap();
    assert_eq!(hub.deals()[0].links.len(), 1);
    // Never to another account, nor with a Message-ID that isn't one.
    assert!(hub.write(follow("sample:1:9:Archive", "work:1:2:INBOX")).is_err());
    let bad = HubWrite::Follow { deal: "d1".into(), from: "sample:1:9:Archive".into(), to: "sample:1:2:INBOX".into(), message_id: "a b".into() };
    assert!(hub.write(bad).is_err());
    assert!(hub.write(HubWrite::Unlink { deal: "d9".into(), link: task("t1") }).is_err(), "no such deal");
    // All or none.
    let writes = vec![
        HubWrite::Unlink { deal: "d1".into(), link: message("sample:1:9:Archive", None) },
        HubWrite::Unlink { deal: "d9".into(), link: task("t1") },
    ];
    assert!(hub.write_all(writes).is_err());
    assert_eq!(hub.deals()[0].links.len(), 1, "none of it made");
}

/// A linked message's moves are remembered: a key it once had is taken to where it is now, and
/// every key it has had to the one it was first linked under, a move back included.
#[test]
fn a_linked_messages_moves_are_remembered() {
    let mut hub = Hub::default();
    hub.take(0);
    hub.stored(Ok(Vec::new()), 0);
    let message = Link { kind: LinkKind::Message, account: "sample".into(), item: "sample:1:4:INBOX".into(), message_id: None };
    hub.write(HubWrite::Save { deal: deal("d1", "Rebrand") }).unwrap();
    hub.write(HubWrite::Link { deal: "d1".into(), link: message }).unwrap();
    let follow =
        |from: &str, to: &str| HubWrite::Follow { deal: "d1".into(), from: from.into(), to: to.into(), message_id: "<a@studio.example>".into() };
    hub.write(follow("sample:1:4:INBOX", "sample:1:4:INBOX")).unwrap();
    assert_eq!(hub.followed("sample:1:4:INBOX"), "sample:1:4:INBOX", "learning its Message-ID isn't a move");
    hub.write(follow("sample:1:4:INBOX", "sample:1:4:Archive")).unwrap();
    hub.write(follow("sample:1:4:Archive", "sample:1:4:INBOX")).unwrap();
    hub.write(follow("sample:1:4:INBOX", "sample:1:4:Projects")).unwrap();
    for key in ["sample:1:4:INBOX", "sample:1:4:Archive", "sample:1:4:Projects"] {
        assert_eq!(hub.first_key(key), "sample:1:4:INBOX", "{key}");
    }
    assert_eq!(hub.followed("sample:1:4:Archive"), "sample:1:4:Projects");
    assert_eq!(hub.followed("sample:1:9:INBOX"), "sample:1:9:INBOX", "another message");
    hub.restored();
    assert_eq!(hub.followed("sample:1:4:INBOX"), "sample:1:4:INBOX", "forgotten with the deals");
}
