#![cfg(any(target_os = "linux", target_os = "macos"))]

use mailcraft_agent_store::{
    directory::{local_events, local_page},
    external, open,
};

#[test]
fn desktop_directory_searches_and_pages_named_runs_after_restart() -> Result<(), Box<dyn std::error::Error>> {
    pollster::block_on(async {
        let root = tempfile::tempdir()?;
        let db = open(root.path()).await?;
        let (first, _) = external::create_named(&db, "Planner", "Review agenda").await?;
        let (second, _) = external::create_named(&db, "Reviewer", "Confirm dates").await?;
        assert!(external::create_named(&db, "invalid\nlabel", "").await.is_err());
        db.query("INSERT INTO agent_events(session_id,kind) VALUES ($1,'review.finished'),($2,'other.finished')", &[&first, &second]).await?;
        db.close().await?;
        let db = open(root.path()).await?;
        let page = local_page(&db, "review", None, 1).await?;
        assert_eq!(page[0].id, second);
        let next = local_page(&db, "Review", Some(second), 1).await?;
        assert_eq!(next[0].id, first);
        assert_eq!(next[0].agent, "Planner");
        assert_eq!(next[0].run, "Review agenda");
        assert!(next[0].last_event >= next[0].started);
        assert!(local_page(&db, "%", None, 10).await?.is_empty());
        assert!(local_page(&db, "", Some(first), 1).await?.is_empty());
        let newest = local_events(&db, first, None, 1).await?;
        assert_eq!(newest.len(), 1);
        assert_eq!(newest[0].kind, "review.finished");
        assert_eq!(newest[0].at, next[0].last_event);
        db.query("INSERT INTO agent_events(session_id,kind) VALUES ($1,'review.reopened')", &[&first]).await?;
        let older = local_events(&db, first, Some(newest[0].id), 10).await?;
        assert_eq!(older.len(), 1);
        assert_eq!(older[0].kind, "session.started");
        assert!(local_events(&db, first, Some(older[0].id), 10).await?.is_empty());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn local_group_transcript_pages_survive_restart_and_respect_current_membership() -> Result<(), Box<dyn std::error::Error>> {
    use mailcraft_agent_store::{directory, external, mailbox, open};
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("transcript");
        let db = open(&path).await?;
        let (a, token) = external::create(&db).await?;
        let (b, _) = external::create(&db).await?;
        let (c, _) = external::create(&db).await?;
        let (outside, _) = external::create(&db).await?;
        let group = mailbox::create(&db, a, &token, &[b, c]).await?;
        let direct = mailbox::create(&db, a, &token, &[b]).await?;
        let first = mailbox::send(&db, a, &token, group, "first", "First message", None).await?;
        let second = mailbox::send(&db, a, &token, group, "reply", "Second message", Some(first)).await?;
        mailbox::send(&db, a, &token, direct, "direct", "Private message", None).await?;
        db.close().await?;
        let db = open(&path).await?;
        assert_eq!(directory::local_conversations(&db, c, None, 20).await?, [(group, true, None)]);
        let newest = directory::local_transcript(&db, c, group, None, 1).await?;
        assert_eq!((newest[0].id, newest[0].reply_to, newest[0].sender), (second, Some(first), a));
        mailbox::send(&db, a, &token, group, "new", "New arrival", None).await?;
        let older = directory::local_transcript(&db, c, group, Some(second), 20).await?;
        assert_eq!(older.len(), 1);
        assert_eq!(older[0].body, "First message");
        assert!(directory::local_transcript(&db, c, direct, None, 20).await?.is_empty());
        assert!(directory::local_transcript(&db, outside, group, None, 20).await?.is_empty());
        mailbox::set_member(&db, a, &token, group, c, false).await?;
        assert!(directory::local_transcript(&db, c, group, None, 20).await?.is_empty());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn external_directory_requires_held_credentials_after_restart() -> Result<(), Box<dyn std::error::Error>> {
    use mailcraft_agent_store::directory::external_page;
    pollster::block_on(async {
        let root = tempfile::tempdir()?;
        let db = open(root.path()).await?;
        let (first, one) = external::create_named(&db, "Independent", "First review").await?;
        let (foreign, other) = external::create_named(&db, "Independent", "Private review").await?;
        let (second, two) = external::create_named(&db, "Independent", "Second review").await?;
        db.close().await?;
        let db = open(root.path()).await?;
        // An owner written with the original PostgreSQL digest still matches its credential.
        let legacy = "00000000-0000-4000-8000-000000000000";
        let owner = db.query("SELECT 'external:' || encode(sha256(convert_to($1, 'UTF8')), 'hex')", &[&legacy]).await?[0].get::<String>(0)?;
        let legacy_id = mailcraft_agent_store::start_session(&db, &owner).await?;
        assert_eq!(external_page(&db, &[legacy], "", None, 5).await?[0].id, legacy_id);
        let tokens = [one.as_str(), two.as_str()];
        let newest = external_page(&db, &tokens, "REVIEW", None, 1).await?;
        assert_eq!((newest[0].id, newest[0].agent.as_str(), newest[0].run.as_str()), (second, "Independent", "Second review"));
        assert!(newest[0].last_event >= newest[0].started);
        let older = external_page(&db, &tokens, "", Some(second), 1).await?;
        assert_eq!(older[0].id, first);
        assert!(external_page(&db, &tokens, "Private", None, 5).await?.is_empty());
        assert!(external_page(&db, &tokens, &foreign.to_string(), None, 5).await?.is_empty());
        assert_eq!(external_page(&db, &[&other], "", None, 5).await?.len(), 1);
        assert!(external_page(&db, &[], "", None, 5).await.is_err());
        assert!(external_page(&db, &["invalid"], "", None, 5).await.is_err());
        assert!(external_page(&db, &[&"0".repeat(36)], "", None, 5).await?.is_empty());
        assert!(external::events_after(&db, foreign, &one, 0, 5).await.is_err());
        assert_eq!(external::events_after(&db, older[0].id, &one, 0, 5).await?[0].1, "session.started");
        db.close().await?;
        Ok(())
    })
}
