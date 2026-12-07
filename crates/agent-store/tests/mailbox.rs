#![cfg(any(target_os = "linux", target_os = "macos"))]

use mailcraft_agent_store::{external, mailbox, open};

#[test]
fn direct_and_group_membership_is_private_and_paged() -> Result<(), Box<dyn std::error::Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create(&db).await?;
        let (b, auth_b) = external::create(&db).await?;
        let (c, auth_c) = external::create(&db).await?;
        let (d, auth_d) = external::create(&db).await?;
        let direct = mailbox::create(&db, a, &auth_a, &[b]).await?;
        let group = mailbox::create(&db, b, &auth_b, &[a, c]).await?;
        assert!(mailbox::create(&db, a, &auth_b, &[d]).await.is_err());
        assert!(mailbox::create(&db, a, &auth_a, &[b, i64::MAX]).await.is_err());
        assert_eq!(mailbox::list(&db, a, &auth_a, None, 1).await?, [(group, true)]);
        assert_eq!(mailbox::list(&db, a, &auth_a, Some(group), 1).await?, [(direct, false)]);
        assert_eq!(mailbox::list(&db, c, &auth_c, None, 10).await?, [(group, true)]);
        assert!(mailbox::list(&db, d, &auth_d, None, 10).await?.is_empty());
        assert!(mailbox::list(&db, a, &auth_d, None, 10).await.is_err());
        let (notify, wakes) = std::sync::mpsc::channel();
        db.listen("mailcraft_agent_messages", move |s| {
            let _ = notify.send(s.to_owned());
        })
        .await?;
        let message = mailbox::send(&db, a, &auth_a, direct, "request", "Please check", None).await?;
        assert_eq!(wakes.recv_timeout(std::time::Duration::from_secs(5))?, message.to_string());
        assert_eq!(mailbox::send(&db, a, &auth_a, direct, "request", "Please check", None).await?, message);
        assert!(mailbox::send(&db, a, &auth_a, direct, "request", "Different", None).await.is_err());
        assert!(mailbox::send(&db, d, &auth_d, direct, "outside", "Hello", None).await.is_err());
        assert!(mailbox::read(&db, d, &auth_d, direct, Some(0), 10).await.is_err());
        assert!(mailbox::send(&db, a, &auth_a, group, "bad-reply", "Wrong conversation", Some(message)).await.is_err());
        let reply = mailbox::send(&db, b, &auth_b, direct, "reply", "Checked", Some(message)).await?;
        assert_eq!(wakes.recv_timeout(std::time::Duration::from_secs(5))?, reply.to_string());
        let update = mailbox::send(&db, c, &auth_c, group, "group", "Group update", None).await?;
        assert_eq!(wakes.recv_timeout(std::time::Duration::from_secs(5))?, update.to_string());
        assert!(wakes.try_recv().is_err());
        assert_eq!(mailbox::acknowledge(&db, a, &auth_a, direct, reply).await?, reply);
        assert_eq!(mailbox::acknowledge(&db, a, &auth_a, direct, message).await?, reply);
        assert!(mailbox::acknowledge(&db, a, &auth_a, direct, update).await.is_err());
        assert!(mailbox::acknowledge(&db, d, &auth_d, direct, reply).await.is_err());
        db.close().await?;
        let db = open(&folder.path().join("agents")).await?;
        assert!(mailbox::read(&db, a, &auth_a, direct, None, 10).await?.is_empty());
        assert_eq!(mailbox::read(&db, b, &auth_b, direct, None, 10).await?.len(), 2);
        let replies = mailbox::read(&db, a, &auth_a, direct, Some(message), 1).await?;
        assert_eq!(replies, [mailbox::Message { id: reply, sender: b, body: "Checked".into(), reply_to: Some(message) }]);
        assert!(mailbox::read(&db, a, &auth_a, direct, Some(reply), 10).await?.is_empty());
        for (member, credential) in [(a, &auth_a), (b, &auth_b), (c, &auth_c)] {
            let messages = mailbox::read(&db, member, credential, group, Some(0), 10).await?;
            assert_eq!(messages.len(), 1);
            assert_eq!(messages[0].id, update);
        }
        assert!(mailbox::set_member(&db, a, &auth_a, group, c, false).await.is_err());
        assert!(mailbox::set_member(&db, a, &auth_a, direct, d, true).await.is_err());
        mailbox::set_member(&db, b, &auth_b, group, c, false).await?;
        assert!(mailbox::list(&db, c, &auth_c, None, 10).await?.is_empty());
        assert!(mailbox::read(&db, c, &auth_c, group, None, 10).await.is_err());
        assert!(mailbox::send(&db, c, &auth_c, group, "removed", "After removal", None).await.is_err());
        assert!(mailbox::acknowledge(&db, c, &auth_c, group, update).await.is_err());
        mailbox::set_member(&db, b, &auth_b, group, d, true).await?;
        assert_eq!(mailbox::read(&db, d, &auth_d, group, None, 10).await?[0].sender, c);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_reader_paging_during_concurrent_sends_sees_both_messages_in_commit_order() -> Result<(), Box<dyn std::error::Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create(&db).await?;
        let (b, auth_b) = external::create(&db).await?;
        let conversation = mailbox::create(&db, a, &auth_a, &[b]).await?;
        let (notify, wakes) = std::sync::mpsc::channel();
        db.listen("mailcraft_agent_messages", move |id| {
            let _ = notify.send(id.to_owned());
        })
        .await?;
        std::thread::scope(|threads| -> Result<(), Box<dyn std::error::Error>> {
            let senders = threads.spawn(|| {
                pollster::block_on(futures::future::join(
                    mailbox::send(&db, a, &auth_a, conversation, "one", "First sender", None),
                    mailbox::send(&db, b, &auth_b, conversation, "two", "Second sender", None),
                ))
            });
            let mut cursor = 0;
            let mut received = Vec::new();
            for _ in 0..2 {
                let notified = wakes.recv_timeout(std::time::Duration::from_secs(10))?.parse::<i64>()?;
                let page = pollster::block_on(mailbox::read(&db, b, &auth_b, conversation, Some(cursor), 1))?;
                assert_eq!(page.len(), 1);
                assert_eq!(page[0].id, notified);
                assert!(page[0].id > cursor);
                cursor = page[0].id;
                received.push(cursor);
            }
            let (one, two) = senders.join().unwrap();
            let mut sent = [one?, two?];
            sent.sort_unstable();
            assert_eq!(received, sent);
            Ok(())
        })?;
        db.close().await?;
        Ok(())
    })
}

