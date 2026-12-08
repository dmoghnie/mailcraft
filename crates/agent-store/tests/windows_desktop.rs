//! Exercise the desktop helpers' shared RPC dispatch against the host's bundled PostgreSQL.
#![cfg(any(target_os = "linux", target_os = "macos"))]

#[test]
fn committed_notifications_session_isolation_and_reopen() -> Result<(), Box<dyn std::error::Error>> {
    use desktop_queries::call;
    use mailcraft_agent_store::{desktop_queries, external, open};
    use serde_json::json;
    pollster::block_on(async {
        let root = tempfile::tempdir()?;
        let data = root.path().join("agents");
        let db = open(&data).await?;
        let notifications = desktop_queries::subscribe(&db).await?;
        let a = call(&db, "agents.sessionCreate", &json!({"agent":"first","run":"one"})).await?;
        let b = call(&db, "agents.sessionCreate", &json!({"agent":"second","run":"two"})).await?;
        let (id, token) = (a["session"].as_i64().ok_or("missing id")?, a["credential"].as_str().ok_or("missing token")?);
        let room = call(&db, "agents.conversationCreate", &json!({"session":id,"credential":token,"recipients":[b["session"]]})).await?;
        let msg = call(
            &db,
            "agents.messageSend",
            &json!({"session":id,"credential":token,"conversation":room["conversation"],"requestId":"first","body":"synthetic"}),
        )
        .await?;
        let mut event = false;
        loop {
            let (kind, n, _) = notifications.recv_timeout(std::time::Duration::from_secs(5))?;
            if kind == "event" {
                event = true;
            }
            if kind == "message" && Some(n) == msg["message"].as_i64() {
                break;
            }
        }
        assert!(event);
        external::remember(&db, id, token, "fixture", "sample", &[1., 0.]).await?;
        let backup = root.path().join("backup");
        call(&db, "local.storage", &json!({"Save":backup})).await?;
        db.close().await?;
        let db = open(&data).await?;
        let rows = call(
            &db,
            "agents.messages",
            &json!({"session":b["session"],"credential":b["credential"],"conversation":room["conversation"],"after":0,"limit":8}),
        )
        .await?;
        assert_eq!(rows["messages"][0]["id"], msg["message"]);
        let query = |s, t| json!({"session":s,"credential":t,"embedding":[1.,0.],"model":"fixture","limit":3});
        let recall = call(&db, "agents.memorySearch", &query(&a["session"], &a["credential"])).await?;
        assert_eq!(recall["memories"][0]["body"], "sample");
        let other = call(&db, "agents.memorySearch", &query(&b["session"], &b["credential"])).await?;
        assert_eq!(other["memories"], json!([]));
        assert!(call(&db, "agents.memorySearch", &query(&a["session"], &b["credential"])).await.is_err());
        let rows = call(&db, "agents.sessions", &json!({"credentials":[token],"limit":8})).await?;
        assert_eq!(rows["sessions"].as_array().ok_or("missing rows")?.len(), 1);
        call(&db, "local.storage", &json!({"Restore":backup})).await?;
        let rows = call(&db, "local.directory", &json!({"view":"Runs","search":""})).await?;
        assert_eq!(rows.as_array().ok_or("missing runs")?.len(), 2);
        db.close().await?;
        Ok(())
    })
}
