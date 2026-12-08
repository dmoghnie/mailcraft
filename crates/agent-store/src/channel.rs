//! Named channels agents publish and subscribe on: a third kind of conversation.
//!
//! A channel is a conversation with a row in `agent_channels`: a name unique in the store, its
//! creator as owner, and who may publish and subscribe (every session, or those the owner
//! listed). Its subscribers are its active members; their acknowledged cursor is a position in
//! the channel, so one that was away resumes where it stopped. A publish is committed once per
//! request ID and wakes listeners only when it commits. Only the newest [`KEPT_MESSAGES`] are
//! kept: a subscriber whose cursor is older is told how many it missed.
use pglite::{Error, PGlite, Transaction};

/// The most channels one session owns.
pub const CHANNELS_PER_OWNER: i64 = 16;
/// The most sessions subscribed to one channel at once, its owner among them.
pub const SUBSCRIBERS_PER_CHANNEL: usize = 32;
/// The most other sessions listed for one right: the owner is a subscriber too, so every
/// session listed to subscribe can be subscribed at once.
pub const LISTED_SESSIONS: usize = SUBSCRIBERS_PER_CHANNEL - 1;
/// The largest message, as a mailbox message.
pub const MESSAGE_BYTES: usize = 16_384;
/// The messages kept per channel: a publish beyond them removes the oldest.
pub const KEPT_MESSAGES: i64 = 256;
/// The database notification a committed publish sends: `channel:message`, both row IDs.
pub const NOTIFICATION: &str = "mailcraft_agent_channels";

/// The longest channel name.
const NAME_CHARS: usize = 64;

/// Who may publish, or subscribe, besides the owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    /// Every session in the store: all of them are the person's.
    Everyone,
    /// Only these sessions.
    Listed(Vec<i64>),
}

/// A message as a subscriber reads it.
#[derive(Debug, PartialEq, Eq)]
pub struct ChannelMessage {
    pub id: i64,
    pub position: i64,
    pub sender: i64,
    pub body: String,
}

/// A page of a channel after a cursor, and how many messages were removed before it was read.
#[derive(Debug, PartialEq, Eq)]
pub struct Page {
    pub channel: i64,
    pub messages: Vec<ChannelMessage>,
    pub missed: i64,
}

/// A committed publish.
#[derive(Debug, PartialEq, Eq)]
pub struct Published {
    pub channel: i64,
    pub message: i64,
    pub position: i64,
}

fn unavailable() -> Error {
    Error::Protocol("channel unavailable".into())
}

/// Lower-case letters, digits, dots, hyphens and underscores, starting with a letter or digit.
pub fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name.len() <= NAME_CHARS
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_'))
}

fn check_name(name: &str) -> Result<(), Error> {
    if valid_name(name) { Ok(()) } else { Err(Error::Protocol("invalid channel name".into())) }
}

fn check_list(access: &Access, owner: i64) -> Result<&[i64], Error> {
    let Access::Listed(ids) = access else { return Ok(&[]) };
    let unique: std::collections::BTreeSet<_> = ids.iter().collect();
    if ids.len() > LISTED_SESSIONS || unique.len() != ids.len() || ids.iter().any(|id| *id <= 0 || *id == owner) {
        return Err(Error::Protocol(format!("expected up to {LISTED_SESSIONS} other sessions, each listed once")));
    }
    Ok(ids)
}

/// What a session may do on a channel, read with the channel's row locked.
struct Locked {
    id: i64,
    owner: i64,
    publish_open: bool,
    subscribe_open: bool,
    published: i64,
    listed_publisher: bool,
    listed_subscriber: bool,
}

impl Locked {
    fn may_publish(&self, session: i64) -> bool {
        self.owner == session || self.publish_open || self.listed_publisher
    }
    fn may_subscribe(&self, session: i64) -> bool {
        self.owner == session || self.subscribe_open || self.listed_subscriber
    }
}

