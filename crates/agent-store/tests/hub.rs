//! The business hub's deals: saved by the window, read by authenticated agent sessions (less what
//! names an account kept from them), changed by an agent only through the calls the window makes
//! once the person allowed them; kept across a restart and through a backup and its restore.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use mailcraft_agent_store::hub::{self, Fields, Link, Write};
use mailcraft_agent_store::{backup, external, open};

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn rebrand() -> Fields {
    Fields {
        title: "Studio rebrand".into(),
        organisation: "Northwind Films".into(),
        contact: Some(("sample".into(), "card-zoe@sample.mailcraft".into())),
        stage: "proposal".into(),
        value: Some(("12500.00".into(), "EUR".into())),
        next_step: Some("2026-12-14".into()),
    }
}

fn link(kind: &str, account: &str, item: &str) -> Link {
    Link { kind: kind.into(), account: account.into(), item: item.into(), message_id: None }
}

#[test]
fn the_windows_deals_are_read_by_sessions_and_kept_across_a_restart_and_a_restore() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let cluster = folder.path().join("agents");
        let db = open(&cluster).await?;
        let writes = [
            Write::Save { uid: "deal-1".into(), fields: rebrand() },
            Write::Link { deal: "deal-1".into(), link: link("message", "sample", "sample:1:4:INBOX") },
            Write::Link { deal: "deal-1".into(), link: link("task", "sample", "task-call@mailcraft") },
            // Linked twice, kept once.
            Write::Link { deal: "deal-1".into(), link: link("task", "sample", "task-call@mailcraft") },
            Write::Save { uid: "deal-2".into(), fields: Fields { title: "Archive tidy".into(), stage: "lead".into(), ..Fields::default() } },
            Write::Link { deal: "deal-2".into(), link: link("message", "work", "work:1:9:INBOX") },
        ];
        let deals = hub::local_apply(&db, &writes).await?;
        assert_eq!(deals.len(), 2);
        assert_eq!(deals[0].fields, rebrand());
        assert_eq!(deals[0].links.len(), 2);
        assert_eq!(deals[0].changed_by, None, "the person's own");

        // A write that breaks a rule saves none of its batch.
        let bad = [
            Write::Save { uid: "deal-3".into(), fields: Fields { title: "Fine".into(), stage: "lead".into(), ..Fields::default() } },
            Write::Link { deal: "deal-missing".into(), link: link("task", "sample", "t") },
        ];
        assert!(hub::local_apply(&db, &bad).await.is_err());
        assert_eq!(hub::local_apply(&db, &[]).await?.len(), 2);

        // A session reads them with its own credential; the window names the accounts kept from
        // agents, and a deal naming one is left out whole.
        let (session, credential) = external::create_named(&db, "Planner", "Pipeline").await?;
        let (_, other) = external::create(&db).await?;
        assert!(hub::read(&db, session, &other, &[]).await.is_err());
        assert_eq!(hub::read(&db, session, &credential, &[]).await?.len(), 2);
        let seen = hub::read(&db, session, &credential, &["work".to_owned()]).await?;
        assert_eq!(seen.iter().map(|d| d.uid.as_str()).collect::<Vec<_>>(), ["deal-1"]);
        assert!(hub::read(&db, session, &credential, &["sample".to_owned()]).await?.iter().all(|d| d.uid != "deal-1"), "its contact's account");

        // Restarted, the deals are there.
        db.close().await?;
        let db = open(&cluster).await?;
        let deals = hub::local_apply(&db, &[]).await?;
        assert_eq!((deals.len(), &deals[0].fields, deals[0].links.len()), (2, &rebrand(), 2));

        // Backed up and restored over later changes, they are as they were.
        let saved = backup::save(&db).await?;
        let won = Fields { stage: "won".into(), ..rebrand() };
        hub::local_apply(&db, &[Write::Save { uid: "deal-1".into(), fields: won }]).await?;
        backup::restore(&db, &saved).await?;
        let deals = hub::local_apply(&db, &[]).await?;
        assert_eq!((deals.len(), deals[0].fields.stage.as_str(), deals[1].links.len()), (2, "proposal", 1));
        // A deal made after the restore takes a new number.
        let more = [Write::Save { uid: "deal-4".into(), fields: Fields { title: "After".into(), stage: "lead".into(), ..Fields::default() } }];
        assert_eq!(hub::local_apply(&db, &more).await?.len(), 3);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn an_agents_allowed_change_is_its_sessions_and_checked() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (session, credential) = external::create_named(&db, "Planner", "Pipeline").await?;
        let (_, other) = external::create(&db).await?;
        let uid = hub::agent_save(&db, session, &credential, None, &rebrand(), &[]).await?;
        assert!(uid.starts_with("deal-") && hub::uid_ok(&uid), "{uid}");
        // Someone else's credential changes nothing; a deal that isn't there isn't made by a change.
        assert!(hub::agent_save(&db, session, &other, Some(&uid), &rebrand(), &[]).await.is_err());
        assert!(hub::agent_save(&db, session, &credential, Some("deal-none"), &rebrand(), &[]).await.is_err());
        let won = Fields { stage: "won".into(), value: None, ..rebrand() };
        assert_eq!(hub::agent_save(&db, session, &credential, Some(&uid), &won, &[]).await?, uid);
        assert!(hub::agent_link(&db, session, &credential, &uid, &link("message", "sample", "sample:1:4:INBOX"), &[]).await?);
        assert!(!hub::agent_link(&db, session, &credential, &uid, &link("message", "sample", "sample:1:4:INBOX"), &[]).await?);
        assert!(hub::agent_link(&db, session, &credential, &uid, &link("message", "sample", "other:1:4:INBOX"), &[]).await.is_err());
        assert!(hub::agent_link(&db, session, &credential, &uid, &link("note", "sample", "n"), &[]).await.is_err());
        let bad = [
            Fields { title: String::new(), ..rebrand() },
            Fields { stage: "maybe".into(), ..rebrand() },
            Fields { value: Some(("12,500".into(), "EUR".into())), ..rebrand() },
            Fields { value: Some(("12500".into(), "eur".into())), ..rebrand() },
            Fields { next_step: Some("2026-02-30".into()), ..rebrand() },
        ];
        for fields in bad {
            assert!(hub::agent_save(&db, session, &credential, None, &fields, &[]).await.is_err(), "{fields:?}");
        }
        let deals = hub::read(&db, session, &credential, &[]).await?;
        assert_eq!(deals.len(), 1);
        assert_eq!((&deals[0].fields, deals[0].changed_by, deals[0].links.len()), (&won, Some(session), 1));
        // Each change is the session's event.
        let events = external::events_after(&db, session, &credential, 0, 20).await?;
        let kinds: Vec<&str> = events.iter().map(|(_, kind)| kind.as_str()).collect();
        assert_eq!(kinds, ["session.started", "deal.saved", "deal.saved", "deal.linked", "deal.linked"]);
        db.close().await?;
        Ok(())
    })
}

