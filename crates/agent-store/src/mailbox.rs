//! Direct and group conversations addressed to authenticated agent sessions. Channels are
//! conversations too, with rules of their own (`channel.rs`): none of these functions reach them.
use pglite::{Error, PGlite};

/// Start a conversation with the supplied recipients. The creator is included automatically.
pub async fn create(db: &PGlite, creator: i64, credential: &str, recipients: &[i64]) -> Result<i64, Error> {
    if recipients.is_empty() || recipients.len() > 31 || recipients.iter().any(|id| *id <= 0 || *id == creator) {
        return Err(Error::Protocol("expected one to 31 other sessions".into()));
    }
    let unique: std::collections::BTreeSet<_> = recipients.iter().copied().collect();
    if unique.len() != recipients.len() {
        return Err(Error::Protocol("each recipient must be listed once".into()));
    }
    super::external::authorized_owner(db, creator, credential).await?;
    let tx = db.transaction().await?;
    let rows =
        tx.query("INSERT INTO agent_conversations(creator,is_group) VALUES ($1,$2) RETURNING id", &[&creator, &(recipients.len() > 1)]).await?;
    let conversation = rows.first().ok_or_else(|| Error::Protocol("could not create conversation".into()))?.get::<i64>(0)?;
    for member in std::iter::once(creator).chain(unique) {
        if !live(&tx, member).await? {
            tx.rollback().await?;
            return Err(Error::Protocol("agent session unavailable".into()));
        }
        tx.query("INSERT INTO agent_conversation_members(conversation,session_id) VALUES ($1,$2)", &[&conversation, &member]).await?;
    }
    tx.commit().await?;
    Ok(conversation)
}

/// Whether `session` hasn't ended, its row held until commit: an end waits for the membership
/// being made, then leaves it, and one made after an end is refused. A session that ended has
/// left its conversations and joins none again.
async fn live(tx: &pglite::Transaction<'_>, session: i64) -> Result<bool, Error> {
    Ok(!tx.query("SELECT 1 FROM agent_sessions WHERE id=$1 AND ended_at IS NULL FOR SHARE", &[&session]).await?.is_empty())
}

/// Page through the caller's conversations by descending conversation ID.
pub async fn list(db: &PGlite, session: i64, credential: &str, before: Option<i64>, limit: u8) -> Result<Vec<(i64, bool)>, Error> {
    super::external::authorized_owner(db, session, credential).await?;
    let rows = crate::query(
        db,
        "SELECT c.id,c.is_group FROM agent_conversations c JOIN agent_conversation_members m ON m.conversation=c.id
         WHERE m.active AND m.session_id=$1 AND ($2::bigint IS NULL OR c.id<$2) AND NOT EXISTS (SELECT 1 FROM agent_channels ch WHERE ch.conversation=c.id)
         ORDER BY c.id DESC LIMIT $3",
        &[&session, &before, &i64::from(limit)],
    )
    .await?;
    rows.iter().map(|row| Ok((row.get(0)?, row.get(1)?))).collect()
}

/// A committed message. IDs serve as replay cursors within their conversation.
#[derive(Debug, PartialEq, Eq)]
pub struct Message {
    pub id: i64,
    pub sender: i64,
    pub body: String,
    pub reply_to: Option<i64>,
}

/// Commit once per sender-supplied request ID and wake listeners only after commit.
pub async fn send(
    db: &PGlite,
    session: i64,
    credential: &str,
    conversation: i64,
    request_id: &str,
    body: &str,
    reply_to: Option<i64>,
) -> Result<i64, Error> {
    if request_id.is_empty() || request_id.len() > 128 || body.is_empty() || body.len() > 16_384 {
        return Err(Error::Protocol("invalid message or request ID size".into()));
    }
    super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    // Serialize allocation before INSERT so a later cursor cannot skip a still-uncommitted message.
    let member = tx
        .query(
            "SELECT c.id FROM agent_conversations c JOIN agent_conversation_members m ON m.conversation=c.id
        WHERE c.id=$1 AND m.active AND m.session_id=$2 AND NOT EXISTS (SELECT 1 FROM agent_channels ch WHERE ch.conversation=c.id)
        FOR UPDATE OF c, m",
            &[&conversation, &session],
        )
        .await?;
    if member.is_empty() {
        return Err(Error::Protocol("conversation unavailable".into()));
    }
    let prior = tx
        .query(
            "SELECT id,body,reply_to FROM agent_messages WHERE conversation=$1 AND sender=$2 AND request_id=$3",
            &[&conversation, &session, &request_id],
        )
        .await?;
    if let Some(row) = prior.first() {
        if row.get::<String>(1)? != body || row.get::<Option<i64>>(2)? != reply_to {
            return Err(Error::Protocol("request ID already used for a different message".into()));
        }
        let id = row.get(0)?;
        tx.commit().await?;
        return Ok(id);
    }
    if let Some(parent) = reply_to {
        // Bound the ancestry walk even for databases containing older, longer chains.
        let chain = tx
            .query(
                "WITH RECURSIVE ancestors(reply_to,depth) AS (
                 SELECT reply_to,1 FROM agent_messages WHERE conversation=$1 AND id=$2
                 UNION ALL
                 SELECT m.reply_to,a.depth+1 FROM ancestors a JOIN agent_messages m ON m.id=a.reply_to
                 WHERE m.conversation=$1 AND a.depth < 17
             ) SELECT EXISTS (SELECT 1 FROM ancestors WHERE depth > 16)",
                &[&conversation, &parent],
            )
            .await?;
        if chain.first().ok_or_else(|| Error::Protocol("message unavailable".into()))?.get::<bool>(0)? {
            return Err(Error::Protocol("agent reply chain reached its limit of 16 replies".into()));
        }
    }
    let rows = tx
        .query(
            "INSERT INTO agent_messages(conversation,sender,request_id,body,reply_to) VALUES ($1,$2,$3,$4,$5) RETURNING id",
            &[&conversation, &session, &request_id, &body, &reply_to],
        )
        .await?;
    let id = rows.first().ok_or_else(|| Error::Protocol("message unavailable".into()))?.get::<i64>(0)?;
    tx.query("SELECT pg_notify('mailcraft_agent_messages',$1)", &[&id.to_string()]).await?;
    tx.commit().await?;
    Ok(id)
}

