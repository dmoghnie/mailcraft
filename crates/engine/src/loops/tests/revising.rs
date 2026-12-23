//! The person revises a loop's message as they approve it (fork issue 186): a revision is
//! checked again before it's queued, and an approval is bound to the revision it was given for,
//! so one given for a message that has changed since is refused.

use serde_json::{Value, json};

use super::approving::proposed;
use super::*;
use crate::tests::NOW;
use crate::{CmdError, Session};

/// The revision of the message loop `id` waits on, as lists give it.
fn revision(s: &mut Session, id: &str) -> String {
    let listed = s.run("loop.list", &json!({"state": "needsYou"})).unwrap();
    let it = listed["loops"].as_array().and_then(|l| l.iter().find(|l| l["id"] == id)).cloned().unwrap_or_default();
    it["revision"].as_str().expect("a message waits").to_string()
}

/// The source of the one message held in `account`'s Outbox; none held, none.
fn held(s: &Session, account: &str) -> Option<String> {
    let store = s.store.as_ref().unwrap();
    let id = store.outbox(account).iter().map(|i| i.id).max()?;
    Some(String::from_utf8_lossy(&store.outbox_raw(account, id).unwrap()).into_owned())
}

/// What the chat's proposal is made from, once approved.
fn proposal(s: &mut Session) -> Value {
    s.run("assistant.chat", &json!({"chat": "c1"})).unwrap()["chat"]["turns"][1]["calls"][0]["input"].clone()
}

/// A revision the checks before sending find something new in isn't queued: the loop goes on
/// waiting, showing the revision and what was found. The approval given for what was read
/// before no longer approves anything; one given for the revision sends the revision.
#[test]
fn a_revised_draft_is_checked_again_and_its_approval_is_bound_to_the_revision() {
    let (mut s, account, l) = proposed("loops-revise");
    s.prefs.attachment_reminder = true;
    let read = revision(&mut s, &l.id);
    let revised = json!({"loop": l.id, "revision": read, "subject": "Contract, signed", "body": "The signed contract is attached."});
    let got = s.run("loop.approve", &revised).unwrap();
    assert_eq!(got["queued"], false, "{got}");
    assert!(got["checks"][0].as_str().is_some_and(|c| c.contains("nothing is attached")), "{got}");
    assert_eq!(held(&s, &account), None, "nothing went");
    let item = s.loop_item(&l.id).unwrap();
    assert!(matches!(item.state, LoopState::AwaitingApproval { .. }), "{:?}", item.state);
    assert_eq!(item.approval, None, "nothing approved yet");
    let asked = item.asked.expect("shown as revised");
    assert_eq!((asked.subject.as_str(), asked.body.as_str()), ("Contract, signed", "The signed contract is attached."));
    assert_eq!(asked.checks.len(), 1, "{asked:?}");
    assert!(asked.why.starts_with("the checks before sending found: "), "{}", asked.why);
    assert_eq!(proposal(&mut s)["body"], "The signed contract is attached.", "what's made once approved is the revision");

    // Bound to the revision: what was read before it approves nothing.
    let now = revision(&mut s, &l.id);
    assert_eq!(got["revision"], json!(now));
    assert_ne!(now, read);
    let stale = s.run("loop.approve", &json!({"loop": l.id, "revision": read}));
    assert!(matches!(&stale, Err(CmdError::Disabled(why)) if why.contains("changed since you read it")), "{stale:?}");
    assert_eq!(held(&s, &account), None, "refused, nothing went");

    let got = s.run("loop.approve", &json!({"loop": l.id, "revision": now})).unwrap();
    assert_eq!((got["queued"].clone(), got["loop"]["state"].clone()), (json!(true), json!("sending")), "{got}");
    let raw = held(&s, &account).expect("held in the Outbox");
    assert!(raw.contains("Subject: Contract, signed") && raw.contains("The signed contract is attached."), "{raw}");
    assert!(!raw.contains("this week"), "not what the agent first wrote: {raw}");
}

/// A revision the checks find nothing in goes at once, as revised; one that can't be a message
/// (no text, too long) is refused before anything changes.
#[test]
fn a_revision_the_checks_pass_is_queued_as_revised() {
    let (mut s, account, l) = proposed("loops-revise-clean");
    s.prefs.attachment_reminder = true;
    let read = revision(&mut s, &l.id);
    let long = "x".repeat(LOOP_BODY_MOST + 1);
    for bad in [
        json!({"body": "  "}),
        json!({"body": long}),
        json!({"body": 7}),
        json!({"subject": ""}),
        json!({"subject": "s".repeat(LOOP_SUBJECT_MOST + 1)}),
    ] {
        let mut v = bad.clone();
        v["loop"] = json!(l.id);
        v["revision"] = json!(read);
        assert!(matches!(s.run("loop.approve", &v), Err(CmdError::Params(_))), "{}", bad.to_string().chars().take(60).collect::<String>());
    }
    assert_eq!(revision(&mut s, &l.id), read, "refused: the message is as it was");
    assert_eq!(proposal(&mut s)["body"], "Could you sign the contract this week?");
    let got = s.run("loop.approve", &json!({"loop": l.id, "revision": read, "body": "Could you sign it by Friday?"})).unwrap();
    assert_eq!(got["queued"], true, "{got}");
    let raw = held(&s, &account).expect("held in the Outbox");
    assert!(raw.contains("Could you sign it by Friday?") && raw.contains("Subject: Contract"), "{raw}");
}

