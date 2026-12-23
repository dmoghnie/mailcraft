//! The model's plan for a reply: a checklist it writes and updates with `update_plan`, kept on
//! the chat and saved with it, never a proposal, never in the record of what went where.

use super::*;

/// The model's plan is kept on the chat as it changes, each update in place of the last, and
/// saved with it; it's no proposal, and the record of what went where never holds it.
#[test]
fn the_models_plan_is_kept_on_the_chat_and_saved_with_it() {
    let mut s = ready("assistant-plan");
    let c = send(&mut s, None, "Sort out this week's invoices");
    let (q, asked) = question(&mut s);
    let tool = asked.tools.iter().find(|t| t.name == "update_plan").expect("the model may plan");
    assert!(tool.description.contains("pending, in_progress or done"), "{}", tool.description);
    let items = |states: [&str; 3]| {
        let steps = ["Find the invoices", "Sum them up", "File them in Receipts"];
        json!({"items": steps.iter().zip(states).map(|(text, state)| json!({"text": text, "state": state})).collect::<Vec<_>>()})
    };
    calls(&mut s, q, "", &[("update_plan", items(["in_progress", "pending", "pending"])), ("find_messages", json!({"query": "invoice"}))]);
    let (q, asked) = question(&mut s);
    let told = &asked.turns.last().unwrap().results[0];
    assert!(!told.error && told.content.contains("0 of 3 done") && told.content.contains("In progress: Find the invoices"), "{}", told.content);
    let plan = s.ai.assistant.chat(&c).unwrap().plan.clone().expect("kept on the chat");
    assert_eq!((plan.items.len(), plan.done(), plan.at), (3, 0, 1));
    assert_eq!(plan.items[0].state, crate::PlanState::InProgress);
    assert!(s.ai.assistant.chat(&c).unwrap().plan_of(1).is_some(), "shown above the reply that wrote it");
    // Updated: in place of the last, as the reply goes on; its card never waits on the person.
    calls(&mut s, q, "", &[("update_plan", items(["done", "done", "in_progress"]))]);
    let (q, _) = question(&mut s);
    let chat_now = s.ai.assistant.chat(&c).unwrap();
    let plan = chat_now.plan.clone().unwrap();
    assert_eq!((plan.done(), plan.at), (2, 3));
    assert!(chat_now.plan_of(1).is_none() && chat_now.plan_of(3).is_some(), "shown with the turn that wrote it last");
    assert!(chat_now.runs.iter().filter(|r| r.tool == "update_plan").all(|r| r.state == RunState::Ran));
    assert_eq!(format!("{plan:?}"), "Plan(3 items, 2 done, at 3)", "its Debug says nothing of what it says");
    answer(&mut s, q, "Done: three invoices, 1,240 in all.");
    // Saved with the chat, and read again after a restart; never in the record.
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let mut again = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    let v = chat(&mut again, &c);
    assert_eq!(v["chat"]["plan"]["items"][2], json!({"text": "File them in Receipts", "state": "inProgress"}), "{v}");
    let log = again.run("ai.log", &json!({})).unwrap().to_string();
    assert!(!log.contains("Sum them up"), "the record holds no plan: {log}");
}

