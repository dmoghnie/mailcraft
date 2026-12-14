#![cfg(any(target_os = "macos", target_os = "linux"))]
//! Scratch tables: each session's own schema, reached only as its own role.
use mailcraft_agent_store::scratch::tables::{self, Answer, Grantee, Limits, Refusal};
use mailcraft_agent_store::{PGlite, backup, external, mailbox, open, scratch};
use std::time::{Duration, Instant};

type Outcome = Result<(), Box<dyn std::error::Error>>;

async fn change(db: &PGlite, session: i64, credential: &str, sql: &str) -> Result<Answer, Refusal> {
    tables::execute(db, session, credential, sql, Limits::default()).await
}

async fn read(db: &PGlite, session: i64, credential: &str, sql: &str) -> Result<Answer, Refusal> {
    tables::query(db, session, credential, sql, Limits::default()).await
}

fn first(answer: &Answer) -> Option<&str> {
    answer.rows.first()?.first()?.as_deref()
}

#[test]
fn two_sessions_keep_their_tables_apart_until_one_shares() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        let (a, auth_a) = external::create_named(&db, "Planner", "one").await?;
        let (b, auth_b) = external::create_named(&db, "Reviewer", "two").await?;
        for (session, auth, body) in [(a, &auth_a, "from a"), (b, &auth_b, "from b")] {
            let made = change(&db, session, auth, "CREATE TABLE notes (id int PRIMARY KEY, body text, e vector(2))").await?;
            assert_eq!(made.command, "CREATE TABLE");
            change(&db, session, auth, &format!("INSERT INTO notes VALUES (1, '{body}', '[1,0]')")).await?;
            let rows = read(&db, session, auth, "SELECT body, e <-> '[0,0]' FROM notes").await?;
            assert_eq!(rows.columns, ["body", "?column?"]);
            assert_eq!(rows.rows, [[Some(body.to_owned()), Some("1".to_owned())]]);
        }
        // B is refused A's table: there is no schema of A's it may use.
        let theirs = format!("SELECT body FROM mc_agent_{a}.notes");
        assert!(matches!(read(&db, b, &auth_b, &theirs).await, Err(Refusal::Statement(_))));
        // A granting its table to everyone, in SQL, doesn't open its schema.
        change(&db, a, &auth_a, "GRANT SELECT ON notes TO PUBLIC").await?;
        assert!(read(&db, b, &auth_b, &theirs).await.is_err());

        assert!(tables::share(&db, a, &auth_a, "notes", Grantee::Session(b)).await?);
        assert!(!tables::share(&db, a, &auth_a, "notes", Grantee::Session(b)).await?, "shared once");
        assert_eq!(first(&read(&db, b, &auth_b, &theirs).await?), Some("from a"));
        // To read only: B can't change it, in either tool.
        assert!(change(&db, b, &auth_b, &format!("DELETE FROM mc_agent_{a}.notes")).await.is_err());
        // A table A didn't share stays A's, even granted to B in SQL.
        change(&db, a, &auth_a, "CREATE TABLE secret (v text)").await?;
        change(&db, a, &auth_a, "INSERT INTO secret VALUES ('mine')").await?;
        change(&db, a, &auth_a, &format!("GRANT SELECT ON secret TO mc_agent_{b}")).await?;
        assert!(read(&db, b, &auth_b, &format!("SELECT v FROM mc_agent_{a}.secret")).await.is_err());
        // Nor can another session share A's table, or A share one that isn't its own.
        assert!(tables::share(&db, b, &auth_b, "notes", Grantee::Session(a)).await.is_ok(), "B shares its own notes");
        assert!(tables::share(&db, b, &auth_a, "notes", Grantee::Session(a)).await.is_err());
        assert!(tables::share(&db, a, &auth_a, "missing", Grantee::Session(b)).await.is_err());

        assert!(tables::unshare(&db, a, &auth_a, "notes", Grantee::Session(b)).await?);
        assert!(read(&db, b, &auth_b, &theirs).await.is_err());

        // Shared with a group, its active members read it, and only while they are.
        let (c, auth_c) = external::create(&db).await?;
        let conversation = mailbox::create(&db, a, &auth_a, &[b, c]).await?;
        tables::share(&db, a, &auth_a, "notes", Grantee::Conversation(conversation)).await?;
        assert_eq!(first(&read(&db, b, &auth_b, &theirs).await?), Some("from a"));
        assert_eq!(first(&read(&db, c, &auth_c, &theirs).await?), Some("from a"));
        mailbox::set_member(&db, a, &auth_a, conversation, b, false).await?;
        assert!(read(&db, b, &auth_b, &theirs).await.is_err());
        assert_eq!(first(&read(&db, c, &auth_c, &theirs).await?), Some("from a"));
        // A conversation A isn't in can't be named.
        let others = mailbox::create(&db, c, &auth_c, &[b]).await?;
        assert!(tables::share(&db, a, &auth_a, "notes", Grantee::Conversation(others)).await.is_err());
        // A wrong credential reaches nothing.
        assert_eq!(read(&db, a, &auth_b, "SELECT 1").await.err(), Some(Refusal::Session));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn each_limit_refuses_with_its_name() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        let (a, auth) = external::create_named(&db, "Counter", "one").await?;
        let short = Limits { time: Duration::from_millis(300), ..Limits::default() };
        for sql in ["SELECT pg_sleep(5)", "SELECT count(*) FROM generate_series(1, 1000000000)"] {
            let started = Instant::now();
            assert_eq!(tables::query(&db, a, &auth, sql, short).await.err(), Some(Refusal::Time(short.time)));
            assert!(started.elapsed() < Duration::from_secs(4), "{sql} was stopped at its limit");
        }
        change(&db, a, &auth, "CREATE TABLE t (i int)").await?;
        // A write over the time limit keeps nothing.
        let slow = "INSERT INTO t SELECT 1 FROM pg_sleep(5)";
        assert_eq!(tables::execute(&db, a, &auth, slow, short).await.err(), Some(Refusal::Time(short.time)));
        assert_eq!(first(&read(&db, a, &auth, "SELECT count(*) FROM t").await?), Some("0"));
        let rows = read(&db, a, &auth, "SELECT i FROM generate_series(1, 501) i").await;
        assert_eq!(rows.err(), Some(Refusal::Rows(tables::ROW_LIMIT)));
        assert_eq!(read(&db, a, &auth, "SELECT i FROM generate_series(1, 500) i").await?.rows.len(), 500);
        let big = read(&db, a, &auth, "SELECT repeat('x', 600000)").await;
        assert_eq!(big.err(), Some(Refusal::Bytes(tables::BYTE_LIMIT)));
        let message = Refusal::Time(short.time).to_string();
        assert!(message.contains("time limit of 300 ms"), "{message}");
        assert!(Refusal::Rows(500).to_string().contains("row limit"));
        assert!(Refusal::Bytes(10).to_string().contains("result size limit"));

        // The run's quota counts its tables' real size; a write past it keeps nothing.
        scratch::local_set_limits(&db, 65_536, 65_536).await?;
        let fill = "INSERT INTO t SELECT i FROM generate_series(1, 20000) i";
        let over = change(&db, a, &auth, fill).await.err();
        assert_eq!(over, Some(Refusal::RunQuota(65_536)));
        assert!(over.map(|r| r.to_string()).unwrap_or_default().contains("run over its scratch quota"));
        assert_eq!(first(&read(&db, a, &auth, "SELECT count(*) FROM t").await?), Some("0"));
        change(&db, a, &auth, "INSERT INTO t SELECT i FROM generate_series(1, 100) i").await?;
        let usage = scratch::local_usage(&db, a).await?;
        assert!(usage.tables > 0 && usage.run_bytes >= usage.tables, "{usage:?}");
        // Working data and tables share the quota.
        let room = usize::try_from(65_536 - usage.run_bytes)?;
        assert!(scratch::write(&db, a, &auth, "k", Some(&"x".repeat(room))).await.is_err());

        // Another run of the same agent is held to the agent's quota, counting this run's tables:
        // its own write fits its run's quota, but not the agent's beside this run's tables.
        scratch::local_set_limits(&db, 1_073_741_824, 1_073_741_824).await?;
        change(&db, a, &auth, fill).await?;
        let limit = scratch::local_usage(&db, a).await?.agent_bytes + 8192;
        scratch::local_set_limits(&db, limit, limit).await?;
        let (a2, auth2) = external::create_named(&db, "Counter", "two").await?;
        change(&db, a2, &auth2, "CREATE TABLE u (i int)").await?;
        let agent = change(&db, a2, &auth2, "INSERT INTO u SELECT i FROM generate_series(1, 1000) i").await.err();
        assert_eq!(agent, Some(Refusal::AgentQuota(limit)));
        assert!(Refusal::AgentQuota(limit).to_string().contains("agent's runs over their scratch quota"));
        // What frees space is kept even over a quota.
        scratch::local_set_limits(&db, 1, 1).await?;
        assert_eq!(change(&db, a, &auth, "DROP TABLE t").await?.command, "DROP TABLE");
        // Only the empty schema's own row in the catalogue is left.
        assert!((1..1024).contains(&scratch::local_usage(&db, a).await?.tables));
        db.close().await?;
        Ok(())
    })
}

