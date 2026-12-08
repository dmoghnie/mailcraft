//! Agents' script drafts: written, shared, reviewed and proposed by authenticated sessions, each
//! seeing only what it was given; kept or rejected only by the window.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use mailcraft_agent_store::scripts::{self, NewDraft, Target};
use mailcraft_agent_store::{backup, external, mailbox, open};

type Outcome = Result<(), Box<dyn std::error::Error>>;

/// A kept script's revision, as the window records it.
const REVISION: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn draft<'a>(name: &'a str, source: &'a str) -> NewDraft<'a> {
    NewDraft {
        name,
        about: "Mail waiting on me",
        params: r#"[{"name":"days","about":"How old"}]"#,
        source,
        base_script: None,
        base_revision: None,
        base_draft: None,
        from_mail: false,
    }
}

#[test]
fn a_draft_is_read_and_reviewed_only_by_sessions_it_was_shared_with() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create_named(&db, "Writer", "Draft a script").await?;
        let (b, auth_b) = external::create_named(&db, "Reviewer", "Check it").await?;
        let (c, auth_c) = external::create(&db).await?;
        let (outsider, auth_out) = external::create(&db).await?;

        let id = scripts::write(&db, a, &auth_a, &draft("waiting", "params.days")).await?;
        // Someone else's credential, or a session it wasn't shared with, sees nothing.
        assert!(scripts::write(&db, a, &auth_b, &draft("waiting", "1")).await.is_err());
        assert!(scripts::read(&db, b, &auth_b, id).await.is_err());
        assert!(scripts::list(&db, b, &auth_b, None, 10).await?.is_empty());
        assert!(scripts::review(&db, b, &auth_b, id, "keep", "Fine").await.is_err());
        // Only the author shares it.
        assert!(scripts::share(&db, b, &auth_b, id, Target::Session(c)).await.is_err());
        assert!(scripts::share(&db, a, &auth_a, id, Target::Session(a)).await.is_err());
        scripts::share(&db, a, &auth_a, id, Target::Session(b)).await?;

        let seen = scripts::read(&db, b, &auth_b, id).await?;
        assert_eq!((seen.author.session, seen.author.agent.as_str(), seen.state.as_str()), (a, "Writer", "draft"));
        assert_eq!(seen.source, "params.days");
        assert_eq!(scripts::list(&db, b, &auth_b, None, 10).await?.len(), 1);
        // Nobody reviews their own draft.
        assert!(scripts::review(&db, a, &auth_a, id, "keep", "Mine").await.is_err());
        assert!(scripts::review(&db, b, &auth_b, id, "fine", "Unknown verdict").await.is_err());
        let first = scripts::review(&db, b, &auth_b, id, "change", "Say how old").await?;
        assert_eq!(scripts::review(&db, b, &auth_b, id, "keep", "Good now").await?, first);
        assert!(scripts::review(&db, outsider, &auth_out, id, "reject", "").await.is_err());

        // Shared with a group, every active member reads it, and none once they leave.
        let group = mailbox::create(&db, a, &auth_a, &[b, c]).await?;
        scripts::share(&db, a, &auth_a, id, Target::Conversation(group)).await?;
        assert!(scripts::share(&db, outsider, &auth_out, id, Target::Conversation(group)).await.is_err());
        assert_eq!(scripts::read(&db, c, &auth_c, id).await?.reviews.len(), 1);
        mailbox::set_member(&db, a, &auth_a, group, c, false).await?;
        assert!(scripts::read(&db, c, &auth_c, id).await.is_err());

        // A revision names what it changes; one the writer can't see is refused.
        let mine = scripts::write(&db, outsider, &auth_out, &draft("other", "2")).await?;
        let revision = NewDraft { base_draft: Some(id), ..draft("waiting", "params.days + 1") };
        assert!(scripts::write(&db, b, &auth_b, &revision).await.is_ok());
        assert!(scripts::write(&db, b, &auth_b, &NewDraft { base_draft: Some(mine), ..draft("waiting", "1") }).await.is_err());

        let reviewed = scripts::read(&db, a, &auth_a, id).await?;
        assert_eq!(reviewed.state, "reviewed");
        assert_eq!(reviewed.reviews.len(), 1);
        assert_eq!((reviewed.reviews[0].reviewer.agent.as_str(), reviewed.reviews[0].verdict.as_str()), ("Reviewer", "keep"));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_draft_is_kept_or_rejected_only_once_proposed() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create(&db).await?;
        let (b, auth_b) = external::create(&db).await?;
        let id = scripts::write(&db, a, &auth_a, &draft("waiting", "1")).await?;
        scripts::share(&db, a, &auth_a, id, Target::Session(b)).await?;
        // Unproposed, the window can't settle it; only its author proposes it.
        assert!(scripts::local_settle(&db, id, Some(true)).await.is_err());
        assert!(scripts::propose(&db, b, &auth_b, id).await.is_err());
        let proposed = scripts::propose(&db, a, &auth_a, id).await?;
        assert_eq!(proposed.state, "proposed");
        assert!(scripts::review(&db, b, &auth_b, id, "keep", "").await.is_err());
        scripts::local_settle(&db, id, Some(true)).await?;
        assert_eq!(scripts::read(&db, a, &auth_a, id).await?.state, "kept");
        assert!(scripts::local_settle(&db, id, Some(false)).await.is_err());
        assert!(scripts::propose(&db, a, &auth_a, id).await.is_err());

        let other = scripts::write(&db, a, &auth_a, &NewDraft { from_mail: true, ..draft("other", "2") }).await?;
        scripts::propose(&db, a, &auth_a, other).await?;
        scripts::local_settle(&db, other, Some(false)).await?;
        let rejected = scripts::read(&db, a, &auth_a, other).await?;
        assert_eq!((rejected.state.as_str(), rejected.from_mail), ("rejected", true));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn drafts_out_of_bounds_are_refused() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth) = external::create(&db).await?;
        let long = "x".repeat(scripts::SOURCE_MOST + 1);
        for bad in [
            draft("Waiting", "1"),
            draft("waiting", ""),
            draft("waiting", &long),
            NewDraft { about: " ", ..draft("waiting", "1") },
            NewDraft { params: "{}", ..draft("waiting", "1") },
            NewDraft { params: r#"[{"name":"Days"}]"#, ..draft("waiting", "1") },
            NewDraft { base_script: Some("a b"), base_revision: Some(REVISION), ..draft("waiting", "1") },
            NewDraft { base_script: Some("waiting"), base_revision: Some(REVISION), base_draft: Some(1), ..draft("waiting", "1") },
            // A kept script it changes comes with the revision the window recorded, and only then.
            NewDraft { base_script: Some("waiting"), ..draft("waiting", "1") },
            NewDraft { base_revision: Some(REVISION), ..draft("waiting", "1") },
            NewDraft { base_script: Some("waiting"), base_revision: Some("abc"), ..draft("waiting", "1") },
        ] {
            assert!(scripts::write(&db, a, &auth, &bad).await.is_err());
        }
        assert!(scripts::list(&db, a, &auth, None, 0).await.is_err());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn drafts_and_reviews_are_backed_up_and_an_older_backup_without_them_restores() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create(&db).await?;
        let (b, auth_b) = external::create(&db).await?;
        let id = scripts::write(&db, a, &auth_a, &draft("waiting", "1")).await?;
        scripts::share(&db, a, &auth_a, id, Target::Session(b)).await?;
        scripts::review(&db, b, &auth_b, id, "keep", "Fine").await?;
        let saved = backup::save(&db).await?;

        let revision = scripts::write(&db, b, &auth_b, &NewDraft { base_draft: Some(id), ..draft("waiting", "2") }).await?;
        backup::restore(&db, &saved).await?;
        let restored = scripts::read(&db, b, &auth_b, id).await?;
        assert_eq!((restored.state.as_str(), restored.reviews.len()), ("reviewed", 1));
        assert!(scripts::read(&db, b, &auth_b, revision).await.is_err());
        // Identities continue after the restored rows.
        assert!(scripts::write(&db, a, &auth_a, &draft("later", "3")).await? > id);

        // A backup taken at version 1, before these tables were there, restores with none.
        let mut older: serde_json::Value = serde_json::from_slice(&saved)?;
        let tables = older["tables"].as_object_mut().ok_or("no tables")?;
        for name in ["agent_script_drafts", "agent_script_shares", "agent_script_reviews"] {
            tables.remove(name).ok_or("a table was missing")?;
        }
        older["schema"] = serde_json::json!(1);
        let bytes = serde_json::to_vec(&older["tables"])?;
        let rows = db.query("SELECT encode(sha256($1::bytea),'hex')", &[&bytes]).await?;
        older["sha256"] = serde_json::json!(rows.first().ok_or("no digest")?.get::<String>(0)?);
        backup::restore(&db, &serde_json::to_vec(&older)?).await?;
        assert!(scripts::list(&db, a, &auth_a, None, 10).await?.is_empty());
        assert!(scripts::write(&db, a, &auth_a, &draft("again", "4")).await.is_ok());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn the_desktop_channel_gives_the_window_the_draft_with_its_authors() -> Outcome {
    use mailcraft_agent_store::desktop_queries::call;
    use serde_json::{Value, json};
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let a = call(&db, "agents.sessionCreate", &json!({"agent":"Writer","run":"Draft"})).await?;
        let b = call(&db, "agents.sessionCreate", &json!({"agent":"Reviewer","run":"Check"})).await?;
        let with = |who: &Value, mut fields: Value| {
            fields["session"] = who["session"].clone();
            fields["credential"] = who["credential"].clone();
            fields
        };
        let write = with(&a, json!({"name":"sum","about":"Adds","params":[{"name":"n"}],"source":"params.n + 1","fromMail":false}));
        let id = call(&db, "agents.scriptWrite", &write).await?["draft"].clone();
        // Whether its text came from mail is said, never assumed.
        assert!(call(&db, "agents.scriptWrite", &with(&a, json!({"name":"sum","about":"Adds","source":"1"}))).await.is_err());
        call(&db, "agents.scriptShare", &with(&a, json!({"draft":id,"withSession":b["session"]}))).await?;
        let listed = call(&db, "agents.scripts", &with(&b, json!({"limit":5}))).await?;
        assert_eq!(listed["drafts"][0]["id"], id);
        call(&db, "agents.scriptReview", &with(&b, json!({"draft":id,"verdict":"keep","notes":"Fine"}))).await?;
        assert!(call(&db, "agents.scriptPropose", &with(&b, json!({"draft":id}))).await.is_err());
        let proposed = call(&db, "agents.scriptPropose", &with(&a, json!({"draft":id}))).await?["draft"].clone();
        assert_eq!((&proposed["state"], &proposed["author"]["agent"]), (&json!("proposed"), &json!("Writer")));
        assert_eq!((&proposed["reviews"][0]["reviewer"]["agent"], &proposed["params"][0]["name"]), (&json!("Reviewer"), &json!("n")));
        // Unanswered, it is open again; answered, kept.
        assert!(call(&db, "local.scriptSettle", &json!({"draft":id,"kept":"yes"})).await.is_err());
        call(&db, "local.scriptSettle", &json!({"draft":id,"kept":null})).await?;
        assert_eq!(call(&db, "agents.script", &with(&b, json!({"draft":id}))).await?["draft"]["state"], "reviewed");
        call(&db, "agents.scriptPropose", &with(&a, json!({"draft":id}))).await?;
        call(&db, "local.scriptSettle", &json!({"draft":id,"kept":true})).await?;
        let read = call(&db, "agents.script", &with(&b, json!({"draft":id}))).await?;
        assert_eq!(read["draft"]["state"], "kept");
        // A draft that changes a kept script carries the revision the window recorded.
        let changes = with(&a, json!({"name":"tidy","about":"Tidies","source":"1","baseScript":"tidy","baseRevision":REVISION,"fromMail":false}));
        let tidy = call(&db, "agents.scriptWrite", &changes).await?["draft"].clone();
        assert_eq!(call(&db, "agents.script", &with(&a, json!({"draft":tidy}))).await?["draft"]["baseRevision"], REVISION);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_revision_keeps_the_from_mail_mark_and_the_kept_script_it_changes() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create(&db).await?;
        let (b, auth_b) = external::create(&db).await?;
        let changes = NewDraft { base_script: Some("tidy"), base_revision: Some(REVISION), from_mail: true, ..draft("tidy", "1") };
        let id = scripts::write(&db, a, &auth_a, &changes).await?;
        scripts::share(&db, a, &auth_a, id, Target::Session(b)).await?;
        // Re-filed as not from mail by another session, it still is.
        let revision = scripts::write(&db, b, &auth_b, &NewDraft { base_draft: Some(id), ..draft("tidy", "2") }).await?;
        let read = scripts::read(&db, b, &auth_b, revision).await?;
        assert!(read.from_mail);
        assert_eq!((read.base_script.as_deref(), read.base_revision.as_deref(), read.base_draft), (Some("tidy"), Some(REVISION), Some(id)));
        assert!(scripts::list(&db, b, &auth_b, None, 10).await?.iter().all(|d| d.from_mail));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_proposed_draft_the_person_never_answers_is_open_again() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let (a, auth_a) = external::create(&db).await?;
        let (b, auth_b) = external::create(&db).await?;
        let plain = scripts::write(&db, a, &auth_a, &draft("plain", "1")).await?;
        let reviewed = scripts::write(&db, a, &auth_a, &draft("reviewed", "2")).await?;
        scripts::share(&db, a, &auth_a, reviewed, Target::Session(b)).await?;
        scripts::review(&db, b, &auth_b, reviewed, "change", "Say how old").await?;
        for id in [plain, reviewed] {
            scripts::propose(&db, a, &auth_a, id).await?;
            scripts::local_settle(&db, id, None).await?;
        }
        assert_eq!(scripts::read(&db, a, &auth_a, plain).await?.state, "draft");
        assert_eq!(scripts::read(&db, a, &auth_a, reviewed).await?.state, "reviewed");
        // Open again, it takes reviews and can be proposed again; one not waiting isn't moved.
        scripts::review(&db, b, &auth_b, reviewed, "keep", "Good now").await?;
        assert!(scripts::local_settle(&db, reviewed, None).await.is_err());
        scripts::propose(&db, a, &auth_a, reviewed).await?;
        scripts::local_settle(&db, reviewed, Some(true)).await?;
        assert!(scripts::local_settle(&db, reviewed, None).await.is_err());
        assert_eq!(scripts::read(&db, a, &auth_a, reviewed).await?.state, "kept");
        db.close().await?;
        Ok(())
    })
}
