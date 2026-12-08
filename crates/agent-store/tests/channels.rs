//! Named channels: who may publish and subscribe, delivery once, catching up, limits, rollback
//! and backups.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use mailcraft_agent_store::channel::{self, Access, KEPT_MESSAGES};
use mailcraft_agent_store::{PGlite, backup, external, mailbox, open};
use std::sync::mpsc::Receiver;
use std::time::Duration;

type Outcome = Result<(), Box<dyn std::error::Error>>;

/// Every channel notice's payload, as the database sends it.
async fn notices(db: &PGlite) -> Result<Receiver<String>, mailcraft_agent_store::StoreError> {
    let (notify, wakes) = std::sync::mpsc::channel();
    db.listen(channel::NOTIFICATION, move |payload| {
        let _ = notify.send(payload.to_owned());
    })
    .await?;
    Ok(wakes)
}

#[test]
fn three_subscribers_each_receive_a_fourth_sessions_publish_once() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create(&db).await?;
        let (b, auth_b) = external::create(&db).await?;
        let (c, auth_c) = external::create(&db).await?;
        let (d, auth_d) = external::create(&db).await?;
        let (e, auth_e) = external::create(&db).await?;
        let (tasks, created) = channel::create(&db, a, &auth_a, "tasks", &Access::Listed(vec![d]), &Access::Listed(vec![b, c])).await?;
        assert!(created);
        assert!(channel::create(&db, a, &auth_b, "other", &Access::Everyone, &Access::Everyone).await.is_err(), "another session's credential");
        let wakes = notices(&db).await?;
        for (session, credential) in [(a, &auth_a), (b, &auth_b), (c, &auth_c)] {
            assert_eq!(channel::subscribe(&db, session, credential, "tasks").await?, (tasks, 0));
        }
        // The outsider is refused both, as if there were no such channel; so is a subscriber
        // that wasn't listed to publish, and a publisher that wasn't listed to subscribe.
        assert!(channel::subscribe(&db, e, &auth_e, "tasks").await.is_err());
        assert!(channel::publish(&db, e, &auth_e, "tasks", "e", "Take this").await.is_err());
        assert!(channel::read(&db, e, &auth_e, "tasks", Some(0), 8).await.is_err());
        assert!(channel::publish(&db, b, &auth_b, "tasks", "b", "Take this").await.is_err());
        assert!(channel::subscribe(&db, d, &auth_d, "tasks").await.is_err());
        assert!(channel::read(&db, d, &auth_d, "tasks", Some(0), 8).await.is_err());

        let sent = channel::publish(&db, d, &auth_d, "tasks", "offer-1", "Task 7 is offered").await?;
        assert_eq!((sent.channel, sent.position), (tasks, 1));
        // The notice carries the channel and the row ID only.
        assert_eq!(wakes.recv_timeout(Duration::from_secs(5))?, format!("{tasks}:{}", sent.message));
        // A retry returns the same message and wakes no one again.
        assert_eq!(channel::publish(&db, d, &auth_d, "tasks", "offer-1", "Task 7 is offered").await?, sent);
        assert!(channel::publish(&db, d, &auth_d, "tasks", "offer-1", "Something else").await.is_err());
        for (session, credential) in [(a, &auth_a), (b, &auth_b), (c, &auth_c)] {
            let page = channel::read(&db, session, credential, "tasks", None, 8).await?;
            assert_eq!(page.missed, 0);
            assert_eq!(page.messages, [channel::ChannelMessage { id: sent.message, position: 1, sender: d, body: "Task 7 is offered".into() }]);
            assert_eq!(channel::acknowledge(&db, session, credential, "tasks", 1).await?, 1);
            assert!(channel::read(&db, session, credential, "tasks", None, 8).await?.messages.is_empty(), "received once");
        }
        assert!(channel::acknowledge(&db, a, &auth_a, "tasks", 2).await.is_err(), "not published yet");
        assert!(wakes.try_recv().is_err());

        // The mailbox's own functions don't reach a channel.
        assert!(mailbox::send(&db, a, &auth_a, tasks, "mail", "Around the rules", None).await.is_err());
        assert!(mailbox::read(&db, b, &auth_b, tasks, Some(0), 8).await.is_err());
        assert!(mailbox::acknowledge(&db, b, &auth_b, tasks, sent.message).await.is_err());
        assert!(mailbox::set_member(&db, a, &auth_a, tasks, e, true).await.is_err());
        assert!(mailbox::list(&db, a, &auth_a, None, 10).await?.is_empty());

        // Unsubscribed, a session reads nothing more; subscribed again, it starts from now.
        channel::unsubscribe(&db, c, &auth_c, "tasks").await?;
        assert!(channel::read(&db, c, &auth_c, "tasks", None, 8).await.is_err());
        channel::publish(&db, d, &auth_d, "tasks", "offer-2", "Task 8 is offered").await?;
        assert_eq!(channel::subscribe(&db, c, &auth_c, "tasks").await?, (tasks, 2));
        assert!(channel::read(&db, c, &auth_c, "tasks", None, 8).await?.messages.is_empty());
        assert_eq!(channel::read(&db, c, &auth_c, "tasks", Some(0), 8).await?.messages.len(), 2);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn concurrent_publishes_take_positions_in_commit_order() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(folder.path()).await?;
        let (one, auth_one) = external::create(&db).await?;
        let (two, auth_two) = external::create(&db).await?;
        channel::create(&db, one, &auth_one, "race", &Access::Everyone, &Access::Everyone).await?;
        for round in 0..4 {
            let (first, second) = futures::future::join(
                channel::publish(&db, one, &auth_one, "race", &format!("one-{round}"), "From one"),
                channel::publish(&db, two, &auth_two, "race", &format!("two-{round}"), "From two"),
            )
            .await;
            let mut both = [first?, second?];
            both.sort_by_key(|sent| sent.position);
            assert_eq!([both[0].position, both[1].position], [2 * round + 1, 2 * round + 2]);
            assert!(both[0].message < both[1].message, "positions follow the order messages were written");
        }
        let page = channel::read(&db, one, &auth_one, "race", Some(0), 8).await?;
        assert_eq!(page.messages.iter().map(|m| m.position).collect::<Vec<_>>(), (1..=8).collect::<Vec<_>>());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_subscriber_that_was_away_catches_up_after_a_restart() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("agents");
        let db = open(&path).await?;
        let (owner, auth_owner) = external::create(&db).await?;
        let (late, auth_late) = external::create(&db).await?;
        channel::create(&db, owner, &auth_owner, "advice", &Access::Everyone, &Access::Everyone).await?;
        channel::subscribe(&db, late, &auth_late, "advice").await?;
        let first = channel::publish(&db, owner, &auth_owner, "advice", "1", "Ask about dates").await?;
        assert_eq!(channel::read(&db, late, &auth_late, "advice", None, 8).await?.messages.len(), 1);
        channel::acknowledge(&db, late, &auth_late, "advice", first.position).await?;
        db.close().await?;

        // While the subscriber is away, two more are published, across another restart.
        let db = open(&path).await?;
        let second = channel::publish(&db, owner, &auth_owner, "advice", "2", "Dates are settled").await?;
        db.close().await?;
        let db = open(&path).await?;
        let third = channel::publish(&db, owner, &auth_owner, "advice", "3", "Room booked").await?;
        db.close().await?;

        let db = open(&path).await?;
        let page = channel::read(&db, late, &auth_late, "advice", None, 8).await?;
        assert_eq!(page.missed, 0);
        assert_eq!(page.messages.iter().map(|m| (m.id, m.position)).collect::<Vec<_>>(), [(second.message, 2), (third.message, 3)]);
        // Paged, then acknowledged: nothing is shown twice.
        let one = channel::read(&db, late, &auth_late, "advice", None, 1).await?;
        assert_eq!(one.messages[0].position, 2);
        channel::acknowledge(&db, late, &auth_late, "advice", 2).await?;
        assert_eq!(channel::read(&db, late, &auth_late, "advice", None, 8).await?.messages[0].position, 3);
        channel::acknowledge(&db, late, &auth_late, "advice", 3).await?;
        assert_eq!(channel::acknowledge(&db, late, &auth_late, "advice", 1).await?, 3, "a cursor never goes back");
        assert!(channel::read(&db, late, &auth_late, "advice", None, 8).await?.messages.is_empty());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_rolled_back_publish_reaches_no_one_and_takes_no_position() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(folder.path()).await?;
        let (owner, auth_owner) = external::create(&db).await?;
        let (reader, auth_reader) = external::create(&db).await?;
        channel::create(&db, owner, &auth_owner, "done", &Access::Listed(Vec::new()), &Access::Listed(vec![reader])).await?;
        channel::subscribe(&db, reader, &auth_reader, "done").await?;
        // Fail at commit, once the message, its position and its notice are all staged.
        db.exec(
            "CREATE TABLE permitted_request(id TEXT PRIMARY KEY);
             ALTER TABLE agent_messages ADD CONSTRAINT fixture_commit_check FOREIGN KEY (request_id) REFERENCES permitted_request(id) DEFERRABLE INITIALLY DEFERRED",
        )
        .await?;
        let wakes = notices(&db).await?;
        let error = channel::publish(&db, owner, &auth_owner, "done", "retry", "Task 7 done").await.err().ok_or("the publish committed")?;
        assert!(error.to_string().contains("fixture_commit_check"), "{error}");
        assert!(wakes.recv_timeout(Duration::from_millis(500)).is_err(), "a rolled-back publish woke someone");
        let page = channel::read(&db, reader, &auth_reader, "done", Some(0), 8).await?;
        assert!(page.messages.is_empty());
        assert_eq!(page.missed, 0);
        db.exec("INSERT INTO permitted_request VALUES ('retry')").await?;
        let sent = channel::publish(&db, owner, &auth_owner, "done", "retry", "Task 7 done").await?;
        assert_eq!(sent.position, 1, "the failed publish took no position");
        assert_eq!(wakes.recv_timeout(Duration::from_secs(5))?, format!("{}:{}", sent.channel, sent.message));
        assert_eq!(channel::read(&db, reader, &auth_reader, "done", None, 8).await?.messages.len(), 1);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_subscriber_that_fell_behind_is_told_how_many_it_missed() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(folder.path()).await?;
        let (owner, auth_owner) = external::create(&db).await?;
        let (slow, auth_slow) = external::create(&db).await?;
        channel::create(&db, owner, &auth_owner, "busy", &Access::Everyone, &Access::Everyone).await?;
        channel::subscribe(&db, slow, &auth_slow, "busy").await?;
        let extra = 4;
        for n in 1..=KEPT_MESSAGES + extra {
            channel::publish(&db, owner, &auth_owner, "busy", &n.to_string(), &format!("Update {n}")).await?;
        }
        let page = channel::read(&db, slow, &auth_slow, "busy", None, 8).await?;
        assert_eq!(page.missed, extra);
        assert_eq!(page.messages[0].position, extra + 1);
        assert_eq!(page.messages[0].body, format!("Update {}", extra + 1));
        let kept = db.query("SELECT count(*) FROM agent_messages WHERE conversation=$1", &[&page.channel]).await?;
        assert_eq!(kept.first().ok_or("no count")?.get::<i64>(0)?, KEPT_MESSAGES);
        // Caught up past the gap, it's no longer told.
        channel::acknowledge(&db, slow, &auth_slow, "busy", extra + 1).await?;
        assert_eq!(channel::read(&db, slow, &auth_slow, "busy", None, 8).await?.missed, 0);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn channels_keep_their_limits() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(folder.path()).await?;
        let (owner, auth_owner) = external::create(&db).await?;
        let (other, auth_other) = external::create(&db).await?;
        let open_to_all = Access::Everyone;
        for n in 0..channel::CHANNELS_PER_OWNER {
            channel::create(&db, owner, &auth_owner, &format!("c{n}"), &open_to_all, &open_to_all).await?;
        }
        assert!(channel::create(&db, owner, &auth_owner, "one-more", &open_to_all, &open_to_all).await.is_err());
        // Created again by its owner, a channel is returned as it is; by another, refused.
        let (_, created) = channel::create(&db, owner, &auth_owner, "c0", &open_to_all, &open_to_all).await?;
        assert!(!created);
        assert!(channel::create(&db, other, &auth_other, "c0", &open_to_all, &open_to_all).await.is_err());
        assert!(channel::create(&db, other, &auth_other, "Bad Name", &open_to_all, &open_to_all).await.is_err());
        let too_big = "x".repeat(channel::MESSAGE_BYTES + 1);
        assert!(channel::publish(&db, owner, &auth_owner, "c0", "big", &too_big).await.is_err());
        channel::publish(&db, owner, &auth_owner, "c0", "fits", &too_big[1..]).await?;
        // The owner is the first subscriber; the rest fill the channel.
        for _ in 1..channel::SUBSCRIBERS_PER_CHANNEL {
            let (session, credential) = external::create(&db).await?;
            channel::subscribe(&db, session, &credential, "c0").await?;
        }
        assert!(channel::subscribe(&db, other, &auth_other, "c0").await.is_err());
        channel::unsubscribe(&db, owner, &auth_owner, "c0").await?;
        channel::subscribe(&db, other, &auth_other, "c0").await?;
        db.close().await?;
        Ok(())
    })
}