/// An approval names the message it was given for. Changed since (the agent's text replaced,
/// here), it's refused and nothing goes; given for the message as it is, or with none named
/// (a command run by hand approves what waits), it goes.
#[test]
fn a_stale_approval_is_refused() {
    let (mut s, account, l) = proposed("loops-stale");
    let read = revision(&mut s, &l.id);
    s.loop_update(&l.id, |l| {
        if let Some(a) = l.asked.as_mut() {
            a.body = "Sign today, or the offer lapses.".into();
        }
    })
    .unwrap();
    let stale = s.run("loop.approve", &json!({"loop": l.id, "revision": read, "followUps": 5}));
    assert!(matches!(&stale, Err(CmdError::Disabled(_))), "{stale:?}");
    let item = s.loop_item(&l.id).unwrap();
    assert!(matches!(item.state, LoopState::AwaitingApproval { .. }) && item.approval.is_none(), "{item:?}");
    assert_eq!(held(&s, &account), None);
    for wrong in ["", "0123456789abcdef"] {
        assert!(s.run("loop.approve", &json!({"loop": l.id, "revision": wrong})).is_err(), "{wrong}");
    }
    let now = revision(&mut s, &l.id);
    assert_eq!(s.run("loop.approve", &json!({"loop": l.id, "revision": now})).unwrap()["queued"], true);
    // None named: what waits is approved.
    let (mut s, account, l) = proposed("loops-stale-unnamed");
    assert_eq!(s.run("loop.approve", &json!({"loop": l.id})).unwrap()["queued"], true);
    assert!(held(&s, &account).is_some());
}

/// What the checks found in the message as the agent proposed it is kept with it, for its card
/// to show: the person approves knowing it, so approving it unrevised sends it.
#[test]
fn what_the_checks_found_is_shown_with_the_message_asked_about() {
    let (mut s, account) = super::sending::studio("loops-revise-shown");
    s.prefs.attachment_reminder = true;
    let new = LoopItem::new("l0000000001".into(), "Send the contract", &account, super::sending::SAM, CreatedBy::Chat { id: "c1".into() }, NOW);
    s.loop_add(new.clone()).unwrap();
    let out =
        LoopOutgoing { to: vec![super::sending::DANA.into()], subject: Some("Contract".into()), ..super::sending::says(&new, "It's attached.") };
    assert_eq!(s.loop_send(&out, &super::sending::asker()).unwrap(), LoopSent::Asked(Why::NoApproval));
    let asked = s.loop_item(&new.id).unwrap().asked.expect("kept to show");
    assert_eq!(asked.why, Why::NoApproval.said(), "a first message: that's why it's asked");
    assert!(asked.checks.iter().any(|c| c.contains("nothing is attached")), "and what the checks found: {asked:?}");
}

/// The signature the account adds under a loop's message is kept with the message asked about,
/// for its card to show: the person approves all of what goes. An approval is bound to it too.
#[test]
fn the_signature_added_is_shown_with_the_message_asked_about() {
    use super::sending::{DANA, SAM, asker, says, studio};
    let (mut s, account) = studio("loops-revise-signature");
    let new = LoopItem::new("l0000000001".into(), "Send the contract", &account, SAM, CreatedBy::Chat { id: "c1".into() }, NOW);
    s.loop_add(new.clone()).unwrap();
    let out = LoopOutgoing { to: vec![DANA.into()], subject: Some("Contract".into()), ..says(&new, "Could you sign it?") };
    let plain = {
        let mut other = LoopItem { id: "l0000000002".into(), ..new.clone() };
        other.goal = "The same, before a signature".into();
        s.loop_add(other.clone()).unwrap();
        assert_eq!(s.loop_send(&LoopOutgoing { loop_id: other.id.clone(), ..out.clone() }, &asker()).unwrap(), LoopSent::Asked(Why::NoApproval));
        s.loop_item(&other.id).unwrap().asked.expect("kept to show")
    };
    assert_eq!((plain.signature.as_str(), plain.bcc.len()), ("", 0), "none set: none shown");
    let saved = s.run("account.setSignature", &json!({"account": account, "signature": "Sam\nStudio"})).unwrap()["saved"].clone();
    s.run("account.signatureDefaults", &json!({"account": account, "new": saved, "reply": saved})).unwrap();
    assert_eq!(s.loop_send(&out, &asker()).unwrap(), LoopSent::Asked(Why::NoApproval));
    let asked = s.loop_item(&new.id).unwrap().asked.expect("kept to show");
    assert!(asked.signature.contains("Sam") && asked.signature.contains("Studio"), "{asked:?}");
    assert_eq!(asked.body, "Could you sign it?", "its own text apart from what's added");
    assert_ne!(asked.revision("k1"), Asked { signature: String::new(), ..asked.clone() }.revision("k1"), "what's added is part of what was read");
}
