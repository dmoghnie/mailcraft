#![cfg(any(target_os = "linux", target_os = "macos"))]

use mailcraft_agent_store::tasks::{
    self, Claim, For, MAX_HELD_TASKS, MAX_OPEN_TASKS, MAX_TASK_DEPTH, MAX_TASK_REPLIES, Offer, State,
    local::{local_page, local_reassign, local_withdraw},
};
use mailcraft_agent_store::{PGlite, backup, external, mailbox, open};

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn anyone(title: &str) -> Offer<'_> {
    Offer { title, body: "", for_whom: For::Anyone, origin: None, parent: None }
}

async fn events(db: &PGlite, session: i64, credential: &str) -> Result<Vec<String>, mailcraft_agent_store::StoreError> {
    Ok(external::events_after(db, session, credential, 0, 255).await?.into_iter().map(|(_, kind)| kind).collect())
}

/// Make a claim's lease run out now, as waiting would.
async fn lapse(db: &PGlite, task: i64) -> Result<(), mailcraft_agent_store::StoreError> {
    db.query("UPDATE agent_tasks SET lease_until=clock_timestamp()-interval '1 second' WHERE id=$1", &[&task]).await?;
    Ok(())
}

#[test]
fn concurrent_claims_give_each_task_to_one_worker_and_a_lapsed_lease_frees_it() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (offerer, auth_o) = external::create_named(&db, "Planner", "Week").await?;
        let (one, auth_1) = external::create_named(&db, "Worker", "One").await?;
        let (two, auth_2) = external::create_named(&db, "Worker", "Two").await?;
        let mut offered = Vec::new();
        for title in ["Draft the agenda", "Book the room", "Send the invites"] {
            offered.push(tasks::offer(&db, offerer, &auth_o, &anyone(title)).await?);
        }
        let mut winners = Vec::new();
        for &task in &offered {
            let (a, b) = futures::future::join(tasks::claim(&db, one, &auth_1, task, 60), tasks::claim(&db, two, &auth_2, task, 60)).await;
            let winner = match (a?, b?) {
                (Claim::Claimed { .. }, Claim::Taken { claimer }) if claimer == one => one,
                (Claim::Taken { claimer }, Claim::Claimed { .. }) if claimer == two => two,
                other => return Err(format!("task {task} claimed as {other:?}").into()),
            };
            winners.push(winner);
            // Claiming again says who holds it.
            assert_eq!(tasks::claim(&db, offerer, &auth_o, task, 60).await?, Claim::Taken { claimer: winner });
        }

        // The first task's claimer stops: once its lease is out, the other worker takes it over.
        let (first, holder) = (offered[0], winners[0]);
        let (other, auth_other, auth_holder) = if holder == one { (two, &auth_2, &auth_1) } else { (one, &auth_1, &auth_2) };
        lapse(&db, first).await?;
        assert!(matches!(tasks::claim(&db, other, auth_other, first, 60).await?, Claim::Claimed { .. }));
        assert!(tasks::renew(&db, holder, auth_holder, first, 60).await.is_err(), "the lapsed claimer lost it");
        assert!(tasks::finish(&db, holder, auth_holder, first, true, "late").await.is_err());
        assert!(events(&db, holder, auth_holder).await?.contains(&format!("task.lapsed.{first}")));
        let history = tasks::read(&db, offerer, &auth_o, first).await?.history;
        let kinds: Vec<_> = history.iter().map(|h| (h.kind.as_str(), h.session)).collect();
        assert_eq!(kinds, [("offered", Some(offerer)), ("claimed", Some(holder)), ("lapsed", Some(holder)), ("claimed", Some(other))]);

        // Each result reaches the offerer.
        assert_eq!(tasks::finish(&db, other, auth_other, first, true, "Agenda drafted").await?, State::Done);
        for (&task, &winner) in offered.iter().zip(&winners).skip(1) {
            let auth = if winner == one { &auth_1 } else { &auth_2 };
            assert!(tasks::renew(&db, winner, auth, task, 30).await? > 0);
            assert_eq!(tasks::finish(&db, winner, auth, task, false, "No room free").await?, State::Failed);
        }
        let told = events(&db, offerer, &auth_o).await?;
        assert!(told.contains(&format!("task.done.{first}")));
        for task in &offered[1..] {
            assert!(told.contains(&format!("task.failed.{task}")), "{told:?}");
        }
        let detail = tasks::read(&db, offerer, &auth_o, first).await?;
        assert_eq!((detail.task.state, detail.task.result.as_deref()), (State::Done, Some("Agenda drafted")));
        assert_eq!(tasks::claim(&db, holder, auth_holder, first, 60).await?, Claim::Closed(State::Done));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_task_is_seen_and_claimed_only_by_those_it_is_for() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create(&db).await?;
        let (b, auth_b) = external::create(&db).await?;
        let (c, auth_c) = external::create(&db).await?;
        let group = mailbox::create(&db, a, &auth_a, &[b]).await?;
        let private = mailbox::send(&db, a, &auth_a, group, "plan", "Only for b", None).await?;
        let for_b = tasks::offer(
            &db,
            a,
            &auth_a,
            &Offer { title: "For b", body: "Read the plan", for_whom: For::Session(b), origin: Some(group), parent: None },
        )
        .await?;
        let for_group = tasks::offer(
            &db,
            a,
            &auth_a,
            &Offer { title: "For the group", body: "", for_whom: For::Conversation(group), origin: None, parent: None },
        )
        .await?;
        // Another's credential opens nothing, and a conversation the offerer isn't in can't be named.
        assert!(tasks::offer(&db, a, &auth_b, &anyone("Forged")).await.is_err());
        assert!(tasks::list(&db, a, &auth_b, None, None, 10).await.is_err());
        let not_mine = mailbox::create(&db, b, &auth_b, &[c]).await?;
        assert!(tasks::offer(&db, a, &auth_a, &Offer { for_whom: For::Conversation(not_mine), ..anyone("Elsewhere") }).await.is_err());

        assert!(tasks::list(&db, c, &auth_c, None, None, 10).await?.is_empty());
        assert!(tasks::read(&db, c, &auth_c, for_b).await.is_err());
        assert!(tasks::claim(&db, c, &auth_c, for_b, 60).await.is_err());
        assert!(tasks::claim(&db, c, &auth_c, for_group, 60).await.is_err());
        assert!(tasks::reply(&db, c, &auth_c, for_b, "Advice").await.is_err());
        let seen: Vec<i64> = tasks::list(&db, b, &auth_b, Some(State::Offered), None, 10).await?.iter().map(|t| t.id).collect();
        assert_eq!(seen, [for_group, for_b]);
        assert!(events(&db, b, &auth_b).await?.contains(&format!("task.offered.{for_b}")));
        assert!(matches!(tasks::claim(&db, b, &auth_b, for_b, 60).await?, Claim::Claimed { .. }));

        // Claiming gives the task alone: a claimer outside the conversation it came from still
        // can't read it. Here c is given a task that came from it by the person.
        local_reassign(&db, for_b, c).await?;
        assert!(events(&db, b, &auth_b).await?.contains(&format!("task.reassigned.{for_b}")));
        assert!(matches!(tasks::claim(&db, c, &auth_c, for_b, 60).await?, Claim::Claimed { .. }));
        let detail = tasks::read(&db, c, &auth_c, for_b).await?;
        assert_eq!(detail.task.origin, Some(group));
        assert!(mailbox::read(&db, c, &auth_c, group, Some(0), 8).await.is_err());
        assert!(!mailbox::read(&db, a, &auth_a, group, Some(0), 8).await?.is_empty(), "message {private} is there");

        // Advice is a reply with its author; the result is the offerer's and the claimer's alone.
        let reply = tasks::reply(&db, c, &auth_c, for_b, "Which plan?").await?;
        tasks::reply(&db, a, &auth_a, for_b, "The one in the group").await?;
        tasks::finish(&db, c, &auth_c, for_b, true, "Read it").await?;
        let detail = tasks::read(&db, a, &auth_a, for_b).await?;
        assert_eq!(detail.replies.iter().map(|r| (r.author, r.body.as_str())).collect::<Vec<_>>(), [(c, "Which plan?"), (a, "The one in the group")]);
        assert_eq!(detail.replies[0].id, reply);
        assert_eq!(detail.task.result.as_deref(), Some("Read it"));
        assert!(events(&db, c, &auth_c).await?.contains(&format!("task.reply.{for_b}")));
        let anyone_task = tasks::offer(&db, a, &auth_a, &anyone("Public")).await?;
        tasks::claim(&db, b, &auth_b, anyone_task, 60).await?;
        tasks::finish(&db, b, &auth_b, anyone_task, true, "secret result").await?;
        assert_eq!(tasks::read(&db, c, &auth_c, anyone_task).await?.task.result, None);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn bounds_hold_and_the_person_withdraws_or_reassigns() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create_named(&db, "Planner", "").await?;
        let (b, auth_b) = external::create(&db).await?;
        // Tasks spawning tasks stop at the depth bound.
        let mut parent = tasks::offer(&db, a, &auth_a, &anyone("Root")).await?;
        for _ in 0..MAX_TASK_DEPTH {
            parent = tasks::offer(&db, a, &auth_a, &Offer { parent: Some(parent), ..anyone("Child") }).await?;
        }
        assert!(tasks::offer(&db, a, &auth_a, &Offer { parent: Some(parent), ..anyone("Too deep") }).await.is_err());
        // A session that neither offered nor claimed a task can't spawn from it.
        assert!(tasks::offer(&db, b, &auth_b, &Offer { parent: Some(parent), ..anyone("Not mine") }).await.is_err());
        // Open tasks per session.
        let open = i64::from(MAX_TASK_DEPTH) + 1;
        for n in open..MAX_OPEN_TASKS {
            tasks::offer(&db, a, &auth_a, &anyone(&format!("Task {n}"))).await?;
        }
        assert!(tasks::offer(&db, a, &auth_a, &anyone("One too many")).await.is_err());
        // Replies per task.
        for n in 0..MAX_TASK_REPLIES {
            tasks::reply(&db, b, &auth_b, parent, &format!("Advice {n}")).await?;
        }
        assert!(tasks::reply(&db, b, &auth_b, parent, "One too many").await.is_err());

        // The person withdraws one, which frees a place, and reassigns a claimed one.
        local_withdraw(&db, parent).await?;
        assert!(local_withdraw(&db, parent).await.is_err(), "already withdrawn");
        assert!(events(&db, a, &auth_a).await?.contains(&format!("task.withdrawn.{parent}")));
        let last = tasks::offer(&db, a, &auth_a, &anyone("In its place")).await?;
        tasks::claim(&db, b, &auth_b, last, 60).await?;
        let claimed = local_page(&db, State::Claimed, None, 21).await?;
        assert_eq!((claimed.len(), claimed[0].claimer, claimed[0].agent.as_str()), (1, Some(b), "Planner"));
        local_reassign(&db, last, a).await?;
        assert!(local_page(&db, State::Claimed, None, 21).await?.is_empty());
        let offered = local_page(&db, State::Offered, None, 1).await?;
        assert_eq!((offered[0].id, offered[0].for_whom), (last, For::Session(a)));
        assert_eq!(local_page(&db, State::Withdrawn, None, 21).await?.len(), 1);
        assert!(tasks::withdraw(&db, b, &auth_b, last).await.is_err(), "only its offerer withdraws it");
        tasks::withdraw(&db, a, &auth_a, last).await?;
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_session_holds_a_bounded_number_of_tasks_at_once() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (offerer, auth_o) = external::create(&db).await?;
        let (worker, auth_w) = external::create(&db).await?;
        let (other, auth_x) = external::create(&db).await?;
        let mut offered = Vec::new();
        for n in 0..=MAX_HELD_TASKS {
            offered.push(tasks::offer(&db, offerer, &auth_o, &anyone(&format!("Task {n}"))).await?);
        }
        let (last, held) = offered.split_last().ok_or("no tasks")?;
        for &task in held {
            assert!(matches!(tasks::claim(&db, worker, &auth_w, task, 60).await?, Claim::Claimed { .. }));
        }
        assert!(tasks::claim(&db, worker, &auth_w, *last, 60).await.is_err(), "one more than the bound");
        // Claiming one already held is no new claim, and another session may still claim the rest.
        assert!(matches!(tasks::claim(&db, worker, &auth_w, held[0], 60).await?, Claim::Claimed { .. }));
        assert!(matches!(tasks::claim(&db, other, &auth_x, *last, 60).await?, Claim::Claimed { .. }));
        // Finished, given back or lapsed, a claim frees its place.
        tasks::finish(&db, worker, &auth_w, held[0], true, "").await?;
        tasks::release(&db, other, &auth_x, *last).await?;
        assert!(matches!(tasks::claim(&db, worker, &auth_w, *last, 60).await?, Claim::Claimed { .. }));
        tasks::release(&db, worker, &auth_w, held[1]).await?;
        assert!(matches!(tasks::claim(&db, worker, &auth_w, held[1], 60).await?, Claim::Claimed { .. }));
        let more = tasks::offer(&db, offerer, &auth_o, &anyone("One more")).await?;
        assert!(tasks::claim(&db, worker, &auth_w, more, 60).await.is_err(), "the bound again");
        lapse(&db, held[2]).await?;
        assert!(matches!(tasks::claim(&db, worker, &auth_w, more, 60).await?, Claim::Claimed { .. }));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn the_board_is_backed_up_and_an_older_backup_without_it_restores() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create(&db).await?;
        let task = tasks::offer(&db, a, &auth_a, &anyone("Kept")).await?;
        tasks::reply(&db, a, &auth_a, task, "A note").await?;
        let saved = backup::save(&db).await?;
        tasks::withdraw(&db, a, &auth_a, task).await?;
        backup::restore(&db, &saved).await?;
        let detail = tasks::read(&db, a, &auth_a, task).await?;
        assert_eq!((detail.task.state, detail.replies.len()), (State::Offered, 1));
        assert!(tasks::offer(&db, a, &auth_a, &anyone("Next")).await? > task, "identities continue after a restore");

        // A backup saved before the board existed: schema 1, without its tables.
        let mut older: serde_json::Value = serde_json::from_slice(&saved)?;
        let tables = older["tables"].as_object_mut().ok_or("no tables")?;
        for name in ["agent_tasks", "agent_task_events", "agent_task_replies"] {
            tables.remove(name);
        }
        let bytes = serde_json::to_vec(&older["tables"])?;
        let rows = db.query("SELECT encode(sha256($1::bytea),'hex')", &[&bytes]).await?;
        older["sha256"] = serde_json::json!(rows.first().ok_or("no digest")?.get::<String>(0)?);
        older["schema"] = serde_json::json!(1);
        backup::restore(&db, &serde_json::to_vec(&older)?).await?;
        assert!(tasks::list(&db, a, &auth_a, None, None, 10).await?.is_empty());
        assert!(tasks::offer(&db, a, &auth_a, &anyone("After")).await? > 0);
        db.close().await?;
        Ok(())
    })
}