/// Lock the channel's row, so publishes and subscriptions to it take their turn.
async fn lock(tx: &Transaction<'_>, name: &str, session: i64) -> Result<Locked, Error> {
    let rows = tx
        .query(
            "SELECT ch.conversation,c.creator,ch.publish_open,ch.subscribe_open,ch.published,
                coalesce(g.may_publish,false),coalesce(g.may_subscribe,false)
             FROM agent_channels ch JOIN agent_conversations c ON c.id=ch.conversation
             LEFT JOIN agent_channel_grants g ON g.conversation=ch.conversation AND g.session_id=$2
             WHERE ch.name=$1 FOR UPDATE OF ch",
            &[&name, &session],
        )
        .await?;
    let row = rows.first().ok_or_else(unavailable)?;
    Ok(Locked {
        id: row.get(0)?,
        owner: row.get(1)?,
        publish_open: row.get(2)?,
        subscribe_open: row.get(3)?,
        published: row.get(4)?,
        listed_publisher: row.get(5)?,
        listed_subscriber: row.get(6)?,
    })
}

/// Create a channel the caller owns and is subscribed to. Creating one the caller already owns
/// returns it as it is; `false` says so.
pub async fn create(db: &PGlite, owner: i64, credential: &str, name: &str, publishers: &Access, subscribers: &Access) -> Result<(i64, bool), Error> {
    check_name(name)?;
    let (listed_publishers, listed_subscribers) = (check_list(publishers, owner)?, check_list(subscribers, owner)?);
    super::external::authorized_owner(db, owner, credential).await?;
    let tx = db.transaction().await?;
    // Count this owner's channels one creation at a time.
    tx.query("SELECT id FROM agent_sessions WHERE id=$1 FOR UPDATE", &[&owner]).await?;
    let existing = tx
        .query(
            "SELECT ch.conversation,c.creator FROM agent_channels ch JOIN agent_conversations c ON c.id=ch.conversation WHERE ch.name=$1",
            &[&name],
        )
        .await?;
    if let Some(row) = existing.first() {
        if row.get::<i64>(1)? != owner {
            return Err(Error::Protocol("another session has a channel of this name".into()));
        }
        let id = row.get(0)?;
        tx.commit().await?;
        return Ok((id, false));
    }
    let owned =
        tx.query("SELECT count(*) FROM agent_channels ch JOIN agent_conversations c ON c.id=ch.conversation WHERE c.creator=$1", &[&owner]).await?;
    if owned.first().ok_or_else(unavailable)?.get::<i64>(0)? >= CHANNELS_PER_OWNER {
        return Err(Error::Protocol(format!("a session owns at most {CHANNELS_PER_OWNER} channels")));
    }
    let rows = tx.query("INSERT INTO agent_conversations(creator,is_group) VALUES ($1,true) RETURNING id", &[&owner]).await?;
    let channel = rows.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    tx.query(
        "INSERT INTO agent_channels(conversation,name,publish_open,subscribe_open) VALUES ($1,$2,$3,$4)",
        &[&channel, &name, &(*publishers == Access::Everyone), &(*subscribers == Access::Everyone)],
    )
    .await?;
    let listed: std::collections::BTreeSet<i64> = listed_publishers.iter().chain(listed_subscribers).copied().collect();
    for session in listed {
        tx.query(
            "INSERT INTO agent_channel_grants(conversation,session_id,may_publish,may_subscribe) VALUES ($1,$2,$3,$4)",
            &[&channel, &session, &listed_publishers.contains(&session), &listed_subscribers.contains(&session)],
        )
        .await?;
    }
    tx.query("INSERT INTO agent_conversation_members(conversation,session_id) VALUES ($1,$2)", &[&channel, &owner]).await?;
    tx.commit().await?;
    Ok((channel, true))
}