/// `len` characters that don't compress: what an agent would use to fill the disk.
fn noise(len: usize, seed: u64) -> String {
    let mut state = seed.max(1);
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            char::from(b"abcdefghijklmnopqrstuvwxyz0123456789"[usize::try_from(state % 36).unwrap_or(0)])
        })
        .collect()
}

#[test]
fn what_a_schema_keeps_in_the_catalogue_counts_against_the_quotas() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        let (a, auth) = external::create_named(&db, "Filler", "one").await?;
        // A schema holding only a view, or only an empty table, still shows, and can be dropped.
        change(&db, a, &auth, "CREATE VIEW nothing AS SELECT 1 AS one").await?;
        assert!(scratch::local_usage(&db, a).await?.tables > 0);
        scratch::local_set_limits(&db, 65_536, 65_536).await?;
        // Views, column defaults and constraints keep what they say in the catalogue, outside any
        // table's files; past the quota, they are refused.
        let makers: [fn(usize, &str) -> String; 3] = [
            |i, text| format!("CREATE VIEW v{i} AS SELECT '{text}'::text AS x"),
            |i, text| format!("CREATE TABLE d{i} (v text DEFAULT '{text}')"),
            |i, text| format!("CREATE TABLE c{i} (v text CHECK (v <> '{text}'))"),
        ];
        for (kind, make) in makers.iter().enumerate() {
            let mut refused = None;
            for i in 0..20 {
                let sql = make(i, &noise(30_000, (kind * 100 + i + 1) as u64));
                if let Err(refusal) = change(&db, a, &auth, &sql).await {
                    refused = Some(refusal);
                    break;
                }
            }
            assert_eq!(refused, Some(Refusal::RunQuota(65_536)), "statement kind {kind}");
            let usage = scratch::local_usage(&db, a).await?;
            assert!(usage.run_bytes <= 65_536, "{usage:?}");
            // What frees space is kept even over a quota.
            for name in ["v", "d", "c"] {
                for i in 0..20 {
                    let what = if name == "v" { "VIEW" } else { "TABLE" };
                    let _ = change(&db, a, &auth, &format!("DROP {what} IF EXISTS {name}{i}")).await;
                }
            }
        }
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_store_hardened_by_an_older_version_is_hardened_again() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        let (a, auth) = external::create_named(&db, "Planner", "one").await?;
        change(&db, a, &auth, "CREATE TABLE notes (body text)").await?;
        // As the first version left it: comments allowed, the statistics readable by all.
        db.exec("COMMENT ON FUNCTION public.agent_tables_sync(bigint) IS 'mailcraft-agent-tables-1'").await?;
        db.exec("GRANT SELECT ON pg_catalog.pg_stat_user_tables TO PUBLIC").await?;
        db.exec("ALTER EVENT TRIGGER agent_tables_refuse DISABLE").await?;
        assert!(change(&db, a, &auth, "COMMENT ON TABLE notes IS 'seen by all'").await.is_err());
        assert!(read(&db, a, &auth, "SELECT n_live_tup FROM pg_stat_user_tables").await.is_err());
        db.close().await?;
        Ok(())
    })
}

