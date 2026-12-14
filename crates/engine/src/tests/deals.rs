//! The business hub's deals by hand (`hub.save`, as the form in Tasks › Deals uses it): made,
//! changed and closed through the same changes MailCraft's AI and agents make, a change to one
//! there is put back with Undo; and a conversation a deal links to follows its message when the
//! message moves to another folder, said to be gone only when it's nowhere in its account.

use super::*;
use crate::hub::{Deal, HubWrite, LinkKind, Stage};

const STORYBOARD: &str = "Storyboard review on Thursday";
const ZOE: &str = "zoe@sample.mailcraft";
const STAGE_TASK: &str = "task-stage@sample.mailcraft";

/// The store answers the window's batch: every deal as the window has them. What was sent.
fn store_keeps(s: &mut Session) -> Vec<HubWrite> {
    let now = s.clock.now;
    let sent = s.hub.take(now).unwrap_or_default();
    let deals = s.hub.deals().to_vec();
    s.hub.stored(Ok(deals), now);
    sent
}

/// A session on the sample mailbox whose store has given its deals.
fn with_hub(name: &str) -> Session {
    let mut s = sample_session(name);
    assert!(s.run("hub.save", &json!({"title": "Rebrand"})).is_err(), "no store, no hub");
    store_keeps(&mut s);
    s
}

fn story_key(s: &Session) -> String {
    s.list.iter().find(|m| m.subject == STORYBOARD).map(|m| m.key.to_id()).expect("in the Inbox")
}

fn deal(s: &Session, uid: &str) -> Deal {
    s.hub.deal(uid).cloned().expect("the deal")
}

#[test]
fn a_deal_is_made_changed_and_closed_by_hand_and_a_change_is_undone() {
    let mut s = with_hub("deals-by-hand");
    let story = story_key(&s);
    // Made as the form makes it: every field, and what it links to.
    let made = s
        .run(
            "hub.save",
            &json!({"title": " Storyboard revisions ", "organisation": "Northwind Films", "contact": {"account": "sample", "uid": ZOE},
                "stage": "proposal", "value": "4,800.50", "currency": "eur", "nextStep": "2026-12-20",
                "links": [{"kind": "message", "account": "sample", "item": story}, {"kind": "task", "account": "sample", "item": STAGE_TASK}]}),
        )
        .unwrap();
    assert_eq!((made["made"].as_bool(), made["undo"].as_bool()), (Some(true), Some(false)), "a deal made isn't undone: none is deleted");
    let uid = made["deal"].as_str().unwrap().to_string();
    let d = deal(&s, &uid);
    assert_eq!((d.title.as_str(), d.organisation.as_str(), d.stage), ("Storyboard revisions", "Northwind Films", Stage::Proposal));
    assert_eq!((d.value.as_deref(), d.currency.as_deref(), d.next_step.as_deref()), (Some("4800.50"), Some("EUR"), Some("2026-12-20")));
    assert_eq!(d.contact.as_ref().map(|c| c.uid.as_str()), Some(ZOE));
    assert_eq!(d.links.len(), 2);
    let summary = s.list.iter().find(|m| m.subject == STORYBOARD).cloned().unwrap();
    assert_eq!(d.links[0].message_id.as_deref(), Some(summary.message_id.trim()), "a message is linked with its Message-ID");
    let sent = store_keeps(&mut s);
    assert!(matches!(&sent[..], [HubWrite::Save { .. }, HubWrite::Link { .. }, HubWrite::Link { .. }]), "the same changes the AI's are: {sent:?}");

    // Changed: what's given changes, the rest stays; a link taken off.
    let changed = s
        .run("hub.save", &json!({"deal": uid, "stage": "lead", "value": "", "links": [{"kind": "task", "account": "sample", "item": STAGE_TASK}]}))
        .unwrap();
    assert_eq!(changed["undo"], true);
    let d = deal(&s, &uid);
    assert_eq!((d.stage, d.value.as_deref(), d.currency.as_deref(), d.organisation.as_str()), (Stage::Lead, None, None, "Northwind Films"));
    assert!(d.links.iter().all(|l| l.kind == LinkKind::Task), "the conversation taken off: {:?}", d.links);
    // Undone: its fields and its links as they were.
    s.run("edit.undo", &json!({})).unwrap();
    let d = deal(&s, &uid);
    assert_eq!((d.stage, d.value.as_deref(), d.currency.as_deref()), (Stage::Proposal, Some("4800.50"), Some("EUR")));
    assert_eq!(d.links.iter().filter(|l| l.kind == LinkKind::Message).count(), 1, "linked again: {:?}", d.links);
    assert_eq!(d.links.iter().find(|l| l.kind == LinkKind::Message).and_then(|l| l.message_id.as_deref()), Some(summary.message_id.trim()));
    let sent = store_keeps(&mut s);
    assert!(sent.iter().any(|w| matches!(w, HubWrite::Unlink { .. })) && sent.iter().any(|w| matches!(w, HubWrite::Link { .. })), "{sent:?}");

    // Closed as won: still kept, and Undo opens it again.
    let won = s.run("hub.save", &json!({"deal": uid, "stage": "won"})).unwrap();
    assert_eq!((deal(&s, &uid).stage, won["closed"].as_bool(), won["undo"].as_bool()), (Stage::Won, Some(true), Some(true)));
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(deal(&s, &uid).stage, Stage::Proposal);
    s.run("hub.save", &json!({"deal": uid, "stage": "lost"})).unwrap();
    assert_eq!(s.hub.deals().len(), 1, "nothing deleted");

    // Nothing to change: nothing sent, nothing to undo.
    let depth = s.undo.len();
    let same = s.run("hub.save", &json!({"deal": uid, "title": "Storyboard revisions"})).unwrap();
    assert_eq!((same["changed"].as_bool(), s.undo.len()), (Some(false), depth));
}