/// Subscribe from the newest message on: later reads without a cursor start after it. Already
/// subscribed, the saved cursor stays. Returns the channel and the cursor.
pub async fn subscribe(db: &PGlite, session: i64, credential: &str, name: &str) -> Result<(i64, i64), Error> {
    check_name(name)?;
    super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    let channel = lock(&tx, name, session).await?;
    if !channel.may_subscribe(session) {
        return Err(unavailable());
    }
    let current = tx
        .query("SELECT acknowledged FROM agent_conversation_members WHERE conversation=$1 AND session_id=$2 AND active", &[&channel.id, &session])
        .await?;
    if let Some(row) = current.first() {
        let cursor = row.get(0)?;
        tx.commit().await?;
        return Ok((channel.id, cursor));
    }
    let count = tx.query("SELECT count(*) FROM agent_conversation_members WHERE conversation=$1 AND active", &[&channel.id]).await?;
    if usize::try_from(count.first().ok_or_else(unavailable)?.get::<i64>(0)?).unwrap_or(usize::MAX) >= SUBSCRIBERS_PER_CHANNEL {
        return Err(Error::Protocol(format!("a channel has at most {SUBSCRIBERS_PER_CHANNEL} subscribers")));
    }
    tx.query(
        "INSERT INTO agent_conversation_members(conversation,session_id,acknowledged) VALUES ($1,$2,$3)
         ON CONFLICT (conversation,session_id) DO UPDATE SET active=true, acknowledged=EXCLUDED.acknowledged",
        &[&channel.id, &session, &channel.published],
    )
    .await?;
    tx.commit().await?;
    Ok((channel.id, channel.published))
}

/// Stop receiving a channel's messages. The messages already published keep their sender.
pub async fn unsubscribe(db: &PGlite, session: i64, credential: &str, name: &str) -> Result<i64, Error> {
    check_name(name)?;
    super::external::authorized_owner(db, session, credential).await?;
    let rows = crate::query(
        db,
        "UPDATE agent_conversation_members m SET active=false FROM agent_channels ch
         WHERE ch.conversation=m.conversation AND ch.name=$1 AND m.session_id=$2 RETURNING m.conversation",
        &[&name, &session],
    )
    .await?;
    rows.first().ok_or_else(unavailable)?.get(0)
}

/// Commit once per sender-supplied request ID, remove what is past the kept messages, and wake
/// listeners only after commit. A request ID is remembered while its message is kept.
pub async fn publish(db: &PGlite, session: i64, credential: &str, name: &str, request_id: &str, body: &str) -> Result<Published, Error> {
    check_name(name)?;
    if request_id.is_empty() || request_id.len() > 128 || body.is_empty() || body.len() > MESSAGE_BYTES {
        return Err(Error::Protocol("invalid message or request ID size".into()));
    }
    super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    // The row lock gives positions out in commit order, so a cursor never passes an uncommitted message.
    let channel = lock(&tx, name, session).await?;
    if !channel.may_publish(session) {
        return Err(unavailable());
    }
    let prior = tx
        .query(
            "SELECT id,body,channel_position FROM agent_messages WHERE conversation=$1 AND sender=$2 AND request_id=$3",
            &[&channel.id, &session, &request_id],
        )
        .await?;
    if let Some(row) = prior.first() {
        if row.get::<String>(1)? != body {
            return Err(Error::Protocol("request ID already used for a different message".into()));
        }
        let (message, position) = (row.get(0)?, row.get::<Option<i64>>(2)?.ok_or_else(unavailable)?);
        tx.commit().await?;
        return Ok(Published { channel: channel.id, message, position });
    }
    // A publisher that isn't subscribed is an inactive member, as its messages' sender.
    tx.query(
        "INSERT INTO agent_conversation_members(conversation,session_id,active) VALUES ($1,$2,false) ON CONFLICT DO NOTHING",
        &[&channel.id, &session],
    )
    .await?;
    let position = channel.published.checked_add(1).ok_or_else(unavailable)?;
    let rows = tx
        .query(
            "INSERT INTO agent_messages(conversation,sender,request_id,body,channel_position) VALUES ($1,$2,$3,$4,$5) RETURNING id",
            &[&channel.id, &session, &request_id, &body, &position],
        )
        .await?;
    let message = rows.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    tx.query("UPDATE agent_channels SET published=$2 WHERE conversation=$1", &[&channel.id, &position]).await?;
    tx.query("DELETE FROM agent_messages WHERE conversation=$1 AND channel_position<=$2", &[&channel.id, &(position - KEPT_MESSAGES)]).await?;
    tx.query("SELECT pg_notify($1,$2)", &[&NOTIFICATION, &format!("{}:{message}", channel.id)]).await?;
    tx.commit().await?;
    Ok(Published { channel: channel.id, message, position })
}

