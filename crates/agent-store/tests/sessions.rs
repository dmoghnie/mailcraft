#![cfg(any(target_os = "linux", target_os = "macos"))]
//! Ending a session: by its agent or by the person. Its claims are freed at once, recorded in each
//! task's history, and its credential works no more.

use mailcraft_agent_store::tasks::{
    self, Claim, For, Offer, State,
    local::{local_page, local_session_page},
};
use mailcraft_agent_store::{PGlite, backup, directory, external, open, scratch, sessions};

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn anyone(title: &str) -> Offer<'_> {
    Offer { title, body: "", for_whom: For::Anyone, origin: None, parent: None }
}

async fn events(db: &PGlite, session: i64, credential: &str) -> Result<Vec<String>, mailcraft_agent_store::StoreError> {
    Ok(external::events_after(db, session, credential, 0, 255).await?.into_iter().map(|(_, kind)| kind).collect())
}

async fn history(db: &PGlite, session: i64, credential: &str, task: i64) -> Result<Vec<(String, Option<i64>)>, mailcraft_agent_store::StoreError> {
    Ok(tasks::read(db, session, credential, task).await?.history.into_iter().map(|h| (h.kind, h.session)).collect())
}

#[test]
fn an_ended_session_frees_its_claims_at_once_and_its_credential_stops_working() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (offerer, auth_o) = external::create_named(&db, "Planner", "Week").await?;
        let (worker, auth_w) = external::create_named(&db, "Worker", "One").await?;
        let (other, auth_x) = external::create_named(&db, "Worker", "Two").await?;
        let first = tasks::offer(&db, offerer, &auth_o, &anyone("Draft the agenda")).await?;
        let second = tasks::offer(&db, offerer, &auth_o, &anyone("Book the room")).await?;
        let own = tasks::offer(&db, worker, &auth_w, &anyone("Worker's own")).await?;
        for task in [first, second] {
            // An hour's lease: only the end frees them within the test.
            assert!(matches!(tasks::claim(&db, worker, &auth_w, task, 3600).await?, Claim::Claimed { .. }));
            assert_eq!(tasks::claim(&db, other, &auth_x, task, 60).await?, Claim::Taken { claimer: worker });
        }
        scratch::write(&db, worker, &auth_w, "note", Some("working")).await?;

        let ended = sessions::end(&db, worker, &auth_w).await?;
        assert_eq!(ended.freed, [first, second]);
        assert_eq!(ended.withdrawn, [own], "no one had claimed its own offer");

        // Another worker takes the tasks over at once, with no lease to wait out.
        for task in [first, second] {
            assert!(matches!(tasks::claim(&db, other, &auth_x, task, 60).await?, Claim::Claimed { .. }), "task {task}");
        }
        let kinds = history(&db, offerer, &auth_o, first).await?;
        let expected = [("offered", Some(offerer)), ("claimed", Some(worker)), ("ended", Some(worker)), ("claimed", Some(other))];
        assert_eq!(kinds, expected.map(|(kind, session)| (kind.to_owned(), session)));
        let told = events(&db, offerer, &auth_o).await?;
        assert!(told.contains(&format!("task.ended.{first}")) && told.contains(&format!("task.ended.{second}")), "{told:?}");

        // Its credential works no more: it reads, changes and ends nothing.
        assert_eq!(external::resume(&db, worker, &auth_w).await?, None);
        assert!(tasks::list(&db, worker, &auth_w, None, None, 10).await.is_err());
        assert!(tasks::offer(&db, worker, &auth_w, &anyone("After the end")).await.is_err());
        assert!(tasks::withdraw(&db, worker, &auth_w, own).await.is_err());
        assert!(scratch::write(&db, worker, &auth_w, "note", Some("later")).await.is_err());
        assert!(external::events_after(&db, worker, &auth_w, 0, 10).await.is_err());
        assert!(sessions::end(&db, worker, &auth_w).await.is_err(), "a session ends once");
        assert!(directory::external_page(&db, &[&auth_w], "", None, 10).await?.is_empty());
        // Another session's credential doesn't end it, and ending one leaves the others working.
        assert!(sessions::end(&db, offerer, &auth_x).await.is_err());
        assert!(tasks::list(&db, other, &auth_x, None, None, 10).await.is_ok());

        // The person still sees it, ended, and what it made stays: the task it offered too,
        // withdrawn by it.
        let runs = directory::local_page(&db, "", None, 10).await?;
        let ended_at = runs.iter().find(|r| r.id == worker).and_then(|r| r.ended);
        assert!(ended_at.is_some_and(|at| at > 0), "{runs:?}");
        assert!(runs.iter().filter(|r| r.id != worker).all(|r| r.ended.is_none()));
        assert_eq!(board_ids(local_page(&db, State::Withdrawn, None, 20).await?), [own]);
        assert_eq!(history(&db, offerer, &auth_o, own).await?.last(), Some(&("withdrawn".to_owned(), Some(worker))));
        let kinds = directory::local_events(&db, worker, None, 10).await?.into_iter().map(|e| e.kind).collect::<Vec<_>>();
        assert_eq!(kinds.first().map(String::as_str), Some("session.ended"));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn the_person_ends_a_session_and_the_board_follows_the_session_selected() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (offerer, auth_o) = external::create_named(&db, "Planner", "Week").await?;
        let (worker, auth_w) = external::create_named(&db, "Worker", "One").await?;
        let (other, auth_x) = external::create_named(&db, "Worker", "Two").await?;
        let held = tasks::offer(&db, offerer, &auth_o, &anyone("Held")).await?;
        let theirs = tasks::offer(&db, offerer, &auth_o, &Offer { for_whom: For::Session(worker), ..anyone("For the worker") }).await?;
        let elsewhere = tasks::offer(&db, other, &auth_x, &anyone("Someone else's")).await?;
        assert!(matches!(tasks::claim(&db, worker, &auth_w, held, 3600).await?, Claim::Claimed { .. }));

        // The board of one session: what it offered, holds, is offered, or had a part in.
        let ids = |rows: Vec<tasks::local::BoardRow>| rows.into_iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids(local_session_page(&db, State::Claimed, Some(worker), None, 20).await?), [held]);
        assert_eq!(ids(local_session_page(&db, State::Offered, Some(worker), None, 20).await?), [theirs]);
        assert_eq!(ids(local_session_page(&db, State::Offered, Some(other), None, 20).await?), [elsewhere]);
        assert_eq!(ids(local_session_page(&db, State::Offered, Some(offerer), None, 20).await?), [theirs]);
        assert_eq!(ids(local_session_page(&db, State::Offered, None, None, 20).await?), [elsewhere, theirs]);
        assert!(local_session_page(&db, State::Offered, Some(0), None, 20).await.is_err());

        // The person ends the worker's session: its claim goes back to the board at once.
        assert_eq!(sessions::local_end(&db, worker).await?.freed, [held]);
        assert_eq!(sessions::local_end(&db, worker).await?.freed, Vec::<i64>::new(), "a session ends once");
        assert!(sessions::local_end(&db, 0).await.is_err());
        assert!(sessions::local_end(&db, 9999).await.is_err());
        assert!(matches!(tasks::claim(&db, other, &auth_x, held, 60).await?, Claim::Claimed { .. }));
        // Its history still ties the freed task to the session that held it.
        assert_eq!(ids(local_session_page(&db, State::Claimed, Some(worker), None, 20).await?), [held]);
        assert!(tasks::claim(&db, worker, &auth_w, theirs, 60).await.is_err());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn an_end_survives_a_backup_and_one_from_before_sessions_ended_restores() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (kept, auth_k) = external::create_named(&db, "Worker", "Kept").await?;
        let (gone, auth_g) = external::create_named(&db, "Worker", "Gone").await?;
        let task = tasks::offer(&db, kept, &auth_k, &anyone("Held")).await?;
        assert!(matches!(tasks::claim(&db, gone, &auth_g, task, 3600).await?, Claim::Claimed { .. }));
        let before_end = backup::save(&db).await?;
        sessions::end(&db, gone, &auth_g).await?;
        let after_end = backup::save(&db).await?;

        backup::restore(&db, &before_end).await?;
        assert!(external::resume(&db, gone, &auth_g).await?.is_some());
        backup::restore(&db, &after_end).await?;
        assert_eq!(external::resume(&db, gone, &auth_g).await?, None);
        assert_eq!(history(&db, kept, &auth_k, task).await?.last().map(|(kind, _)| kind.as_str()), Some("ended"));

        // A backup taken at version 6, when sessions had no end, restores with none ended.
        let mut older: serde_json::Value = serde_json::from_slice(&before_end)?;
        for row in older["tables"]["agent_sessions"].as_array_mut().ok_or("no sessions")? {
            let row = row.as_object_mut().ok_or("no row")?;
            for later in ["ended_at", "tables_kept"] {
                row.remove(later);
            }
        }
        let bytes = serde_json::to_vec(&older["tables"])?;
        let rows = db.query("SELECT encode(sha256($1::bytea),'hex')", &[&bytes]).await?;
        older["sha256"] = serde_json::json!(rows.first().ok_or("no digest")?.get::<String>(0)?);
        older["schema"] = serde_json::json!(6);
        backup::restore(&db, &serde_json::to_vec(&older)?).await?;
        assert!(external::resume(&db, gone, &auth_g).await?.is_some());
        assert_eq!(sessions::end(&db, gone, &auth_g).await?.freed, [task]);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_version_6_store_takes_a_task_history_that_says_a_session_ended() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let cluster = folder.path().join("agents");
        let db = open(&cluster).await?;
        let (a, auth_a) = external::create_named(&db, "Planner", "Week").await?;
        let (b, auth_b) = external::create_named(&db, "Worker", "One").await?;
        let task = tasks::offer(&db, a, &auth_a, &anyone("Held")).await?;
        assert!(matches!(tasks::claim(&db, b, &auth_b, task, 3600).await?, Claim::Claimed { .. }));
        // As version 6 left it: the history's older check, and no record of sessions ending.
        db.exec(
            "ALTER TABLE agent_task_events DROP CONSTRAINT agent_task_events_kind_check;
             ALTER TABLE agent_task_events ADD CONSTRAINT agent_task_events_kind_check
                 CHECK (kind IN ('offered','claimed','released','lapsed','done','failed','withdrawn','reassigned'));
             ALTER TABLE agent_sessions DROP COLUMN ended_at;
             UPDATE agent_store_version SET version=6",
        )
        .await?;
        db.close().await?;

        let db = open(&cluster).await?;
        let version = db.query("SELECT version FROM agent_store_version", &[]).await?;
        // The newest: 9 since the indexed documents' records (fork issue 213).
        assert_eq!(version.first().ok_or("no version")?.get::<i32>(0)?, 9);
        assert_eq!(sessions::end(&db, b, &auth_b).await?.freed, [task]);
        assert_eq!(history(&db, a, &auth_a, task).await?.last().map(|(kind, _)| kind.as_str()), Some("ended"));
        db.close().await?;
        // The step changed no rows, so no backup was taken before it.
        assert!(!folder.path().join("agent-store-v6-backup.json").exists());
        Ok(())
    })
}