#[test]
fn a_deal_by_hand_is_checked_and_nothing_of_a_refused_change_is_kept() {
    let mut s = with_hub("deals-checked");
    for (bad, why) in [
        (json!({"organisation": "No title"}), "title"),
        (json!({"title": " "}), "title"),
        (json!({"title": "Rebrand", "stage": "maybe"}), "stage"),
        (json!({"title": "Rebrand", "value": "12500"}), "currency"),
        (json!({"title": "Rebrand", "value": "twelve", "currency": "EUR"}), "amount"),
        // A decimal comma, as German and French write one, isn't taken for a thousands' one.
        (json!({"title": "Rebrand", "value": "4800,50", "currency": "EUR"}), "amount"),
        (json!({"title": "Rebrand", "value": "1.234,56", "currency": "EUR"}), "amount"),
        (json!({"title": "Rebrand", "value": "4,800", "currency": "EUR"}), "amount"),
        (json!({"title": "Rebrand", "value": "48,00.50", "currency": "EUR"}), "amount"),
        (json!({"title": "Rebrand", "nextStep": "2026-02-30"}), "day"),
        (json!({"title": "Rebrand", "contact": {"account": "sample", "uid": "nobody@studio.example"}}), "contacts"),
        (json!({"title": "Rebrand", "links": [{"kind": "task", "account": "sample", "item": "no-such-task"}]}), "task"),
        (json!({"title": "Rebrand", "links": [{"kind": "message", "account": "sample", "item": "sample:1:999999:INBOX"}]}), "message"),
        (json!({"title": "Rebrand", "links": [{"kind": "note", "account": "sample", "item": "x"}]}), "links"),
        (json!({"deal": "deal-nowhere", "title": "Rebrand"}), "no deal"),
    ] {
        let e = s.run("hub.save", &bad).expect_err(&bad.to_string()).to_string();
        assert!(e.contains(why), "{bad}: {e}");
    }
    assert!(s.hub.deals().is_empty() && s.hub.take(s.clock.now).is_none(), "nothing of them made or sent");
}