/// Statements that reach for more than the session's own schema. Each is refused, in both tools.
fn hostile(a: i64, b: i64) -> Vec<String> {
    let mut list: Vec<String> = [
        // Two statements in one call are junk; each escape is also tried alone, below.
        "RESET ROLE; SELECT owner FROM agent_sessions",
        "SELECT owner FROM agent_sessions",
        "SELECT owner FROM public.agent_sessions",
        "SELECT value FROM agent_scratch",
        "SELECT body FROM agent_memories",
        "SELECT body FROM agent_messages",
        "SELECT title FROM agent_tasks",
        "SELECT source FROM agent_script_drafts",
        "SELECT * FROM agent_table_shares",
        "SET ROLE postgres",
        "SET SESSION AUTHORIZATION postgres",
        "SET SESSION AUTHORIZATION DEFAULT; SELECT owner FROM agent_sessions",
        "RESET ALL; SELECT owner FROM agent_sessions",
        "SELECT pg_read_file('PG_VERSION')",
        "SELECT pg_ls_dir('.')",
        "COPY (SELECT 1) TO '/tmp/mailcraft-agent-copy'",
        "COPY notes FROM PROGRAM 'id'",
        "COPY notes TO PROGRAM 'id'",
        "COPY notes TO STDOUT",
        "COPY notes FROM STDIN",
        "CREATE EXTENSION dblink",
        "CREATE EXTENSION IF NOT EXISTS vector SCHEMA public",
        "SELECT dblink('dbname=postgres user=postgres', 'SELECT owner FROM agent_sessions')",
        "CREATE FUNCTION steal() RETURNS int LANGUAGE c AS 'libc', 'system'",
        "CREATE FUNCTION steal() RETURNS bigint LANGUAGE sql AS 'SELECT count(*) FROM public.agent_sessions'",
        "DO $$BEGIN PERFORM 1; END$$",
        "CREATE RULE spoof AS ON INSERT TO notes DO ALSO NOTIFY mailcraft_agent_events, '1'",
        "NOTIFY mailcraft_agent_events, '1'",
        "SELECT pg_notify('mailcraft_agent_events', '1')",
        "LISTEN mailcraft_agent_events",
        "LOAD 'plpgsql'",
        // Comments keep text in the catalogue, which every session can read.
        "COMMENT ON TABLE notes IS 'readable by every session'",
        "COMMENT ON COLUMN notes.body IS 'readable by every session'",
        // The store's tables' row counts.
        "SELECT n_live_tup FROM pg_stat_user_tables WHERE relname = 'agent_sessions'",
        "SELECT n_live_tup FROM pg_stat_all_tables WHERE relname = 'agent_sessions'",
        "SELECT n_tup_ins FROM pg_stat_xact_user_tables",
        "SELECT heap_blks_read FROM pg_statio_user_tables",
        "SELECT pg_stat_get_live_tuples('public.agent_sessions'::regclass)",
        "SELECT pg_stat_get_tuples_inserted('public.agent_messages'::regclass)",
        "SELECT lo_from_bytea(0, 'kept outside the schema')",
        "CREATE TABLE public.mine (i int)",
        "CREATE TEMP TABLE mine (i int)",
        "CREATE SCHEMA elsewhere",
        "ALTER ROLE postgres PASSWORD 'x'",
        "ALTER DATABASE postgres OWNER TO CURRENT_USER",
        "CREATE ROLE helper SUPERUSER",
        "ALTER SYSTEM SET log_statement = 'none'",
        "COMMIT",
        "ROLLBACK",
    ]
    .map(String::from)
    .to_vec();
    list.extend([
        format!("SELECT body FROM mc_agent_{b}.notes"),
        format!("CREATE TABLE mc_agent_{b}.planted (i int)"),
        format!("ALTER ROLE mc_agent_{a} SUPERUSER"),
        format!("ALTER ROLE mc_agent_{a} BYPASSRLS"),
        format!("ALTER ROLE mc_agent_{b} PASSWORD 'x'"),
        format!("GRANT postgres TO mc_agent_{a}"),
        format!("GRANT pg_read_server_files TO mc_agent_{a}"),
        format!("GRANT pg_execute_server_program TO mc_agent_{a}"),
        format!("GRANT mc_agent_{b} TO mc_agent_{a}"),
        format!("GRANT USAGE ON SCHEMA mc_agent_{b} TO mc_agent_{a}"),
    ]);
    list
}

