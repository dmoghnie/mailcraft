//! Scripts agents write, share and review, with who wrote and reviewed each recorded.
//!
//! The store holds drafts, reviews and authorship; the plugin library on disk stays the one home
//! of kept scripts. A draft becomes a kept script only when the person approves it in the window,
//! and nothing here runs one. A draft's text never changes: a revision is a new draft naming the
//! one it changes.
use pglite::{Error, PGlite, Transaction};

/// The longest draft, in characters: a model-written script's limit.
pub const SOURCE_MOST: usize = 20_000;
/// The longest review notes, in bytes.
pub const NOTES_MOST: usize = 8192;
/// The longest description, in characters.
const ABOUT_MOST: usize = 500;
/// The most parameters a draft takes, and the largest list of them, in bytes.
const PARAMS_MOST: usize = 8;
const PARAMS_BYTES: usize = 8192;
/// The most sessions and groups one draft is shared with.
const SHARES_MOST: i64 = 32;
/// The most reviews read with a draft.
const REVIEWS_READ: i64 = 64;
/// What a reviewer may say of a draft.
pub const VERDICTS: [&str; 3] = ["keep", "change", "reject"];

/// Whether a session can see draft `d` (the query's `$1` is the session): it wrote it, it was
/// shared with it, or with a group it is an active member of.
const VISIBLE: &str = "(d.author=$1 OR EXISTS (SELECT 1 FROM agent_script_shares h WHERE h.draft=d.id AND (h.session_id=$1 OR EXISTS
    (SELECT 1 FROM agent_conversation_members m WHERE m.conversation=h.conversation AND m.session_id=$1 AND m.active))))";

fn invalid(what: &str) -> Error {
    Error::Protocol(format!("invalid script draft: {what}"))
}

fn unavailable() -> Error {
    Error::Protocol("script draft unavailable".into())
}

/// A draft as its author writes it.
pub struct NewDraft<'a> {
    /// The name it would be kept under (`waiting_on_me`).
    pub name: &'a str,
    /// What it does and gives.
    pub about: &'a str,
    /// What it takes: a JSON list of `{"name", "about"}`.
    pub params: &'a str,
    /// Its code, in Rhai.
    pub source: &'a str,
    /// The kept script it changes, by name.
    pub base_script: Option<&'a str>,
    /// That kept script's revision (64 hex digits), as the window recorded it when it let the
    /// draft be written: given with `base_script`, and only with it.
    pub base_revision: Option<&'a str>,
    /// The draft it revises.
    pub base_draft: Option<i64>,
    /// Its text came from a message's content.
    pub from_mail: bool,
}

/// Whom a draft is shared with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Session(i64),
    Conversation(i64),
}

/// A session, as a draft names its author or a reviewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub session: i64,
    pub agent: String,
    pub run: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub id: i64,
    pub reviewer: Person,
    pub verdict: String,
    pub notes: String,
}

/// A draft in a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub id: i64,
    pub name: String,
    pub author: i64,
    pub state: String,
    pub from_mail: bool,
}

/// A draft, whole, with its reviews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub id: i64,
    pub author: Person,
    pub name: String,
    pub about: String,
    /// What it takes, as JSON.
    pub params: String,
    pub source: String,
    pub base_script: Option<String>,
    /// The revision of `base_script` the draft was written against.
    pub base_revision: Option<String>,
    pub base_draft: Option<i64>,
    pub state: String,
    pub from_mail: bool,
    pub reviews: Vec<Review>,
}