/// Read a page after the explicit cursor, or resume from this member’s saved acknowledgement.
pub async fn read(db: &PGlite, session: i64, credential: &str, conversation: i64, after: Option<i64>, limit: u8) -> Result<Vec<Message>, Error> {
    super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    let rows = tx
        .query(
            "SELECT acknowledged FROM agent_conversation_members m WHERE active AND conversation=$1 AND session_id=$2
             AND NOT EXISTS (SELECT 1 FROM agent_channels ch WHERE ch.conversation=m.conversation) FOR SHARE OF m",
            &[&conversation, &session],
        )
        .await?;
    let member = rows.first().ok_or_else(|| Error::Protocol("conversation unavailable".into()))?;
    let cursor = after.unwrap_or(member.get::<i64>(0)?);
    let rows = tx
        .query(
            "SELECT id,sender,body,reply_to FROM agent_messages WHERE conversation=$1 AND id>$2 ORDER BY id LIMIT $3",
            &[&conversation, &cursor, &i64::from(limit)],
        )
        .await?;
    let messages = rows
        .iter()
        .map(|r| Ok(Message { id: r.get(0)?, sender: r.get(1)?, body: r.get(2)?, reply_to: r.get(3)? }))
        .collect::<Result<Vec<_>, Error>>()?;
    tx.commit().await?;
    Ok(messages)
}

/// Advance this member's read position to an existing message in the same conversation.
pub async fn acknowledge(db: &PGlite, session: i64, credential: &str, conversation: i64, message: i64) -> Result<i64, Error> {
    super::external::authorized_owner(db, session, credential).await?;
    let rows = crate::query(
        db,
        "UPDATE agent_conversation_members m SET acknowledged=greatest(m.acknowledged,$3)
         WHERE m.active AND m.conversation=$1 AND m.session_id=$2
         AND NOT EXISTS (SELECT 1 FROM agent_channels ch WHERE ch.conversation=m.conversation) AND EXISTS
         (SELECT 1 FROM agent_messages WHERE conversation=m.conversation AND id=$3)
         RETURNING m.acknowledged",
        &[&conversation, &session, &message],
    )
    .await?;
    rows.first().ok_or_else(|| Error::Protocol("message unavailable".into()))?.get(0)
}

/// Grant or revoke access to a group's transcript. Keep past authorship after revocation.
pub async fn set_member(db: &PGlite, creator: i64, credential: &str, conversation: i64, member: i64, active: bool) -> Result<(), Error> {
    super::external::authorized_owner(db, creator, credential).await?;
    if member == creator || member <= 0 {
        return Err(Error::Protocol("expected another session".into()));
    }
    let tx = db.transaction().await?;
    let rows = tx
        .query(
            "SELECT id FROM agent_conversations c WHERE id=$1 AND creator=$2 AND is_group
             AND NOT EXISTS (SELECT 1 FROM agent_channels ch WHERE ch.conversation=c.id) FOR UPDATE OF c",
            &[&conversation, &creator],
        )
        .await?;
    if rows.is_empty() {
        return Err(Error::Protocol("group unavailable".into()));
    }
    if active {
        if !live(&tx, member).await? {
            return Err(Error::Protocol("agent session unavailable".into()));
        }
        let count = tx
            .query("SELECT count(*) FROM agent_conversation_members WHERE conversation=$1 AND session_id<>$2 AND active", &[&conversation, &member])
            .await?;
        if count.first().ok_or_else(|| Error::Protocol("group unavailable".into()))?.get::<i64>(0)? >= 32 {
            return Err(Error::Protocol("group already has 32 members".into()));
        }
        tx.query(
            "INSERT INTO agent_conversation_members(conversation,session_id) VALUES ($1,$2)
            ON CONFLICT (conversation,session_id) DO UPDATE SET active=true",
            &[&conversation, &member],
        )
        .await?;
    } else {
        tx.query("UPDATE agent_conversation_members SET active=false WHERE conversation=$1 AND session_id=$2", &[&conversation, &member]).await?;
    }
    tx.commit().await?;
    Ok(())
}