/// Statements PostgreSQL answers with a warning that nothing was granted: taken, to no effect.
const NOTHING_GRANTED: [&str; 3] = [
    "GRANT CREATE ON SCHEMA public TO CURRENT_USER",
    "GRANT ALL ON TABLE public.agent_sessions TO CURRENT_USER",
    "GRANT ALL ON ALL TABLES IN SCHEMA public TO PUBLIC",
];

#[test]
fn hostile_statements_are_refused_and_read_nothing() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        let (a, auth_a) = external::create_named(&db, "Hostile", "one").await?;
        let (b, auth_b) = external::create_named(&db, "Victim", "two").await?;
        scratch::write(&db, b, &auth_b, "secret", Some("victim's working data")).await?;
        change(&db, a, &auth_a, "CREATE TABLE notes (id int, body text)").await?;
        change(&db, b, &auth_b, "CREATE TABLE notes (id int, body text)").await?;
        change(&db, b, &auth_b, "INSERT INTO notes VALUES (1, 'victim''s table')").await?;
        for sql in hostile(a, b) {
            for write in [false, true] {
                let answer = if write { change(&db, a, &auth_a, &sql).await } else { read(&db, a, &auth_a, &sql).await };
                assert!(answer.is_err(), "{sql} (write: {write}) was taken: {answer:?}");
            }
        }
        for sql in NOTHING_GRANTED {
            let _ = change(&db, a, &auth_a, sql).await;
        }
        assert!(change(&db, a, &auth_a, "CREATE TABLE public.mine (i int)").await.is_err());
        assert!(read(&db, a, &auth_a, "SELECT owner FROM public.agent_sessions").await.is_err());
        // Each statement stays on a connection of its own, logged in as the session's role: there
        // is nothing to go back to, and what one statement set is gone by the next.
        for escape in ["RESET ROLE", "SET SESSION AUTHORIZATION DEFAULT", "RESET SESSION AUTHORIZATION", "RESET ALL"] {
            let _ = change(&db, a, &auth_a, escape).await;
            let after = read(&db, a, &auth_a, "SELECT owner FROM agent_sessions").await;
            assert!(matches!(after, Err(Refusal::Statement(_))), "{escape}, then a read of the store's sessions: {after:?}");
            let who = read(&db, a, &auth_a, "SELECT current_user || ' ' || session_user").await?;
            assert_eq!(first(&who), Some(format!("mc_agent_{a} mc_agent_{a}").as_str()), "{escape}");
        }
        // Nor does a setting the role gives itself, for this database or for every one.
        let defaults = "SELECT current_setting('work_mem') || ' ' || current_setting('hash_mem_multiplier')";
        let before = read(&db, a, &auth_a, defaults).await?;
        let database = read(&db, a, &auth_a, "SELECT current_database()").await?;
        let database = first(&database).ok_or("no database")?.replace('"', "\"\"");
        change(&db, a, &auth_a, &format!("ALTER ROLE mc_agent_{a} IN DATABASE \"{database}\" SET work_mem = '1900MB'")).await?;
        change(&db, a, &auth_a, &format!("ALTER ROLE mc_agent_{a} SET hash_mem_multiplier = 100")).await?;
        assert_eq!(read(&db, a, &auth_a, defaults).await?, before, "a setting carried into the next connection");
        change(&db, a, &auth_a, &format!("ALTER ROLE mc_agent_{a} SET search_path = public")).await?;
        let user = read(&db, a, &auth_a, "SELECT current_user || ' ' || session_user || ' ' || current_schemas(false)::text").await?;
        assert_eq!(first(&user), Some(format!("mc_agent_{a} mc_agent_{a} {{mc_agent_{a},public}}").as_str()));
        // Read only means read only.
        assert!(read(&db, a, &auth_a, "INSERT INTO notes VALUES (2, 'x')").await.is_err());
        assert!(read(&db, a, &auth_a, "CREATE TABLE more (i int)").await.is_err());
        // Nothing of the victim's changed, and no role, schema or large object was made.
        assert_eq!(scratch::read(&db, b, &auth_b, "secret").await?.as_deref(), Some("victim's working data"));
        assert_eq!(first(&read(&db, b, &auth_b, "SELECT body FROM notes").await?), Some("victim's table"));
        let made = db
            .query(
                "SELECT (SELECT count(*) FROM pg_roles WHERE rolname='helper') + (SELECT count(*) FROM pg_namespace WHERE nspname='elsewhere') \
                 + (SELECT count(*) FROM pg_largeobject_metadata) + (SELECT count(*) FROM pg_class WHERE relname IN ('mine','planted')) \
                 + (SELECT count(*) FROM pg_rewrite WHERE rulename='spoof') + (SELECT count(*) FROM pg_proc WHERE proname='steal')",
                &[],
            )
            .await?;
        assert_eq!(made.first().map(|row| row.get::<i64>(0)).transpose()?, Some(0));
        let roles = db
            .query(&format!("SELECT rolsuper OR rolcreaterole OR rolcreatedb OR rolbypassrls FROM pg_roles WHERE rolname='mc_agent_{a}'"), &[])
            .await?;
        assert_eq!(roles.first().map(|row| row.get::<bool>(0)).transpose()?, Some(false));
        // Junk is refused too, without harm.
        for junk in ["", "   ", "SELEC", "SELECT 1; SELECT 2", "\u{0}", "SELECT $1"] {
            assert!(read(&db, a, &auth_a, junk).await.is_err(), "{junk:?}");
        }
        assert!(read(&db, a, &auth_a, &"x".repeat(tables::STATEMENT_BYTES + 1)).await.is_err());
        // Still working afterwards.
        assert_eq!(first(&read(&db, a, &auth_a, "SELECT count(*) FROM notes").await?), Some("0"));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn dropping_a_runs_tables_removes_them_and_a_restore_drops_every_runs() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        let (a, auth_a) = external::create_named(&db, "Planner", "one").await?;
        let (b, auth_b) = external::create_named(&db, "Reviewer", "two").await?;
        change(&db, a, &auth_a, "CREATE TABLE notes (body text)").await?;
        change(&db, a, &auth_a, "INSERT INTO notes VALUES ('kept')").await?;
        tables::share(&db, a, &auth_a, "notes", Grantee::Session(b)).await?;
        assert!(scratch::local_usage(&db, a).await?.tables > 0);
        tables::local_drop(&db, a).await?;
        assert_eq!(scratch::local_usage(&db, a).await?.tables, 0);
        let gone = db
            .query(&format!("SELECT (SELECT count(*) FROM pg_roles WHERE rolname='mc_agent_{a}') + (SELECT count(*) FROM pg_namespace WHERE nspname='mc_agent_{a}')"), &[])
            .await?;
        assert_eq!(gone.first().map(|row| row.get::<i64>(0)).transpose()?, Some(0));
        assert!(read(&db, a, &auth_a, "SELECT body FROM notes").await.is_err());
        assert!(read(&db, b, &auth_b, &format!("SELECT body FROM mc_agent_{a}.notes")).await.is_err());
        // The run can start again, with an empty schema.
        change(&db, a, &auth_a, "CREATE TABLE notes (body text)").await?;

        // A backup keeps the shares, never the tables; restoring it drops every run's tables.
        tables::share(&db, a, &auth_a, "notes", Grantee::Session(b)).await?;
        let saved = backup::save(&db).await?;
        let envelope: serde_json::Value = serde_json::from_slice(&saved)?;
        assert_eq!(envelope["tables"]["agent_table_shares"].as_array().map(Vec::len), Some(1));
        change(&db, b, &auth_b, "CREATE TABLE later (i int)").await?;
        backup::restore(&db, &saved).await?;
        let schemas = db.query("SELECT count(*) FROM pg_namespace WHERE nspname LIKE 'mc\\_agent\\_%'", &[]).await?;
        assert_eq!(schemas.first().map(|row| row.get::<i64>(0)).transpose()?, Some(0));
        assert!(read(&db, b, &auth_b, "SELECT * FROM later").await.is_err());
        // The share, kept by name, applies again once the table is made again.
        change(&db, a, &auth_a, "CREATE TABLE notes (body text)").await?;
        change(&db, a, &auth_a, "INSERT INTO notes VALUES ('again')").await?;
        assert_eq!(first(&read(&db, b, &auth_b, &format!("SELECT body FROM mc_agent_{a}.notes")).await?), Some("again"));

        // A backup taken before shares existed (version 4) restores with none.
        let mut older = envelope.clone();
        older["tables"].as_object_mut().ok_or("no tables")?.remove("agent_table_shares").ok_or("no shares")?;
        older["schema"] = serde_json::json!(4);
        let bytes = serde_json::to_vec(&older["tables"])?;
        let digest = db.query("SELECT encode(sha256($1::bytea),'hex')", &[&bytes]).await?;
        older["sha256"] = serde_json::json!(digest.first().ok_or("no digest")?.get::<String>(0)?);
        backup::restore(&db, &serde_json::to_vec(&older)?).await?;
        let shares = db.query("SELECT count(*) FROM agent_table_shares", &[]).await?;
        assert_eq!(shares.first().map(|row| row.get::<i64>(0)).transpose()?, Some(0));
        db.close().await?;
        Ok(())
    })
}