/// Whether `name` is one a kept script may have: lower-case letters, digits and `_`, starting
/// with a letter, at most 40 characters.
fn name_ok(name: &str) -> bool {
    name.len() <= 40
        && name.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn check(draft: &NewDraft<'_>) -> Result<(), Error> {
    if !name_ok(draft.name) || draft.base_script.is_some_and(|base| !name_ok(base)) {
        return Err(invalid("a name is at most 40 lower-case letters, digits and _, starting with a letter"));
    }
    let about = draft.about.trim();
    if about.is_empty() || about.chars().count() > ABOUT_MOST || about.chars().any(|c| c.is_control() && c != '\n') {
        return Err(invalid("say what it does in 1 to 500 characters"));
    }
    let source = draft.source.trim();
    if source.is_empty() || source.chars().count() > SOURCE_MOST {
        return Err(invalid("its code is from 1 to 20000 characters"));
    }
    if draft.base_script.is_some() && draft.base_draft.is_some() {
        return Err(invalid("it changes a kept script or a draft, not both"));
    }
    let revision_ok = |r: &str| r.len() == 64 && r.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if draft.base_script.is_some() != draft.base_revision.is_some() || draft.base_revision.is_some_and(|r| !revision_ok(r)) {
        return Err(invalid("a kept script it changes comes with the revision the window recorded"));
    }
    if draft.base_draft.is_some_and(|id| id <= 0) {
        return Err(invalid("the draft it revises"));
    }
    let params: serde_json::Value = serde_json::from_str(draft.params).map_err(|_| invalid("what it takes is a list"))?;
    let listed = params.as_array().filter(|list| list.len() <= PARAMS_MOST && draft.params.len() <= PARAMS_BYTES);
    let named = |p: &serde_json::Value| {
        p.as_object().is_some_and(|o| {
            o.get("name").and_then(serde_json::Value::as_str).is_some_and(name_ok)
                && o.get("about").is_none_or(serde_json::Value::is_string)
                && o.keys().all(|k| k == "name" || k == "about")
        })
    };
    if !listed.is_some_and(|list| list.iter().all(named)) {
        return Err(invalid("what it takes is at most 8 of {\"name\", \"about\"}"));
    }
    Ok(())
}

/// The caller's session held until the transaction ends, so a restore can't swap it meanwhile.
async fn hold(tx: &Transaction<'_>, session: i64, owner: &str) -> Result<(), Error> {
    if tx.query("SELECT id FROM agent_sessions WHERE id=$1 AND owner=$2 AND ended_at IS NULL FOR SHARE", &[&session, &owner]).await?.is_empty() {
        return Err(Error::Protocol("agent session unavailable".into()));
    }
    Ok(())
}

async fn event(tx: &Transaction<'_>, session: i64, kind: &str) -> Result<(), Error> {
    tx.query("INSERT INTO agent_events(session_id, kind) VALUES ($1,$2)", &[&session, &kind]).await?;
    Ok(())
}

/// Save a draft as the caller's. A revision names a draft the caller can see, and takes from it
/// what the writer can't drop: the mark that its text came from mail, and the kept script it
/// changes with the revision that script was at.
pub async fn write(db: &PGlite, session: i64, credential: &str, draft: &NewDraft<'_>) -> Result<i64, Error> {
    check(draft)?;
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner).await?;
    let (base_script, base_revision, from_mail): (Option<String>, Option<String>, bool) = match draft.base_draft {
        Some(base) => {
            let sql = format!("SELECT d.from_mail,d.base_script,d.base_revision FROM agent_script_drafts d WHERE d.id=$2 AND {VISIBLE}");
            let rows = tx.query(&sql, &[&session, &base]).await?;
            let row = rows.first().ok_or_else(unavailable)?;
            // Text from a message stays marked so through every revision of it.
            (row.get(1)?, row.get(2)?, draft.from_mail || row.get::<bool>(0)?)
        }
        None => (draft.base_script.map(str::to_owned), draft.base_revision.map(str::to_owned), draft.from_mail),
    };
    let rows = tx
        .query(
            "INSERT INTO agent_script_drafts(author,name,about,params,source,base_script,base_revision,base_draft,from_mail)
             VALUES ($1,$2,$3,$4::text::jsonb,$5,$6,$7,$8,$9) RETURNING id",
            &[
                &session,
                &draft.name,
                &draft.about.trim(),
                &draft.params,
                &draft.source.trim(),
                &base_script,
                &base_revision,
                &draft.base_draft,
                &from_mail,
            ],
        )
        .await?;
    let id = rows.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    event(&tx, session, "script.drafted").await?;
    tx.commit().await?;
    Ok(id)
}