#[test]
fn linked_replies_stop_at_the_limit_and_retries_still_work() -> Result<(), Box<dyn std::error::Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let a = external::create(&db).await?;
        let b = external::create(&db).await?;
        let group = mailbox::create(&db, a.0, &a.1, &[b.0]).await?;
        let mut parent = mailbox::send(&db, a.0, &a.1, group, "start", "Question", None).await?;
        for n in 1..=16 {
            let sender = if n % 2 == 1 { &b } else { &a };
            let key = format!("reply-{n}");
            let id = mailbox::send(&db, sender.0, &sender.1, group, &key, "Answer", Some(parent)).await?;
            if n == 16 {
                assert_eq!(mailbox::send(&db, sender.0, &sender.1, group, &key, "Answer", Some(parent)).await?, id);
            }
            parent = id;
        }
        assert!(mailbox::send(&db, b.0, &b.1, group, "excess", "Answer", Some(parent)).await.is_err());
        assert!(mailbox::read(&db, a.0, &a.1, group, Some(parent), 8).await?.is_empty());
        mailbox::send(&db, a.0, &a.1, group, "new", "New question", None).await?;
        db.close().await?;
        Ok(())
    })
}

#[test]
fn failed_commit_neither_delivers_nor_consumes_the_request_id() -> Result<(), Box<dyn std::error::Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(folder.path()).await?;
        let (sender, token) = external::create(&db).await?;
        let (recipient, reader) = external::create(&db).await?;
        let conversation = mailbox::create(&db, sender, &token, &[recipient]).await?;
        // Defer failure until both the message and its notification have been staged.
        db.exec(
            "CREATE TABLE permitted_request(id TEXT PRIMARY KEY);
                 ALTER TABLE agent_messages ADD CONSTRAINT fixture_commit_check FOREIGN KEY (request_id) REFERENCES permitted_request(id) DEFERRABLE INITIALLY DEFERRED",
        )
        .await?;
        let (notify, wakes) = std::sync::mpsc::channel();
        db.listen("mailcraft_agent_messages", move |id| {
            let _ = notify.send(id.to_owned());
        })
        .await?;
        let error = mailbox::send(&db, sender, &token, conversation, "retry", "Question", None).await.unwrap_err();
        assert!(error.to_string().contains("fixture_commit_check"), "{error}");
        assert!(mailbox::read(&db, recipient, &reader, conversation, None, 10).await?.is_empty());
        db.exec("INSERT INTO permitted_request VALUES ('retry')").await?;
        let id = mailbox::send(&db, sender, &token, conversation, "retry", "Question", None).await?;
        assert_eq!(wakes.recv_timeout(std::time::Duration::from_secs(5))?, id.to_string());
        let rows = mailbox::read(&db, recipient, &reader, conversation, None, 10).await?;
        assert_eq!(rows.iter().map(|row| row.id).collect::<Vec<_>>(), [id]);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn concurrent_authenticated_queries_keep_their_own_statement() -> Result<(), Box<dyn std::error::Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create(&db).await?;
        let (b, auth_b) = external::create(&db).await?;
        let conversation = mailbox::create(&db, a, &auth_a, &[b]).await?;
        let owner = external::resume(&db, a, &auth_a).await?.ok_or("session unavailable")?;
        for _ in 0..8 {
            let results = futures::future::join_all((0..8).map(|_| async {
                futures::join!(external::resume(&db, a, &auth_a), external::resume(&db, a, &auth_b), mailbox::list(&db, b, &auth_b, None, 1))
            }))
            .await;
            for (authorized, rejected, conversations) in results {
                assert_eq!(authorized?.as_ref(), Some(&owner));
                assert_eq!(rejected?, None);
                assert_eq!(conversations?, [(conversation, false)]);
            }
        }
        db.close().await?;
        Ok(())
    })
}