/// A deal naming an account kept from agents is left out of what they read, and so they can't
/// change it either, even by its uid: not saved over, not linked, and not told it's there.
#[test]
fn an_agent_cant_change_a_deal_naming_an_account_kept_from_it() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let gallery = Fields { contact: Some(("gallery".into(), "card-1".into())), ..rebrand() };
        let writes = [
            Write::Save { uid: "deal-contact".into(), fields: gallery.clone() },
            Write::Save { uid: "deal-linked".into(), fields: Fields { contact: None, ..rebrand() } },
            Write::Link { deal: "deal-linked".into(), link: link("message", "gallery", "gallery:1:2:INBOX") },
        ];
        hub::local_apply(&db, &writes).await?;
        let (session, credential) = external::create_named(&db, "Planner", "Pipeline").await?;
        let kept = ["gallery".to_owned()];
        let lost = Fields { stage: "lost".into(), contact: None, ..rebrand() };
        let task = link("task", "sample", "task-1@mailcraft");
        for uid in ["deal-contact", "deal-linked"] {
            assert!(hub::agent_save(&db, session, &credential, Some(uid), &lost, &kept).await.is_err(), "{uid} saved over");
            assert!(hub::agent_link(&db, session, &credential, uid, &task, &kept).await.is_err(), "{uid} linked");
        }
        // Nor does a change name the account itself.
        assert!(hub::agent_save(&db, session, &credential, None, &gallery, &kept).await.is_err());
        let open_deal = hub::agent_save(&db, session, &credential, None, &rebrand(), &kept).await?;
        assert!(hub::agent_link(&db, session, &credential, &open_deal, &link("message", "gallery", "gallery:1:3:INBOX"), &kept).await.is_err());
        // The person's deals are as they were.
        let deals = hub::local_apply(&db, &[]).await?;
        assert_eq!((&deals[0].fields, deals[0].changed_by), (&gallery, None));
        assert_eq!((deals[1].fields.stage.as_str(), deals[1].links.len(), deals[1].changed_by), ("proposal", 1, None));
        assert!(deals[2].links.is_empty());
        // With nothing kept, the same change is made.
        assert!(hub::agent_link(&db, session, &credential, "deal-linked", &task, &[]).await?);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_backup_from_before_the_hub_restores_with_no_deals() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        external::create_named(&db, "Planner", "Pipeline").await?;
        hub::local_apply(&db, &[Write::Save { uid: "deal-1".into(), fields: rebrand() }]).await?;
        let mut saved: serde_json::Value = serde_json::from_slice(&backup::save(&db).await?)?;
        // As version 4 wrote it: no hub tables.
        let tables = saved["tables"].as_object_mut().ok_or("tables")?;
        tables.remove("agent_hub_deals");
        tables.remove("agent_hub_links");
        let bytes = serde_json::to_vec(&saved["tables"])?;
        let rows = db.query("SELECT encode(sha256($1::bytea),'hex')", &[&bytes]).await?;
        saved["sha256"] = serde_json::json!(rows.first().ok_or("digest")?.get::<String>(0)?);
        saved["schema"] = serde_json::json!(4);
        backup::restore(&db, &serde_json::to_vec(&saved)?).await?;
        assert!(hub::local_apply(&db, &[]).await?.is_empty());
        db.close().await?;
        Ok(())
    })
}