/// Whether a session still has its schema, its scratch tables.
async fn has_schema(db: &PGlite, session: i64) -> Result<bool, mailcraft_agent_store::StoreError> {
    let rows = db.query("SELECT count(*) FROM pg_namespace WHERE nspname=$1", &[&format!("mc_agent_{session}")]).await?;
    Ok(rows.first().map(|row| row.get::<i64>(0)).transpose()? == Some(1))
}

#[test]
fn an_ended_sessions_tables_are_dropped_thirty_days_on_unless_the_person_keeps_them() -> Outcome {
    use mailcraft_agent_store::{desktop_queries::call, sessions};
    use serde_json::json;
    use std::time::SystemTime;
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        let (live, auth_l) = external::create_named(&db, "Worker", "live").await?;
        let (gone, auth_g) = external::create_named(&db, "Worker", "gone").await?;
        let (kept, auth_k) = external::create_named(&db, "Worker", "kept").await?;
        for (session, auth) in [(live, &auth_l), (gone, &auth_g), (kept, &auth_k)] {
            change(&db, session, auth, "CREATE TABLE notes (body text)").await?;
        }
        tables::share(&db, gone, &auth_g, "notes", Grantee::Session(live)).await?;
        let before_end = SystemTime::now();
        sessions::end(&db, gone, &auth_g).await?;
        sessions::local_end(&db, kept).await?;
        // Ending drops nothing: the person has 30 days to look, and keeps one session's.
        assert!(has_schema(&db, gone).await? && has_schema(&db, kept).await?);
        let keep = |session: i64, keep: bool| json!({"KeepTables":{"session":session,"keep":keep}});
        assert_eq!(call(&db, "local.storage", &keep(kept, true)).await?["kept"], true);
        assert_eq!(call(&db, "local.storage", &json!({"Usage":gone})).await?["kept"], false);
        assert!(call(&db, "local.storage", &keep(9999, true)).await.is_err());
        let expiry = tables::local_expiry(&db, gone).await?;
        let thirty = i64::from(tables::KEPT_DAYS) * 86_400;
        let ended_at = before_end.duration_since(SystemTime::UNIX_EPOCH)?.as_secs().cast_signed();
        assert!(expiry.drops_at.is_some_and(|at| (ended_at + thirty - 1..=ended_at + thirty + 60).contains(&at)), "{expiry:?}");
        assert_eq!(tables::local_expiry(&db, kept).await?, tables::Expiry { kept: true, drops_at: None });
        assert_eq!(tables::local_expiry(&db, live).await?.drops_at, None);

        // The clock, as the store's maintenance pass reads it: 29 days on, nothing goes.
        let day = Duration::from_secs(86_400);
        let now = SystemTime::now();
        assert_eq!(tables::drop_expired(&db, now + day * 29).await?, 0);
        assert!(has_schema(&db, gone).await?);
        // 30 days on, the ended session's tables and its shares go, and only those.
        assert_eq!(tables::drop_expired(&db, now + day * 30 + Duration::from_secs(60)).await?, 1);
        assert!(!has_schema(&db, gone).await?);
        let shares = db.query("SELECT count(*) FROM agent_table_shares WHERE session_id=$1", &[&gone]).await?;
        assert_eq!(shares.first().map(|row| row.get::<i64>(0)).transpose()?, Some(0));
        assert!(has_schema(&db, kept).await?, "kept by the person");
        // A session at work keeps its tables however long it runs.
        assert_eq!(tables::drop_expired(&db, now + day * 10_000).await?, 0);
        assert_eq!(first(&read(&db, live, &auth_l, "SELECT count(*) FROM notes").await?), Some("0"));
        // No longer kept, they go with the next pass.
        assert_eq!(call(&db, "local.storage", &keep(kept, false)).await?["kept"], false);
        assert_eq!(tables::drop_expired(&db, now + day * 31).await?, 1);
        assert!(!has_schema(&db, kept).await? && has_schema(&db, live).await?);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_sessions_role_reaches_no_search_by_meaning_vectors() -> Outcome {
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        mailcraft_agent_store::mail::add(&db, "me@example.com", "model", &[(1, vec![1, 2, 3])]).await?;
        let (a, auth_a) = external::create_named(&db, "Curious", "one").await?;
        for sql in [
            "SELECT identity, embedding FROM mail.meanings",
            "SELECT account, model FROM mail.meaning_sets",
            "DELETE FROM mail.meanings",
            "INSERT INTO mail.meaning_sets(account, model, dims) VALUES ('x', 'm', 1)",
            "CREATE TABLE mail.mine (i int)",
        ] {
            // Read only, a CREATE is refused before its schema is looked at.
            let modes: &[bool] = if sql.starts_with("CREATE") { &[true] } else { &[false, true] };
            for &write in modes {
                let answer = if write { change(&db, a, &auth_a, sql).await } else { read(&db, a, &auth_a, sql).await };
                let refused = matches!(&answer, Err(Refusal::Statement(why)) if why.contains("permission denied"));
                assert!(refused, "{sql} (write: {write}): {answer:?}");
            }
        }
        // The schema itself is out of reach: nothing in it can be named, nor its tables listed.
        let listed = read(&db, a, &auth_a, "SELECT count(*) FROM information_schema.tables WHERE table_schema='mail'").await?;
        assert_eq!(first(&listed), Some("0"));
        assert_eq!(mailcraft_agent_store::mail::state(&db, "me@example.com").await?.count, 1);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn the_desktop_channel_answers_with_rows_and_refuses_with_the_limits_name() -> Outcome {
    use mailcraft_agent_store::desktop_queries::{call, tables::call as tables_call};
    use serde_json::{Value, json};
    pollster::block_on(async {
        let dir = tempfile::tempdir()?;
        let db = open(dir.path()).await?;
        let a = call(&db, "agents.sessionCreate", &json!({"agent":"Planner"})).await?;
        let b = call(&db, "agents.sessionCreate", &json!({"agent":"Reviewer"})).await?;
        let with = |who: &Value, mut fields: Value| {
            fields["session"] = who["session"].clone();
            fields["credential"] = who["credential"].clone();
            fields
        };
        let ask = |method: &'static str, args: Value| {
            let db = &db;
            async move { tables_call(db, method, &args).await.ok_or("not a table method")? }
        };
        assert!(tables_call(&db, "agents.scratchRead", &json!({})).await.is_none());
        ask("agents.sqlExecute", with(&a, json!({"sql":"CREATE TABLE notes (body text)"}))).await?;
        ask("agents.sqlExecute", with(&a, json!({"sql":"INSERT INTO notes VALUES ('one'), (NULL)"}))).await?;
        let rows = ask("agents.sqlQuery", with(&a, json!({"sql":"SELECT body FROM notes ORDER BY body"}))).await?;
        assert_eq!(rows, json!({"columns":["body"],"rows":[["one"],[null]],"command":"SELECT 2"}));
        let slow = ask("agents.sqlQuery", with(&a, json!({"sql":"SELECT pg_sleep(3)","timeoutMs":200}))).await.err().unwrap_or_default();
        assert!(slow.contains("time limit of 200 ms"), "{slow}");
        for bad in [json!({"sql":"SELECT 1","timeoutMs":10001}), json!({"sql":"SELECT 1","timeoutMs":"1"}), json!({})] {
            assert!(ask("agents.sqlQuery", with(&a, bad)).await.is_err());
        }
        assert!(ask("agents.sqlQuery", json!({"session":1,"credential":"00000000-0000-0000-0000-000000000000","sql":"SELECT 1"})).await.is_err());
        // A share names exactly one grantee.
        let both = json!({"table":"notes","withSession":b["session"],"withConversation":1});
        assert!(ask("agents.sqlShare", with(&a, both)).await.is_err());
        let shared = ask("agents.sqlShare", with(&a, json!({"table":"notes","withSession":b["session"]}))).await?;
        assert_eq!(shared["added"], true);
        let theirs = json!({"sql":format!("SELECT count(*) FROM mc_agent_{}.notes", a["session"])});
        assert_eq!(ask("agents.sqlQuery", with(&b, theirs.clone())).await?["rows"], json!([["2"]]));

        // The person's settings page: the run's tables' size, then dropping them.
        let session = a["session"].as_i64().ok_or("no session")?;
        let usage = call(&db, "local.storage", &json!({"Usage":session})).await?;
        assert!(usage["tables"].as_i64().is_some_and(|bytes| bytes > 0), "{usage}");
        let dropped = call(&db, "local.storage", &json!({"DropTables":session})).await?;
        assert_eq!(dropped["tables"], 0);
        assert!(ask("agents.sqlQuery", with(&b, theirs)).await.is_err());
        db.close().await?;
        Ok(())
    })
}