#[test]
fn no_task_is_offered_or_reassigned_to_a_session_that_ended() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (offerer, auth_o) = external::create_named(&db, "Planner", "Week").await?;
        let (gone, auth_g) = external::create_named(&db, "Worker", "Gone").await?;
        let task = tasks::offer(&db, offerer, &auth_o, &anyone("Draft the agenda")).await?;
        sessions::end(&db, gone, &auth_g).await?;

        // Only it could claim them, and its credential works no more.
        let offered = tasks::offer(&db, offerer, &auth_o, &Offer { for_whom: For::Session(gone), ..anyone("For the ended") }).await;
        assert!(offered.is_err(), "{offered:?}");
        assert!(tasks::local::local_reassign(&db, task, gone).await.is_err());
        // The task stays as it was, open to anyone, and nothing tells the ended session.
        assert_eq!(history(&db, offerer, &auth_o, task).await?, [("offered".to_owned(), Some(offerer))]);
        assert_eq!(board_ids(local_page(&db, State::Offered, None, 20).await?), [task]);
        let told = directory::local_events(&db, gone, None, 10).await?.into_iter().map(|e| e.kind).collect::<Vec<_>>();
        assert!(told.iter().all(|kind| !kind.starts_with("task.")), "{told:?}");
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_task_offered_to_the_ended_session_alone_is_freed_for_anyone() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (offerer, auth_o) = external::create_named(&db, "Planner", "Week").await?;
        let (worker, auth_w) = external::create_named(&db, "Worker", "One").await?;
        let (other, auth_x) = external::create_named(&db, "Worker", "Two").await?;
        let reassigned = tasks::offer(&db, offerer, &auth_o, &anyone("Reassigned")).await?;
        tasks::local::local_reassign(&db, reassigned, worker).await?;
        let offered = tasks::offer(&db, offerer, &auth_o, &Offer { for_whom: For::Session(worker), ..anyone("Offered") }).await?;
        for task in [reassigned, offered] {
            assert!(matches!(tasks::claim(&db, worker, &auth_w, task, 3600).await?, Claim::Claimed { .. }));
        }

        assert_eq!(sessions::end(&db, worker, &auth_w).await?.freed, [reassigned, offered]);
        // Freed means another worker takes them at once.
        for task in [reassigned, offered] {
            assert!(matches!(tasks::claim(&db, other, &auth_x, task, 60).await?, Claim::Claimed { .. }), "task {task}");
            let kinds = history(&db, offerer, &auth_o, task).await?;
            assert_eq!(kinds.iter().rev().nth(1), Some(&("ended".to_owned(), Some(worker))), "{kinds:?}");
        }
        db.close().await?;
        Ok(())
    })
}