/// The window takes a link off, and a conversation's link follows its message to its new key
/// with its Message-ID, merged into a link the deal has there already; neither is an agent's
/// change. A backup from before links kept Message-IDs restores with none.
#[test]
fn a_link_is_taken_off_and_a_conversation_follows_its_message() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (session, credential) = external::create_named(&db, "Planner", "Pipeline").await?;
        let uid = hub::agent_save(&db, session, &credential, None, &rebrand(), &[]).await?;
        let task = link("task", "sample", "task-call@mailcraft");
        hub::agent_link(&db, session, &credential, &uid, &link("message", "sample", "sample:1:4:INBOX"), &[]).await?;
        hub::agent_link(&db, session, &credential, &uid, &task, &[]).await?;
        let follow =
            |from: &str, to: &str| Write::Follow { deal: uid.clone(), from: from.into(), to: to.into(), message_id: "<a@studio.example>".into() };

        // Its Message-ID learnt, then moved: who last changed the deal stays the agent's session.
        let deals =
            hub::local_apply(&db, &[follow("sample:1:4:INBOX", "sample:1:4:INBOX"), follow("sample:1:4:INBOX", "sample:1:12:Archive")]).await?;
        let moved = Link { message_id: Some("<a@studio.example>".into()), ..link("message", "sample", "sample:1:12:Archive") };
        assert_eq!((&deals[0].links[0], deals[0].changed_by), (&moved, Some(session)));
        // A link changed meanwhile is left be; one to another account's key is refused, all of it.
        hub::local_apply(&db, &[follow("sample:1:4:INBOX", "sample:1:20:INBOX")]).await?;
        assert!(hub::local_apply(&db, &[follow("sample:1:12:Archive", "work:1:2:INBOX")]).await.is_err());
        let bad = Write::Follow { deal: uid.clone(), from: "sample:1:12:Archive".into(), to: "sample:1:2:INBOX".into(), message_id: "a b".into() };
        assert!(hub::local_apply(&db, &[bad]).await.is_err());
        // Moved where the deal links already: one link.
        hub::local_apply(&db, &[Write::Link { deal: uid.clone(), link: link("message", "sample", "sample:1:30:Projects") }]).await?;
        let deals = hub::local_apply(&db, &[follow("sample:1:12:Archive", "sample:1:30:Projects")]).await?;
        let messages: Vec<&Link> = deals[0].links.iter().filter(|l| l.kind == "message").collect();
        assert_eq!(messages, [&Link { message_id: Some("<a@studio.example>".into()), ..link("message", "sample", "sample:1:30:Projects") }]);

        // Taken off by the person: their change.
        let deals = hub::local_apply(&db, &[Write::Unlink { deal: uid.clone(), link: task.clone() }]).await?;
        assert!(deals[0].links.iter().all(|l| l.kind == "message") && deals[0].changed_by.is_none());
        assert!(hub::local_apply(&db, &[Write::Unlink { deal: "deal-none".into(), link: task }]).await.is_err());
        // An agent reads the Message-ID with the link.
        let read = hub::read(&db, session, &credential, &[]).await?;
        assert_eq!(read[0].links[0].message_id.as_deref(), Some("<a@studio.example>"));

        // A backup whose links have no Message-ID (as before they were kept) restores with none.
        let mut saved: serde_json::Value = serde_json::from_slice(&backup::save(&db).await?)?;
        for row in saved["tables"]["agent_hub_links"].as_array_mut().ok_or("links")? {
            row.as_object_mut().ok_or("row")?.remove("message_id");
        }
        let bytes = serde_json::to_vec(&saved["tables"])?;
        let rows = db.query("SELECT encode(sha256($1::bytea),'hex')", &[&bytes]).await?;
        saved["sha256"] = serde_json::json!(rows.first().ok_or("digest")?.get::<String>(0)?);
        backup::restore(&db, &serde_json::to_vec(&saved)?).await?;
        let deals = hub::local_apply(&db, &[]).await?;
        assert_eq!((deals[0].links.len(), deals[0].links[0].message_id.as_deref()), (1, None));
        db.close().await?;
        Ok(())
    })
}

/// An agent's link keeps no Message-ID it sent: the person was asked about the message's key
/// alone, and one the agent chose would have the link follow another message when this one moves.
#[test]
fn an_agents_link_keeps_no_message_id_it_sent() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (session, credential) = external::create_named(&db, "Planner", "Pipeline").await?;
        let uid = hub::agent_save(&db, session, &credential, None, &rebrand(), &[]).await?;
        let params = serde_json::json!({
            "session": session, "credential": credential, "deal": uid, "kind": "message", "account": "sample",
            "item": "sample:1:4:INBOX", "messageId": "<other@studio.example>",
        });
        let answer = mailcraft_agent_store::desktop_queries::call(&db, "agents.dealLink", &params).await?;
        assert_eq!(answer["linked"], true);
        let deals = hub::local_apply(&db, &[]).await?;
        assert_eq!(deals[0].links, [link("message", "sample", "sample:1:4:INBOX")]);
        db.close().await?;
        Ok(())
    })
}