/// Let another session, or every active member of a group the author is in, read and review a
/// draft. Only its author shares it.
pub async fn share(db: &PGlite, session: i64, credential: &str, draft: i64, with: Target) -> Result<(), Error> {
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner).await?;
    if tx.query("SELECT id FROM agent_script_drafts WHERE id=$1 AND author=$2 FOR UPDATE", &[&draft, &session]).await?.is_empty() {
        return Err(unavailable());
    }
    let (member, conversation) = match with {
        Target::Session(other) => {
            let found = tx.query("SELECT 1 FROM agent_sessions WHERE id=$1", &[&other]).await?;
            if other == session || found.is_empty() {
                return Err(Error::Protocol("expected another session".into()));
            }
            (Some(other), None)
        }
        Target::Conversation(group) => {
            let member =
                tx.query("SELECT 1 FROM agent_conversation_members WHERE conversation=$1 AND session_id=$2 AND active", &[&group, &session]).await?;
            if member.is_empty() {
                return Err(Error::Protocol("conversation unavailable".into()));
            }
            (None, Some(group))
        }
    };
    let count = tx.query("SELECT count(*) FROM agent_script_shares WHERE draft=$1", &[&draft]).await?;
    if count.first().ok_or_else(unavailable)?.get::<i64>(0)? >= SHARES_MOST {
        return Err(Error::Protocol("a draft is shared with at most 32 sessions and groups".into()));
    }
    tx.query(
        "INSERT INTO agent_script_shares(draft,session_id,conversation) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING",
        &[&draft, &member, &conversation],
    )
    .await?;
    tx.commit().await
}

/// The drafts the caller can see, newest first.
pub async fn list(db: &PGlite, session: i64, credential: &str, before: Option<i64>, limit: u8) -> Result<Vec<Summary>, Error> {
    if !(1..=50).contains(&limit) {
        return Err(invalid("limit"));
    }
    super::external::authorized_owner(db, session, credential).await?;
    let sql = format!(
        "SELECT d.id,d.name,d.author,d.state,d.from_mail FROM agent_script_drafts d
         WHERE ($2::bigint IS NULL OR d.id<$2) AND {VISIBLE} ORDER BY d.id DESC LIMIT $3"
    );
    let rows = crate::query(db, &sql, &[&session, &before, &i64::from(limit)]).await?;
    rows.iter().map(|r| Ok(Summary { id: r.get(0)?, name: r.get(1)?, author: r.get(2)?, state: r.get(3)?, from_mail: r.get(4)? })).collect()
}

/// One draft the caller can see, with its reviews.
pub async fn read(db: &PGlite, session: i64, credential: &str, draft: i64) -> Result<Draft, Error> {
    super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    let sql = format!("SELECT d.id FROM agent_script_drafts d WHERE d.id=$2 AND {VISIBLE}");
    if tx.query(&sql, &[&session, &draft]).await?.is_empty() {
        return Err(unavailable());
    }
    let found = fetch(&tx, draft).await?;
    tx.commit().await?;
    Ok(found)
}

