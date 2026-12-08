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

/// The assistant's Agents view lists every session still at work, page after page, however many
/// newer ones began and ended after it; its first page also holds the newest that ended (fork
/// issue 143).
#[test]
fn the_agents_list_reads_every_session_at_work_page_by_page() -> Result<(), Box<dyn std::error::Error>> {
    use mailcraft_agent_store::{desktop_queries::call, directory::local_agents, sessions};
    use serde_json::json;
    pollster::block_on(async {
        let root = tempfile::tempdir()?;
        let db = open(root.path()).await?;
        let mut live = Vec::new();
        for n in 0..55 {
            live.push(external::create_named(&db, "Planner", &format!("Still at work {n}")).await?.0);
        }
        let mut ended = Vec::new();
        for n in 0..25 {
            let (id, token) = external::create_named(&db, "Helper", &format!("Errand {n}")).await?;
            sessions::end(&db, id, &token).await?;
            ended.push(id);
        }
        let ids = |page: &serde_json::Value| page.as_array().map(|rows| rows.iter().filter_map(|r| r["Run"]["id"].as_i64()).collect::<Vec<_>>());
        // File › Info's newest page: 21 that ended, every one at work past it.
        let runs = ids(&call(&db, "local.directory", &json!({"view":"Runs","search":""})).await?).ok_or("no rows")?;
        assert_eq!(runs.len(), 21);
        assert!(!runs.iter().any(|id| live.contains(id)));
        let first = ids(&call(&db, "local.directory", &json!({"view":"Agents","search":""})).await?).ok_or("no rows")?;
        let newest_ended: Vec<i64> = ended.iter().rev().take(20).copied().collect();
        assert_eq!(first.get(..20), Some(&newest_ended[..]), "the newest that ended, newest first: {first:?}");
        let at_work: Vec<i64> = first.get(20..).unwrap_or_default().to_vec();
        assert_eq!(at_work, live.iter().rev().take(50).copied().collect::<Vec<_>>(), "a page of those at work");
        let before = at_work.last().copied().ok_or("no session at work")?;
        let second = ids(&call(&db, "local.directory", &json!({"view":"Agents","search":"","before":before})).await?).ok_or("no rows")?;
        assert_eq!(second, live.iter().rev().skip(50).copied().collect::<Vec<_>>(), "the rest at work, none that ended again");
        let past = second.last().copied().ok_or("no session at work")?;
        let last = ids(&call(&db, "local.directory", &json!({"view":"Agents","search":"","before":past})).await?).ok_or("no rows")?;
        assert!(last.is_empty(), "{last:?}");
        assert!(local_agents(&db, None, 0, 20).await.is_err(), "a page holds at least one");
        db.close().await?;
        Ok(())
    })
}

/// The assistant's Agents view says what a session holds and which channels it's in, however
/// many newer tasks it had a part in or newer conversations it's in (fork issue 143): the
/// board's newest page of the tasks it had a part in and the conversations' newest page each hold
/// 21, newest first.
#[test]
fn the_agents_view_reads_what_a_session_holds_and_every_channel() -> Result<(), Box<dyn std::error::Error>> {
    use mailcraft_agent_store::tasks::{self, For, Offer, local::local_held};
    use mailcraft_agent_store::{channel, desktop_queries::call, directory::local_channels, mailbox};
    use serde_json::json;
    pollster::block_on(async {
        let root = tempfile::tempdir()?;
        let db = open(root.path()).await?;
        let (lead, lead_key) = external::create_named(&db, "Lead", "Coordinate").await?;
        let (other, other_key) = external::create_named(&db, "Other", "Offer").await?;
        fn anyone(title: &str) -> Offer<'_> {
            Offer { title, body: "", for_whom: For::Anyone, origin: None, parent: None }
        }
        // The one task the lead holds, the oldest.
        let held = tasks::offer(&db, other, &other_key, &anyone("Book the room")).await?;
        tasks::claim(&db, lead, &lead_key, held, 300).await?;
        // Then 25 it offers, which workers claim: newer, and claimed too.
        let mut workers = Vec::new();
        for n in 0..4 {
            workers.push(external::create_named(&db, "Worker", &format!("Work {n}")).await?);
        }
        for n in 0..25 {
            let title = format!("Errand {n}");
            let task = tasks::offer(&db, lead, &lead_key, &anyone(&title)).await?;
            let (worker, key) = workers.get(n / 7).ok_or("no worker")?;
            tasks::claim(&db, *worker, key, task, 300).await?;
        }
        let titles = |v: &serde_json::Value| {
            v.as_array().map(|rows| rows.iter().filter_map(|r| r["Task"]["title"].as_str().map(str::to_string)).collect::<Vec<_>>())
        };
        let board = titles(&call(&db, "local.directory", &json!({"view":{"Tasks":"claimed"},"search":"","session":lead})).await?);
        assert!(board.as_ref().is_some_and(|b| b.len() == 21 && !b.iter().any(|t| t == "Book the room")), "{board:?}");
        let held_rows = titles(&call(&db, "local.directory", &json!({"view":{"Held":lead},"search":""})).await?);
        assert_eq!(held_rows, Some(vec!["Book the room".to_string()]));
        assert_eq!(local_held(&db, workers[0].0).await?.len(), 7, "each worker its own");
        assert!(local_held(&db, 0).await.is_err());

        // A channel it's in, then 25 newer direct conversations.
        channel::create(&db, lead, &lead_key, "ops", &channel::Access::Everyone, &channel::Access::Everyone).await?;
        for _ in 0..25 {
            mailbox::create(&db, lead, &lead_key, &[other]).await?;
        }
        let names = |v: &serde_json::Value| {
            v.as_array().map(|rows| rows.iter().filter_map(|r| r["Conversation"]["channel"].as_str().map(str::to_string)).collect::<Vec<_>>())
        };
        let newest = names(&call(&db, "local.directory", &json!({"view":{"Conversations":lead},"search":""})).await?);
        assert_eq!(newest, Some(Vec::new()), "the conversations' newest page: no channel");
        let channels = names(&call(&db, "local.directory", &json!({"view":{"Channels":lead},"search":""})).await?);
        assert_eq!(channels, Some(vec!["ops".to_string()]));
        // Page by page, the next under the oldest the last gave.
        let (second, _) = channel::create(&db, other, &other_key, "plans", &channel::Access::Everyone, &channel::Access::Everyone).await?;
        channel::subscribe(&db, lead, &lead_key, "plans").await?;
        let first = local_channels(&db, lead, None, 1).await?;
        assert_eq!(first, [(second, "plans".to_string())]);
        let next = local_channels(&db, lead, Some(second), 1).await?;
        assert_eq!(next.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(), ["ops"]);
        assert!(local_channels(&db, lead, next.first().map(|(id, _)| *id), 1).await?.is_empty());
        db.close().await?;
        Ok(())
    })
}