/// A plan beside a change doesn't put the change off (it finds nothing), and what the model
/// gives that isn't a plan is refused, saying why, leaving the plan as it was; an empty one
/// clears it.
#[test]
fn a_plan_is_checked_and_puts_no_change_off() {
    let mut s = ready("assistant-plan-checked");
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "Archive the storyboard mail");
    let (q, _) = question(&mut s);
    let plan = json!({"items": [{"text": "Archive  it\n", "state": "in progress"}]});
    calls(&mut s, q, "", &[("update_plan", plan), ("move_messages", json!({"ids": [story], "folder": "archive"}))]);
    let v = chat(&mut s, &c);
    assert_eq!(v["chat"]["runs"][1]["state"], "proposed", "a plan beside a change: the change waits for the person: {v}");
    assert_eq!(v["chat"]["plan"]["items"][0]["text"], "Archive it", "said in one line");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let too_many: Vec<Value> = (0..=crate::PLAN_ITEMS_MOST).map(|n| json!({"text": format!("Step {n}"), "state": "pending"})).collect();
    let long = "a".repeat(crate::PLAN_ITEM_CHARS + 50);
    for (bad, why) in [
        (json!({"items": too_many}), "at most"),
        (json!({"items": [{"text": "Check", "state": "maybe"}]}), "pending, in_progress or done"),
        (json!({"items": [{"text": "  ", "state": "done"}]}), "what the step is"),
        (json!({"steps": []}), "give `items`"),
        (json!("plan"), "isn't a JSON object"),
    ] {
        let (q, _) = question(&mut s);
        calls(&mut s, q, "", &[("update_plan", bad)]);
        let run = s.ai.assistant.chat(&c).unwrap().runs.last().cloned().unwrap();
        assert!(run.state == RunState::Failed && run.result.contains(why), "{why}: {}", run.result);
        assert_eq!(s.ai.assistant.chat(&c).unwrap().plan.as_ref().map(|p| p.items.len()), Some(1), "left as it was");
    }
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("update_plan", json!({"items": [{"text": long, "state": "done"}]}))]);
    let kept = s.ai.assistant.chat(&c).unwrap().plan.clone().unwrap();
    assert_eq!(kept.items[0].text.chars().count(), crate::PLAN_ITEM_CHARS, "cut to its most");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("update_plan", json!({"items": []}))]);
    assert!(s.ai.assistant.chat(&c).unwrap().plan.is_none(), "cleared");
}

/// Each version of a reply keeps its own plan: asked again, the new version's plan doesn't show
/// above the version before it, switched back to.
#[test]
fn each_version_of_a_reply_keeps_its_own_plan() {
    let mut s = ready("assistant-plan-versions");
    let c = send(&mut s, None, "Sort out this week's invoices");
    let plan = |text: &str| json!({"items": [{"text": text, "state": "in_progress"}]});
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("update_plan", plan("Find the invoices"))]);
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Found them.");
    s.run("assistant.regenerate", &json!({"chat": c})).unwrap();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("update_plan", plan("Ask Zoe for them"))]);
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Asked.");
    let shown = |s: &Session| s.ai.assistant.chat(&c).unwrap().plan_of(1).map(|p| p.items[0].text.clone());
    assert_eq!(shown(&s).as_deref(), Some("Ask Zoe for them"));
    s.run("assistant.branch", &json!({"chat": c, "at": 1, "version": 0})).unwrap();
    assert_eq!(shown(&s).as_deref(), Some("Find the invoices"), "the first version's own plan");
    s.run("assistant.branch", &json!({"chat": c, "at": 1, "version": 1})).unwrap();
    assert_eq!(shown(&s).as_deref(), Some("Ask Zoe for them"));
}

/// A plan is the model's own writing (fork issue 189): a step it marks done is confirmed only
/// while as many of the chat's tool calls were seen to happen. Saying so alone confirms nothing,
/// nor do the plan's own updates or a change still waiting for the person.
#[test]
fn a_plans_done_steps_are_confirmed_only_by_what_happened() {
    let mut s = ready("assistant-plan-confirmed");
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "Sort out this week's invoices");
    let (q, _) = question(&mut s);
    let items = |states: [&str; 3]| {
        let steps = ["Find the invoices", "Sum them up", "File them in Receipts"];
        json!({"items": steps.iter().zip(states).map(|(text, state)| json!({"text": text, "state": state})).collect::<Vec<_>>()})
    };
    let confirmed = |s: &Session| s.ai.assistant.chat(&c).map(|chat| (chat.plan.as_ref().map_or(0, crate::Plan::done), chat.plan_confirmed()));
    calls(&mut s, q, "", &[("update_plan", items(["done", "done", "in_progress"]))]);
    let (q, _) = question(&mut s);
    assert_eq!(confirmed(&s), Some((2, 0)), "said done, nothing seen to happen");
    calls(&mut s, q, "", &[("find_messages", json!({"query": "invoice"}))]);
    let (q, _) = question(&mut s);
    assert_eq!(confirmed(&s), Some((2, 1)), "one thing happened: one step is borne out");
    // A change proposed hasn't happened; a plan saying all is done doesn't make it so.
    calls(&mut s, q, "", &[("update_plan", items(["done", "done", "done"])), ("move_messages", json!({"ids": [story], "folder": "archive"}))]);
    assert_eq!(confirmed(&s), Some((3, 1)), "a change still waiting confirms nothing");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert_eq!(confirmed(&s), Some((3, 2)), "approved and made, it does");
}