/// With its owner subscribed, a channel takes every session its owner listed to subscribe, and
/// a list longer than that is refused.
#[test]
fn every_listed_subscriber_can_subscribe_beside_the_owner() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(folder.path()).await?;
        let (owner, auth_owner) = external::create(&db).await?;
        let mut listed = Vec::new();
        for _ in 0..channel::LISTED_SESSIONS {
            listed.push(external::create(&db).await?);
        }
        let ids: Vec<i64> = listed.iter().map(|(id, _)| *id).collect();
        let (extra, _) = external::create(&db).await?;
        let too_many = Access::Listed(ids.iter().copied().chain([extra]).collect());
        assert!(channel::create(&db, owner, &auth_owner, "crowd", &Access::Listed(Vec::new()), &too_many).await.is_err());
        channel::create(&db, owner, &auth_owner, "crowd", &Access::Listed(Vec::new()), &Access::Listed(ids)).await?;
        for (session, credential) in &listed {
            channel::subscribe(&db, *session, credential, "crowd").await?;
        }
        db.close().await?;
        Ok(())
    })
}

#[test]
fn channels_are_backed_up_and_a_backup_from_before_them_restores() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(folder.path()).await?;
        let (owner, auth_owner) = external::create(&db).await?;
        let (reader, auth_reader) = external::create(&db).await?;
        channel::create(&db, owner, &auth_owner, "kept", &Access::Listed(vec![reader]), &Access::Listed(vec![reader])).await?;
        channel::subscribe(&db, reader, &auth_reader, "kept").await?;
        channel::publish(&db, reader, &auth_reader, "kept", "1", "Before the backup").await?;
        let saved = backup::save(&db).await?;
        let envelope: serde_json::Value = serde_json::from_slice(&saved)?;
        assert_eq!(envelope["tables"]["agent_channels"][0]["name"], "kept");
        assert_eq!(envelope["tables"]["agent_channel_grants"].as_array().map(Vec::len), Some(1));
        channel::publish(&db, reader, &auth_reader, "kept", "2", "After the backup").await?;
        backup::restore(&db, &saved).await?;
        let page = channel::read(&db, reader, &auth_reader, "kept", Some(0), 8).await?;
        assert_eq!(page.messages.iter().map(|m| m.body.as_str()).collect::<Vec<_>>(), ["Before the backup"]);
        // The next publish carries on from the restored count.
        assert_eq!(channel::publish(&db, reader, &auth_reader, "kept", "3", "Restored").await?.position, 2);

        // A backup saved at version 1, before channels: no channel tables, no positions.
        let mut old = envelope.clone();
        let tables = old["tables"].as_object_mut().ok_or("no tables")?;
        tables.remove("agent_channels");
        tables.remove("agent_channel_grants");
        for name in ["agent_conversations", "agent_conversation_members", "agent_messages"] {
            tables.insert(name.into(), serde_json::json!([]));
        }
        old["schema"] = serde_json::json!(1);
        let bytes = serde_json::to_vec(&old["tables"])?;
        let rows = db.query("SELECT encode(sha256($1::bytea),'hex')", &[&bytes]).await?;
        old["sha256"] = serde_json::json!(rows.first().ok_or("no digest")?.get::<String>(0)?);
        backup::restore(&db, &serde_json::to_vec(&old)?).await?;
        assert!(channel::read(&db, reader, &auth_reader, "kept", Some(0), 8).await.is_err(), "no channel after restoring");
        assert!(channel::create(&db, owner, &auth_owner, "kept", &Access::Everyone, &Access::Everyone).await?.1);
        // The same backup claiming this version is incomplete, and refused.
        old["schema"] = envelope["schema"].clone();
        assert!(backup::restore(&db, &serde_json::to_vec(&old)?).await.is_err());
        db.close().await?;
        Ok(())
    })
}