/// A message a deal links to moves to another folder: its link follows it there, found by its
/// Message-ID, and the conversation still opens. Only a message nowhere in its account is gone.
#[test]
fn a_deals_conversation_follows_its_message_to_another_folder() {
    let mut s = with_hub("deals-follow");
    let story = story_key(&s);
    let made =
        s.run("hub.save", &json!({"title": "Storyboard revisions", "links": [{"kind": "message", "account": "sample", "item": story}]})).unwrap();
    let uid = made["deal"].as_str().unwrap().to_string();
    store_keeps(&mut s);
    assert_eq!(s.follow_deal_links(), 0, "where it was: nothing to change");

    // Moved to Archive, as a rule or another program moves it: a new key there.
    s.run("list.select", &json!({"key": story})).unwrap();
    s.run("mail.move", &json!({"folder": "role:archive"})).unwrap();
    let archive = s.account("sample").and_then(|a| a.folder(FolderRole::Archive)).map(|f| f.path.clone()).unwrap();
    let moved = s.folder_state("sample", &archive).messages.iter().find(|m| m.subject == STORYBOARD).map(|m| m.key.to_id()).unwrap();
    assert_ne!(moved, story);
    assert_eq!(s.follow_deal_links(), 1);
    let link = deal(&s, &uid).links[0].clone();
    assert_eq!(link.item, moved, "the link follows it");
    assert!(!s.hub.gone(&moved));
    let sent = store_keeps(&mut s);
    assert!(matches!(&sent[..], [HubWrite::Follow { from, to, .. }] if *from == story && *to == moved), "kept by the store: {sent:?}");
    // It opens where it is now.
    let opened = s.run("hub.open", &json!({"deal": uid, "link": 0})).unwrap();
    assert_eq!(opened["key"], moved.as_str(), "{opened}");

    // Deleted for good from every folder: gone, said so, and its link left as it was.
    s.run("folder.open", &json!({"account": "sample", "folder": archive})).unwrap();
    s.run("list.select", &json!({"key": moved})).unwrap();
    s.run("mail.delete", &json!({"permanent": true})).unwrap();
    let folders: Vec<String> = s.account("sample").map(|a| a.folders.iter().map(|f| f.path.clone()).collect()).unwrap_or_default();
    let anywhere = folders.iter().any(|f| s.folder_state("sample", f).messages.iter().any(|m| m.subject == STORYBOARD && !m.flags.deleted));
    assert!(!anywhere, "deleted for good");
    assert_eq!(s.follow_deal_links(), 0);
    assert!(s.hub.gone(&moved), "gone: nowhere in its account");
    assert_eq!(deal(&s, &uid).links[0].item, moved, "its link left as it was");
}

/// A link made by an agent knows only the message's key: it learns the Message-ID while the key
/// still finds the message, so it can follow it once it moves.
#[test]
fn a_link_without_a_message_id_learns_it_while_its_message_is_there() {
    let mut s = with_hub("deals-learn");
    let story = story_key(&s);
    let agents = Deal {
        uid: "deal-agent".into(),
        title: "From an agent".into(),
        links: vec![crate::hub::Link { kind: LinkKind::Message, account: "sample".into(), item: story.clone(), message_id: None }],
        ..Deal::default()
    };
    let now = s.clock.now;
    s.hub.reload();
    assert!(s.hub.take(now).is_some());
    s.hub.stored(Ok(vec![agents]), now);
    assert_eq!(s.follow_deal_links(), 1);
    let summary = s.list.iter().find(|m| m.subject == STORYBOARD).cloned().unwrap();
    assert_eq!(deal(&s, "deal-agent").links[0].message_id.as_deref(), Some(summary.message_id.trim()));
    let sent = store_keeps(&mut s);
    assert!(matches!(&sent[..], [HubWrite::Follow { from, to, .. }] if *from == story && *to == story), "{sent:?}");
    assert_eq!(s.follow_deal_links(), 0, "learnt once");
}