async fn fetch(tx: &Transaction<'_>, draft: i64) -> Result<Draft, Error> {
    let rows = tx
        .query(
            "SELECT d.id,d.author,s.agent_name,s.run_name,d.name,d.about,d.params::text,d.source,d.base_script,d.base_draft,d.state,d.from_mail,
                    d.base_revision
             FROM agent_script_drafts d JOIN agent_sessions s ON s.id=d.author WHERE d.id=$1",
            &[&draft],
        )
        .await?;
    let r = rows.first().ok_or_else(unavailable)?;
    let reviews = tx
        .query(
            "SELECT r.id,r.reviewer,s.agent_name,s.run_name,r.verdict,r.notes FROM agent_script_reviews r
             JOIN agent_sessions s ON s.id=r.reviewer WHERE r.draft=$1 ORDER BY r.id LIMIT $2",
            &[&draft, &REVIEWS_READ],
        )
        .await?
        .iter()
        .map(|v| {
            Ok(Review {
                id: v.get(0)?,
                reviewer: Person { session: v.get(1)?, agent: v.get(2)?, run: v.get(3)? },
                verdict: v.get(4)?,
                notes: v.get(5)?,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    Ok(Draft {
        id: r.get(0)?,
        author: Person { session: r.get(1)?, agent: r.get(2)?, run: r.get(3)? },
        name: r.get(4)?,
        about: r.get(5)?,
        params: r.get(6)?,
        source: r.get(7)?,
        base_script: r.get(8)?,
        base_draft: r.get(9)?,
        state: r.get(10)?,
        from_mail: r.get(11)?,
        base_revision: r.get(12)?,
        reviews,
    })
}

/// Review a draft shared with the caller: a verdict and notes, under the caller's name. Nobody
/// reviews their own draft, nor one already put to the person. A second review by the same
/// session replaces its first.
pub async fn review(db: &PGlite, session: i64, credential: &str, draft: i64, verdict: &str, notes: &str) -> Result<i64, Error> {
    if !VERDICTS.contains(&verdict) || notes.len() > NOTES_MOST {
        return Err(Error::Protocol("a review is keep, change or reject, with notes of at most 8192 bytes".into()));
    }
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner).await?;
    let sql = format!("SELECT d.author,d.state FROM agent_script_drafts d WHERE d.id=$2 AND {VISIBLE} FOR UPDATE OF d");
    let rows = tx.query(&sql, &[&session, &draft]).await?;
    let row = rows.first().ok_or_else(unavailable)?;
    if row.get::<i64>(0)? == session {
        return Err(Error::Protocol("a session can't review its own draft".into()));
    }
    if !matches!(row.get::<String>(1)?.as_str(), "draft" | "reviewed") {
        return Err(Error::Protocol("the draft is no longer open for review".into()));
    }
    let rows = tx
        .query(
            "INSERT INTO agent_script_reviews(draft,reviewer,verdict,notes) VALUES ($1,$2,$3,$4)
             ON CONFLICT (draft,reviewer) DO UPDATE SET verdict=EXCLUDED.verdict,notes=EXCLUDED.notes RETURNING id",
            &[&draft, &session, &verdict, &notes],
        )
        .await?;
    let id = rows.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    tx.query("UPDATE agent_script_drafts SET state='reviewed' WHERE id=$1 AND state='draft'", &[&draft]).await?;
    event(&tx, session, "script.reviewed").await?;
    tx.commit().await?;
    Ok(id)
}

/// Put the caller's own draft to the person, whole, for them to keep or reject in the window.
/// Proposing it again, while it waits, puts it to them again. One the person never answers is
/// put back by the window ([`local_settle`] with no answer).
pub async fn propose(db: &PGlite, session: i64, credential: &str, draft: i64) -> Result<Draft, Error> {
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner).await?;
    let rows = tx
        .query(
            "UPDATE agent_script_drafts SET state='proposed' WHERE id=$1 AND author=$2 AND state IN ('draft','reviewed','proposed') RETURNING id",
            &[&draft, &session],
        )
        .await?;
    if rows.is_empty() {
        return Err(unavailable());
    }
    event(&tx, session, "script.proposed").await?;
    let found = fetch(&tx, draft).await?;
    tx.commit().await?;
    Ok(found)
}

/// The person's answer to a proposed draft, from the window alone: kept (`Some(true)`) or
/// rejected (`Some(false)`). With none (`None`: the ask was withdrawn, expired, refused or failed),
/// the draft is open again, reviewed when it has reviews, so other sessions can review it and its
/// author propose it again. A draft that isn't waiting for them is left as it is.
pub async fn local_settle(db: &PGlite, draft: i64, kept: Option<bool>) -> Result<(), Error> {
    let state = match kept {
        Some(true) => "kept",
        Some(false) => "rejected",
        None => "open",
    };
    let rows = crate::query(
        db,
        "UPDATE agent_script_drafts d SET state=CASE WHEN $2<>'open' THEN $2
             WHEN EXISTS (SELECT 1 FROM agent_script_reviews r WHERE r.draft=d.id) THEN 'reviewed' ELSE 'draft' END
         WHERE d.id=$1 AND d.state='proposed' RETURNING d.id",
        &[&draft, &state],
    )
    .await?;
    if rows.is_empty() {
        return Err(unavailable());
    }
    Ok(())
}