#[test]
fn the_persons_end_of_a_session_its_agent_ended_shows_it_ended() -> Outcome {
    use mailcraft_agent_store::desktop_queries::call;
    use serde_json::json;
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (worker, auth_w) = external::create_named(&db, "Worker", "One").await?;
        // The person's list was read before the agent ended it.
        sessions::end(&db, worker, &auth_w).await?;

        let page = call(&db, "local.directory", &json!({"view":{"Events":worker},"end":worker})).await?;
        let kinds = page.as_array().ok_or("no rows")?.iter().filter_map(|row| row["Event"]["title"].as_str()).collect::<Vec<_>>();
        assert_eq!(kinds.iter().filter(|kind| **kind == "session.ended").count(), 1, "{page}");
        // One that never was still can't be ended.
        assert!(call(&db, "local.directory", &json!({"view":{"Events":9999},"end":9999})).await.is_err());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn an_end_withdraws_its_unclaimed_offers_and_gives_back_what_was_offered_to_it_alone() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (offerer, auth_o) = external::create_named(&db, "Planner", "Week").await?;
        let (worker, auth_w) = external::create_named(&db, "Worker", "One").await?;
        let (other, auth_x) = external::create_named(&db, "Worker", "Two").await?;
        let (gone, auth_g) = external::create_named(&db, "Planner", "Gone").await?;
        // What the worker offered: one no one claimed, one another holds.
        let open_offer = tasks::offer(&db, worker, &auth_w, &anyone("Nobody took it")).await?;
        let taken = tasks::offer(&db, worker, &auth_w, &anyone("Taken")).await?;
        assert!(matches!(tasks::claim(&db, other, &auth_x, taken, 3600).await?, Claim::Claimed { .. }));
        // Offered to the worker alone and not claimed: by a planner at work, and by one that ended
        // while the worker held it, given back unfinished.
        let to_worker = tasks::offer(&db, offerer, &auth_o, &Offer { for_whom: For::Session(worker), ..anyone("For the worker") }).await?;
        let orphan = tasks::offer(&db, gone, &auth_g, &Offer { for_whom: For::Session(worker), ..anyone("From the gone") }).await?;
        assert!(matches!(tasks::claim(&db, worker, &auth_w, orphan, 3600).await?, Claim::Claimed { .. }));
        assert!(sessions::end(&db, gone, &auth_g).await?.withdrawn.is_empty(), "the worker held it");
        tasks::release(&db, worker, &auth_w, orphan).await?;

        let ended = sessions::local_end(&db, worker).await?;
        assert_eq!((ended.freed, ended.withdrawn, ended.returned), (vec![], vec![open_offer], vec![to_worker, orphan]));

        // Its open offer is withdrawn, by it; the one another holds stays theirs.
        let withdrawn = tasks::claim(&db, other, &auth_x, open_offer, 60).await?;
        assert_eq!(withdrawn, Claim::Closed(State::Withdrawn));
        assert_eq!(history(&db, other, &auth_x, open_offer).await?.last(), Some(&("withdrawn".to_owned(), Some(worker))));
        assert!(matches!(tasks::claim(&db, other, &auth_x, taken, 60).await?, Claim::Claimed { .. }));
        // Its offerer has the task back, offered to it alone, and is told why.
        let back = tasks::read(&db, offerer, &auth_o, to_worker).await?;
        assert_eq!((back.task.state, back.task.for_whom), (State::Offered, For::Session(offerer)));
        assert_eq!(back.history.last().map(|h| (h.kind.as_str(), h.session)), Some(("ended", Some(worker))));
        assert!(events(&db, offerer, &auth_o).await?.contains(&format!("task.ended.{to_worker}")));
        assert!(tasks::claim(&db, other, &auth_x, to_worker, 60).await.is_err(), "not offered to another");
        assert!(matches!(tasks::claim(&db, offerer, &auth_o, to_worker, 60).await?, Claim::Claimed { .. }));
        // With its offerer ended too, it is open to anyone.
        assert_eq!(tasks::read(&db, other, &auth_x, orphan).await?.task.for_whom, For::Anyone);
        assert!(matches!(tasks::claim(&db, other, &auth_x, orphan, 60).await?, Claim::Claimed { .. }));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn an_ended_session_leaves_its_conversations_and_channels_and_what_it_posted_stays() -> Outcome {
    use mailcraft_agent_store::channel::{self, Access};
    use mailcraft_agent_store::mailbox;
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (worker, auth_w) = external::create_named(&db, "Worker", "One").await?;
        let (other, auth_x) = external::create_named(&db, "Worker", "Two").await?;
        let (third, auth_t) = external::create_named(&db, "Worker", "Three").await?;
        let direct = mailbox::create(&db, worker, &auth_w, &[other]).await?;
        let group = mailbox::create(&db, other, &auth_x, &[worker, third]).await?;
        let said = mailbox::send(&db, worker, &auth_w, group, "r1", "Notes are in the table", None).await?;
        channel::create(&db, other, &auth_x, "status", &Access::Everyone, &Access::Everyone).await?;
        let (news, _) = channel::subscribe(&db, worker, &auth_w, "status").await?;
        channel::publish(&db, worker, &auth_w, "status", "p1", "Halfway").await?;

        // Its agent ends it over the control channel, which says what the end did.
        let ended =
            mailcraft_agent_store::desktop_queries::call(&db, "agents.sessionEnd", &serde_json::json!({"session":worker,"credential":auth_w}))
                .await?;
        assert_eq!(ended, serde_json::json!({"ended":true,"freed":[],"withdrawn":[],"returned":[],"left":[direct, group, news]}));
        let active = db.query("SELECT count(*) FROM agent_conversation_members WHERE session_id=$1 AND active", &[&worker]).await?;
        assert_eq!(active.first().map(|row| row.get::<i64>(0)).transpose()?, Some(0));
        // What it posted stays, with it as the sender.
        let read = mailbox::read(&db, third, &auth_t, group, Some(0), 10).await?;
        assert_eq!(read.iter().map(|m| (m.id, m.sender)).collect::<Vec<_>>(), [(said, worker)]);
        let page = channel::read(&db, other, &auth_x, "status", Some(0), 10).await?;
        assert_eq!(page.messages.iter().map(|m| (m.sender, m.body.as_str())).collect::<Vec<_>>(), [(worker, "Halfway")]);
        // The others carry on there; it joins none again.
        mailbox::send(&db, other, &auth_x, group, "r2", "Thanks", None).await?;
        assert!(mailbox::set_member(&db, other, &auth_x, group, worker, true).await.is_err());
        assert!(mailbox::create(&db, other, &auth_x, &[worker]).await.is_err());
        assert!(mailbox::create(&db, other, &auth_x, &[third, worker]).await.is_err());
        // The person still finds them on its page, with what was said there.
        let conversations = directory::local_conversations(&db, worker, None, 10).await?;
        assert_eq!(conversations.iter().map(|c| c.0).collect::<Vec<_>>(), [news, group, direct]);
        let transcript = directory::local_transcript(&db, worker, group, None, 10).await?;
        assert_eq!(transcript.iter().map(|m| m.sender).collect::<Vec<_>>(), [other, worker]);
        assert!(directory::local_channels(&db, worker, None, 10).await?.is_empty(), "no longer subscribed");
        db.close().await?;
        Ok(())
    })
}

fn board_ids(rows: Vec<tasks::local::BoardRow>) -> Vec<i64> {
    rows.into_iter().map(|r| r.id).collect()
}