/// Read a subscribed channel after the explicit position, or after this subscriber's saved
/// cursor. Messages removed before they were read are counted in `missed`, never skipped
/// silently.
pub async fn read(db: &PGlite, session: i64, credential: &str, name: &str, after: Option<i64>, limit: u8) -> Result<Page, Error> {
    check_name(name)?;
    if after.is_some_and(|position| position < 0) || limit == 0 {
        return Err(Error::Protocol("invalid channel page".into()));
    }
    super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    // One snapshot for the oldest kept message and the page, so a removal between them can't
    // hide a gap.
    tx.exec("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY").await?;
    let rows = tx
        .query(
            "SELECT m.conversation,m.acknowledged,ch.published,
                (SELECT min(channel_position) FROM agent_messages WHERE conversation=m.conversation)
             FROM agent_conversation_members m JOIN agent_channels ch ON ch.conversation=m.conversation
             WHERE ch.name=$1 AND m.session_id=$2 AND m.active",
            &[&name, &session],
        )
        .await?;
    let row = rows.first().ok_or_else(unavailable)?;
    let (channel, saved, published) = (row.get::<i64>(0)?, row.get::<i64>(1)?, row.get::<i64>(2)?);
    let oldest = row.get::<Option<i64>>(3)?.unwrap_or(published.saturating_add(1));
    let cursor = after.unwrap_or(saved);
    let rows = tx
        .query(
            "SELECT id,channel_position,sender,body FROM agent_messages WHERE conversation=$1 AND channel_position>$2
             ORDER BY channel_position LIMIT $3",
            &[&channel, &cursor, &i64::from(limit)],
        )
        .await?;
    let messages = rows
        .iter()
        .map(|r| Ok(ChannelMessage { id: r.get(0)?, position: r.get(1)?, sender: r.get(2)?, body: r.get(3)? }))
        .collect::<Result<Vec<_>, Error>>()?;
    tx.commit().await?;
    let missed = oldest.saturating_sub(1).min(published).saturating_sub(cursor).max(0);
    Ok(Page { channel, messages, missed })
}

/// Move this subscriber's cursor forward to a position already published.
pub async fn acknowledge(db: &PGlite, session: i64, credential: &str, name: &str, position: i64) -> Result<i64, Error> {
    check_name(name)?;
    if position < 1 {
        return Err(Error::Protocol("invalid channel position".into()));
    }
    super::external::authorized_owner(db, session, credential).await?;
    let rows = crate::query(
        db,
        "UPDATE agent_conversation_members m SET acknowledged=greatest(m.acknowledged,$3) FROM agent_channels ch
         WHERE ch.conversation=m.conversation AND ch.name=$1 AND m.session_id=$2 AND m.active AND $3<=ch.published
         RETURNING m.acknowledged",
        &[&name, &session, &position],
    )
    .await?;
    rows.first().ok_or_else(unavailable)?.get(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_and_short() {
        for good in ["tasks", "tasks.offered", "a", "0-9_x", &"a".repeat(64)] {
            assert!(valid_name(good), "{good}");
        }
        for bad in ["", "Tasks", ".tasks", "tasks offered", "tâches", &"a".repeat(65), "a/b"] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn lists_name_other_sessions_once() {
        assert!(check_list(&Access::Everyone, 1).is_ok());
        assert!(check_list(&Access::Listed(vec![2, 3]), 1).is_ok());
        for bad in [vec![1], vec![2, 2], vec![0], (2..=34).collect()] {
            assert!(check_list(&Access::Listed(bad), 1).is_err());
        }
    }
}