/// On a JMAP, Graph or EWS account a folder's next number is its list's highest + 1, not the
/// server's: when the message a deal links to was the newest in its folder and moves out, the
/// number falls to its own or below. Its link still follows it, found by its Message-ID.
#[test]
fn a_conversation_follows_the_newest_message_of_an_api_accounts_folder() {
    let mut s = with_hub("deals-follow-api");
    let story = story_key(&s);
    let made =
        s.run("hub.save", &json!({"title": "Storyboard revisions", "links": [{"kind": "message", "account": "sample", "item": story}]})).unwrap();
    let uid = made["deal"].as_str().unwrap().to_string();
    store_keeps(&mut s);
    s.run("list.select", &json!({"key": story})).unwrap();
    s.run("mail.move", &json!({"folder": "role:archive"})).unwrap();
    let archive = s.account("sample").and_then(|a| a.folder(FolderRole::Archive)).map(|f| f.path.clone()).unwrap();
    let moved = s.folder_state("sample", &archive).messages.iter().find(|m| m.subject == STORYBOARD).map(|m| m.key.to_id()).unwrap();
    // The account a JMAP one, and its Inbox's number as its sync leaves it: the moved message's own.
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "sample") {
        a.config.jmap = Some("https://jmap.studio.example/session".into());
    }
    let from = mailcraft_model::MessageKey::from_id(&story).unwrap();
    s.cache.get_mut(&("sample".to_string(), from.folder.clone())).unwrap().uid_next = from.uid;
    assert_eq!(s.follow_deal_links(), 1);
    assert_eq!(deal(&s, &uid).links[0].item, moved, "the link follows it");
}

/// A change to a deal isn't put back over a store restored from a backup since: the deals are
/// the backup's now, and its old fields would be saved over them (or make again a deal the
/// backup hasn't).
#[test]
fn a_change_to_a_deal_isnt_undone_over_a_restored_store() {
    let mut s = with_hub("deals-undo-restored");
    let made = s.run("hub.save", &json!({"title": "Storyboard revisions", "stage": "lead"})).unwrap();
    let uid = made["deal"].as_str().unwrap().to_string();
    store_keeps(&mut s);
    s.run("hub.save", &json!({"deal": uid, "stage": "proposal"})).unwrap();
    store_keeps(&mut s);
    // Restored from a backup in which the deal was won.
    let backup = Deal { stage: Stage::Won, by: None, ..deal(&s, &uid) };
    s.hub.restored();
    let now = s.clock.now;
    assert!(s.hub.take(now).is_some(), "read again");
    s.hub.stored(Ok(vec![backup]), now);

    let e = s.run("edit.undo", &json!({})).expect_err("not put back").to_string();
    assert!(e.contains("restored"), "{e}");
    assert_eq!(deal(&s, &uid).stage, Stage::Won, "the backup's");
    assert!(s.hub.take(now).is_none(), "nothing sent");
}

/// A deal's form opened before its conversation followed its message to another folder still
/// saves: the key it sends, the message's old one, is taken for the one its link has now, not
/// refused as a message that isn't there.
#[test]
fn a_form_opened_before_its_conversation_moved_still_saves() {
    let mut s = with_hub("deals-follow-form");
    let story = story_key(&s);
    let link = json!([{"kind": "message", "account": "sample", "item": story}]);
    let made = s.run("hub.save", &json!({"title": "Storyboard revisions", "links": link})).unwrap();
    let uid = made["deal"].as_str().unwrap().to_string();
    store_keeps(&mut s);
    s.run("list.select", &json!({"key": story})).unwrap();
    s.run("mail.move", &json!({"folder": "role:archive"})).unwrap();
    assert_eq!(s.follow_deal_links(), 1);
    let moved = deal(&s, &uid).links[0].item.clone();
    assert_ne!(moved, story);

    let saved = s.run("hub.save", &json!({"deal": uid, "nextStep": "2026-12-20", "links": link})).unwrap();
    assert_eq!(saved["changed"], true);
    let d = deal(&s, &uid);
    assert_eq!((d.next_step.as_deref(), d.links.len(), d.links[0].item.as_str()), (Some("2026-12-20"), 1, moved.as_str()), "{:?}", d.links);
    assert_eq!(s.hub.first_key(&moved), story, "known by the key it was linked under");
}
