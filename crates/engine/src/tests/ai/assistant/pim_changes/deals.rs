//! The business hub's deals to MailCraft's AI: offered only where the agents' store keeps them;
//! a deal and a task for it proposed from a conversation, each made once approved (the task as
//! the window adds one); found with what they link to; and one naming an account the model may
//! not read left out of what it sees.

use super::*;
use crate::hub::{Deal, HubWrite, Link, LinkKind, Stage};

/// The store answers the window's batch: every deal as `deals`, after what was sent.
fn store_answers(s: &mut Session, deals: Vec<Deal>) -> Vec<HubWrite> {
    let now = s.clock.now;
    let sent = s.hub.take(now).unwrap_or_default();
    s.hub.stored(Ok(deals), now);
    sent
}

#[test]
fn a_deal_and_its_task_are_proposed_from_a_conversation_and_made_once_approved() {
    let mut s = ready("assistant-deals");
    // No store, no hub: nothing of it is offered.
    send(&mut s, None, "Track this as a deal");
    let (q, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name.contains("deal")), "no hub here");
    answer(&mut s, q, "There's no hub here.");

    store_answers(&mut s, Vec::new());
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "Make a deal of Zoe's storyboard mail, and a task to send the frames");
    let (q, asked) = question(&mut s);
    let names: Vec<&str> = asked.tools.iter().map(|t| t.name.as_str()).collect();
    for t in ["find_deals", "add_deal", "change_deal", "link_deal"] {
        assert!(names.contains(&t), "{t}: {names:?}");
    }
    let add_task = asked.tools.iter().find(|t| t.name == "add_task").unwrap();
    assert!(add_task.schema["properties"].get("deal").is_some(), "a task may be for a deal");

    let day = mailcraft_model::dates::day_string(mailcraft_model::dates::today(&s.clock) + 3);
    let deal = json!({"title": "Storyboard revisions", "organisation": "Northwind Films", "stage": "proposal",
        "value": "4,800", "currency": "eur", "next_step": day, "conversation": story});
    calls(&mut s, q, "", &[("add_deal", deal)]);
    let what = proposed(&mut s, &c);
    assert!(what.starts_with("Add the deal “Storyboard revisions”: with Northwind Films; proposal; 4800 EUR; next step "), "{what}");
    assert!(what.ends_with(&format!("; from “{STORYBOARD}”")), "{what}");
    assert!(s.hub.deals().is_empty(), "nothing made before it's approved");
    let (q, done) = approve(&mut s, &c);
    assert!(done.starts_with("Approved. Done: added to the deals, as d"), "{done}");
    let named = last_word(&done);
    let made = s.hub.deals()[0].clone();
    assert_eq!(
        (made.title.as_str(), made.stage, made.value.as_deref(), made.currency.as_deref()),
        ("Storyboard revisions", Stage::Proposal, Some("4800"), Some("EUR"))
    );
    assert_eq!(made.next_step.as_deref(), Some(day.as_str()));
    let message_id = s.list.iter().find(|m| m.subject == STORYBOARD).map(|m| m.message_id.trim().to_string());
    let conversation = Link { kind: LinkKind::Message, account: "sample".into(), item: story.clone(), message_id };
    assert_eq!(made.links, [conversation], "the conversation, by its key and its Message-ID");

    // The task for it is one of MailCraft's tasks, added as the window adds one, and linked.
    calls(&mut s, q, "", &[("add_task", json!({"title": "Send the revised frames", "due": day, "deal": named}))]);
    let what = proposed(&mut s, &c);
    assert!(what.starts_with("Add the task “Send the revised frames”: due ") && what.ends_with(", for the deal “Storyboard revisions”"), "{what}");
    let (q, done) = approve(&mut s, &c);
    assert!(done.contains("Done: added to the tasks, as t") && done.ends_with(&format!("It's linked to the deal {named}.")), "{done}");
    let task = s.tasks("Send the revised frames").first().map(|t| (t.account.to_string(), t.task.uid.clone())).expect("a task as any");
    assert_eq!(s.hub.deals()[0].links[1], Link::task(&task.0, &task.1));

    // On their way to the store, in order: the deal, its conversation, its task.
    let kept = s.hub.deals().to_vec();
    let sent = store_answers(&mut s, kept);
    assert!(matches!(&sent[..], [HubWrite::Save { .. }, HubWrite::Link { .. }, HubWrite::Link { .. }]), "{sent:?}");

    // Found, with what it links to, each named for the chat.
    calls(&mut s, q, "", &[("find_deals", json!({}))]);
    let (q, asked) = question(&mut s);
    let found = unfenced(&asked.turns.last().unwrap().results[0].content);
    assert!(found.starts_with(&format!("[{named}] Storyboard revisions | Northwind Films | proposal | 4800 EUR | Next step: ")), "{found}");
    assert!(found.contains("| Tasks: “Send the revised frames” [t") && found.contains(&format!("| Conversations: “{STORYBOARD}” [m")), "{found}");
    assert!(found.ends_with("1 found."), "{found}");

    // Won closes it: it isn't open any more.
    calls(&mut s, q, "", &[("change_deal", json!({"deal": named, "stage": "won"}))]);
    assert_eq!(proposed(&mut s, &c), "Change the deal “Storyboard revisions”: won");
    let (q, _) = approve(&mut s, &c);
    assert_eq!(s.hub.deals()[0].stage, Stage::Won);
    assert_eq!(s.hub.deals()[0].links.len(), 2, "a change keeps its links");
    calls(&mut s, q, "", &[("find_deals", json!({}))]);
    let (_, asked) = question(&mut s);
    assert_eq!(asked.turns.last().unwrap().results[0].content, "No deals found.");
}

/// A deal naming an account whose mail may not go to the chat's model is left out of what it
/// sees, and can't be changed or linked by it.
#[test]
fn a_deal_naming_an_account_the_model_may_not_read_is_left_out_whole() {
    let mut s = ready("assistant-deals-kept");
    let elsewhere = Deal {
        uid: "deal-elsewhere".into(),
        title: "Gallery opening".into(),
        links: vec![Link { kind: LinkKind::Message, account: "gallery".into(), item: "gallery:1:2:INBOX".into(), message_id: None }],
        ..Deal::default()
    };
    let ours = Deal { uid: "deal-ours".into(), title: "Poster print run".into(), ..Deal::default() };
    store_answers(&mut s, vec![elsewhere, ours]);
    let c = send(&mut s, None, "What deals are open?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_deals", json!({}))]);
    let (q, asked) = question(&mut s);
    let found = &asked.turns.last().unwrap().results[0].content;
    assert!(found.contains("Poster print run") && !found.contains("Gallery"), "{found}");
    assert!(found.ends_with("1 found; 1 more name an account whose mail may not go to this model, so they're left out."), "{found}");
    calls(&mut s, q, "", &[("change_deal", json!({"deal": "deal-elsewhere", "stage": "lost"}))]);
    let (_, asked) = question(&mut s);
    let refused = &asked.turns.last().unwrap().results[0];
    assert!(refused.error && refused.content.contains("isn't a deal's id"), "{}", refused.content);
    assert!(chat(&mut s, &c)["waitsOnYou"] != true, "nothing proposed");
}
