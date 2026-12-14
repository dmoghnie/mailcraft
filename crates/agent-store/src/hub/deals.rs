//! The business hub's deals: the person's data, kept here beside what agents keep.
//!
//! A deal names a contact, tasks and conversations MailCraft already has by their keys, never a
//! copy of them: tasks stay in the accounts' own data, where they keep syncing. The window saves
//! the changes the person made or approved (`local_*`); an agent session reads the deals with its
//! credential, and saves one or links it only once the person allowed that change in the window.
//! A deal that names an account kept from agents is left out of what they read, whole.
use pglite::{Error, PGlite, Transaction};

/// The stages a deal moves through: the first two are open.
pub const STAGES: [&str; 4] = ["lead", "proposal", "won", "lost"];
/// The most deals kept, and links one deal has.
pub const DEALS_MOST: i64 = 2000;
pub const LINKS_MOST: i64 = 64;
/// The most writes the window sends at once.
pub const WRITES_MOST: usize = 256;

/// What a deal links to: one of MailCraft's tasks, or a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// `task` or `message`.
    pub kind: String,
    pub account: String,
    /// The task's uid, or the message's key.
    pub item: String,
    /// A message's Message-ID, once the window knows it: a move gives the message a new key, and
    /// the window finds it again by this.
    pub message_id: Option<String>,
}

/// A deal as it's written: every field as it should be (what's left out is none).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    pub title: String,
    pub organisation: String,
    /// A contact's account and uid.
    pub contact: Option<(String, String)>,
    pub stage: String,
    /// A decimal amount and its ISO 4217 currency, both or neither.
    pub value: Option<(String, String)>,
    /// The next step's day, `YYYY-MM-DD`.
    pub next_step: Option<String>,
}

/// A deal, with what it links to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deal {
    pub uid: String,
    pub fields: Fields,
    /// The agent session whose change it last took, if one's did.
    pub changed_by: Option<i64>,
    pub links: Vec<Link>,
}

/// A change the window saves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    Save {
        uid: String,
        fields: Fields,
    },
    Link {
        deal: String,
        link: Link,
    },
    /// A link taken off, by its kind and item.
    Unlink {
        deal: String,
        link: Link,
    },
    /// The deal's link to the message keyed `from` now to `to`, with its Message-ID: the message
    /// moved, or (the same key) its Message-ID was learnt.
    Follow {
        deal: String,
        from: String,
        to: String,
        message_id: String,
    },
}

fn invalid(what: &str) -> Error {
    Error::Protocol(format!("invalid deal: {what}"))
}

fn unavailable() -> Error {
    Error::Protocol("deal unavailable".into())
}

fn plain(text: &str, most: usize) -> bool {
    text.chars().count() <= most && !text.chars().any(char::is_control)
}

/// Whether `uid` names a deal as the store keeps them.
pub fn uid_ok(uid: &str) -> bool {
    (1..=128).contains(&uid.len()) && uid.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'@' | b'-'))
}

/// Whether `day` is a day written `YYYY-MM-DD` that the calendar has.
fn day_ok(day: &str) -> bool {
    let b = day.as_bytes();
    let digits = |r: std::ops::Range<usize>| b.get(r).is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    if b.len() != 10 || b.get(4) != Some(&b'-') || b.get(7) != Some(&b'-') || !digits(0..4) || !digits(5..7) || !digits(8..10) {
        return false;
    }
    let number = |r: std::ops::Range<usize>| day.get(r).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let (year, month, d) = (number(0..4), number(5..7), number(8..10));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days).contains(&d)
}

/// Whether `value` is an amount the store keeps: up to 15 digits, and up to 4 after a point.
fn amount_ok(value: &str) -> bool {
    let (whole, part) = value.split_once('.').unwrap_or((value, "1"));
    (1..=15).contains(&whole.len())
        && whole.bytes().all(|b| b.is_ascii_digit())
        && (1..=4).contains(&part.len())
        && part.bytes().all(|b| b.is_ascii_digit())
}

/// `fields` checked as the store's constraints check them, said in words before the database is.
pub fn check(fields: &Fields) -> Result<(), Error> {
    let title = fields.title.trim();
    if title.is_empty() || !plain(title, 200) {
        return Err(invalid("a title is 1 to 200 characters"));
    }
    if !plain(&fields.organisation, 200) {
        return Err(invalid("an organisation is at most 200 characters"));
    }
    if !STAGES.contains(&fields.stage.as_str()) {
        return Err(invalid("its stage is lead, proposal, won or lost"));
    }
    if let Some((account, uid)) = &fields.contact
        && (account.is_empty() || uid.is_empty() || !plain(account, 256) || !plain(uid, 1024))
    {
        return Err(invalid("a contact is named by its account and uid"));
    }
    if let Some((value, currency)) = &fields.value
        && (!amount_ok(value) || currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()))
    {
        return Err(invalid("a value is an amount, such as 1200.50, with a currency's three-letter code"));
    }
    if fields.next_step.as_deref().is_some_and(|day| !day_ok(day)) {
        return Err(invalid("the next step is a day, YYYY-MM-DD"));
    }
    Ok(())
}

/// Whether `id` is a Message-ID a link keeps: at most a message's longest line, in one word.
fn message_id_ok(id: &str) -> bool {
    !id.is_empty() && plain(id, 998) && !id.contains(char::is_whitespace)
}

/// `link` checked: a task or a message, of an account; a message's key starts with its account,
/// and a Message-ID is only a message's.
pub fn check_link(link: &Link) -> Result<(), Error> {
    let kind_ok = match link.kind.as_str() {
        "task" => link.message_id.is_none(),
        "message" => {
            link.item.strip_prefix(link.account.as_str()).is_some_and(|rest| rest.starts_with(':'))
                && link.message_id.as_deref().is_none_or(message_id_ok)
        }
        _ => false,
    };
    if !kind_ok || link.account.is_empty() || link.item.is_empty() || !plain(&link.account, 256) || !plain(&link.item, 2048) {
        return Err(invalid("a link is a task or a message, named by its account and key"));
    }
    Ok(())
}

/// The deals' table held for the transaction, so counts made in it stay true.
async fn hold(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.exec("LOCK TABLE agent_hub_deals IN SHARE ROW EXCLUSIVE MODE").await
}

/// Save `fields` as deal `uid`, made or changed, recorded as `by`'s change.
async fn save(tx: &Transaction<'_>, uid: &str, fields: &Fields, by: Option<i64>) -> Result<(), Error> {
    check(fields)?;
    if !uid_ok(uid) {
        return Err(invalid("its uid"));
    }
    let known = !tx.query("SELECT 1 FROM agent_hub_deals WHERE uid=$1", &[&uid]).await?.is_empty();
    if !known {
        let count = tx.query("SELECT count(*) FROM agent_hub_deals", &[]).await?;
        if count.first().ok_or_else(unavailable)?.get::<i64>(0)? >= DEALS_MOST {
            return Err(Error::Protocol("the hub keeps at most 2000 deals".into()));
        }
    }
    let (contact_account, contact_uid) = fields.contact.clone().unzip();
    let (value, currency) = fields.value.clone().unzip();
    tx.query(
        "INSERT INTO agent_hub_deals(uid,title,organisation,contact_account,contact_uid,stage,value,currency,next_step,changed_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9::text::date,$10)
         ON CONFLICT (uid) DO UPDATE SET title=EXCLUDED.title, organisation=EXCLUDED.organisation,
             contact_account=EXCLUDED.contact_account, contact_uid=EXCLUDED.contact_uid, stage=EXCLUDED.stage,
             value=EXCLUDED.value, currency=EXCLUDED.currency, next_step=EXCLUDED.next_step,
             changed_by=EXCLUDED.changed_by, updated_at=CURRENT_TIMESTAMP",
        &[
            &uid,
            &fields.title.trim(),
            &fields.organisation.trim(),
            &contact_account,
            &contact_uid,
            &fields.stage,
            &value,
            &currency,
            &fields.next_step,
            &by,
        ],
    )
    .await?;
    Ok(())
}

/// Link deal `uid` to `link`; whether it's new.
async fn link(tx: &Transaction<'_>, uid: &str, link: &Link, by: Option<i64>) -> Result<bool, Error> {
    check_link(link)?;
    let rows = tx.query("SELECT id FROM agent_hub_deals WHERE uid=$1 FOR UPDATE", &[&uid]).await?;
    let deal = rows.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    let count = tx.query("SELECT count(*) FROM agent_hub_links WHERE deal=$1", &[&deal]).await?;
    if count.first().ok_or_else(unavailable)?.get::<i64>(0)? >= LINKS_MOST {
        return Err(Error::Protocol("a deal links to at most 64 tasks and messages".into()));
    }
    let added = tx
        .query(
            "INSERT INTO agent_hub_links(deal,kind,account,item,message_id) VALUES ($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING RETURNING id",
            &[&deal, &link.kind, &link.account, &link.item, &link.message_id],
        )
        .await?;
    if !added.is_empty() {
        tx.query("UPDATE agent_hub_deals SET changed_by=$2, updated_at=CURRENT_TIMESTAMP WHERE id=$1", &[&deal, &by]).await?;
    }
    Ok(!added.is_empty())
}

/// The id of deal `uid`, held for the transaction.
async fn deal_id(tx: &Transaction<'_>, uid: &str) -> Result<i64, Error> {
    let rows = tx.query("SELECT id FROM agent_hub_deals WHERE uid=$1 FOR UPDATE", &[&uid]).await?;
    rows.first().ok_or_else(unavailable)?.get::<i64>(0)
}

/// Deal `uid`'s link to `l` taken off, by the person.
async fn unlink(tx: &Transaction<'_>, uid: &str, l: &Link) -> Result<(), Error> {
    let deal = deal_id(tx, uid).await?;
    let gone = tx.query("DELETE FROM agent_hub_links WHERE deal=$1 AND kind=$2 AND item=$3 RETURNING id", &[&deal, &l.kind, &l.item]).await?;
    if !gone.is_empty() {
        tx.query("UPDATE agent_hub_deals SET changed_by=NULL, updated_at=CURRENT_TIMESTAMP WHERE id=$1", &[&deal]).await?;
    }
    Ok(())
}

/// Deal `uid`'s link to the message keyed `from` made one to `to`, with `message_id`; merged
/// into a link to `to` the deal has already. A link it no longer has is left be. Where the
/// message is isn't a change to the deal: who last changed it stays.
async fn follow(tx: &Transaction<'_>, uid: &str, from: &str, to: &str, message_id: &str) -> Result<(), Error> {
    let deal = deal_id(tx, uid).await?;
    let rows = tx.query("SELECT account FROM agent_hub_links WHERE deal=$1 AND kind='message' AND item=$2", &[&deal, &from]).await?;
    let Some(row) = rows.first() else { return Ok(()) };
    let moved = Link { kind: "message".into(), account: row.get(0)?, item: to.to_owned(), message_id: Some(message_id.to_owned()) };
    check_link(&moved)?;
    let there = !tx.query("SELECT 1 FROM agent_hub_links WHERE deal=$1 AND kind='message' AND item=$2", &[&deal, &to]).await?.is_empty();
    if there && from != to {
        tx.query(
            "UPDATE agent_hub_links SET message_id=coalesce(message_id,$3) WHERE deal=$1 AND kind='message' AND item=$2",
            &[&deal, &to, &message_id],
        )
        .await?;
        tx.query("DELETE FROM agent_hub_links WHERE deal=$1 AND kind='message' AND item=$2", &[&deal, &from]).await?;
    } else {
        tx.query("UPDATE agent_hub_links SET item=$3, message_id=$4 WHERE deal=$1 AND kind='message' AND item=$2", &[&deal, &from, &to, &message_id])
            .await?;
    }
    Ok(())
}

/// The condition that deal `d` names no account in `$1` (those kept from agents): its contact's,
/// or what it links to.
macro_rules! names_none_hidden {
    () => {
        "NOT (coalesce(d.contact_account = ANY($1::text[]), false)
             OR EXISTS (SELECT 1 FROM agent_hub_links l WHERE l.deal=d.id AND l.account = ANY($1::text[])))"
    };
}

/// Every deal, oldest first, with its links; those naming a `hidden` account left out.
async fn all(tx: &Transaction<'_>, hidden: &[String]) -> Result<Vec<Deal>, Error> {
    let rows = tx
        .query(
            concat!(
                "SELECT d.id,d.uid,d.title,d.organisation,d.contact_account,d.contact_uid,d.stage,d.value,d.currency,
                    to_char(d.next_step,'YYYY-MM-DD'),d.changed_by FROM agent_hub_deals d WHERE ",
                names_none_hidden!(),
                " ORDER BY d.id LIMIT $2"
            ),
            &[&hidden, &DEALS_MOST],
        )
        .await?;
    let links = tx
        .query(
            "SELECT l.deal,l.kind,l.account,l.item,l.message_id FROM agent_hub_links l JOIN agent_hub_deals d ON d.id=l.deal ORDER BY l.deal,l.id",
            &[],
        )
        .await?;
    let mut deals = Vec::with_capacity(rows.len());
    for r in &rows {
        let id = r.get::<i64>(0)?;
        let contact = match (r.get::<Option<String>>(4)?, r.get::<Option<String>>(5)?) {
            (Some(account), Some(uid)) => Some((account, uid)),
            _ => None,
        };
        let value = match (r.get::<Option<String>>(7)?, r.get::<Option<String>>(8)?) {
            (Some(value), Some(currency)) => Some((value, currency)),
            _ => None,
        };
        let mut own = Vec::new();
        for l in &links {
            if l.get::<i64>(0)? == id {
                own.push(Link { kind: l.get(1)?, account: l.get(2)?, item: l.get(3)?, message_id: l.get(4)? });
            }
        }
        deals.push(Deal {
            uid: r.get(1)?,
            fields: Fields { title: r.get(2)?, organisation: r.get(3)?, contact, stage: r.get(6)?, value, next_step: r.get(9)? },
            changed_by: r.get(10)?,
            links: own,
        });
    }
    Ok(deals)
}

/// Save the window's writes, all or none, and read every deal back.
pub async fn local_apply(db: &PGlite, writes: &[Write]) -> Result<Vec<Deal>, Error> {
    if writes.len() > WRITES_MOST {
        return Err(invalid("too many changes at once"));
    }
    let tx = db.transaction().await?;
    hold(&tx).await?;
    for write in writes {
        match write {
            Write::Save { uid, fields } => save(&tx, uid, fields, None).await?,
            Write::Link { deal, link: l } => {
                link(&tx, deal, l, None).await?;
            }
            Write::Unlink { deal, link: l } => unlink(&tx, deal, l).await?,
            Write::Follow { deal, from, to, message_id } => follow(&tx, deal, from, to, message_id).await?,
        }
    }
    let deals = all(&tx, &[]).await?;
    tx.commit().await?;
    Ok(deals)
}

/// An agent session's read of the deals: those naming an account in `hidden` (kept from agents)
/// left out.
pub async fn read(db: &PGlite, session: i64, credential: &str, hidden: &[String]) -> Result<Vec<Deal>, Error> {
    super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    tx.exec("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY").await?;
    let deals = all(&tx, hidden).await?;
    tx.commit().await?;
    Ok(deals)
}

/// The caller's session held until the transaction ends, so a restore can't swap it meanwhile,
/// and the change noted as its event.
async fn as_session(tx: &Transaction<'_>, session: i64, owner: &str, kind: &str) -> Result<(), Error> {
    if tx.query("SELECT id FROM agent_sessions WHERE id=$1 AND owner=$2 AND ended_at IS NULL FOR SHARE", &[&session, &owner]).await?.is_empty() {
        return Err(Error::Protocol("agent session unavailable".into()));
    }
    tx.query("INSERT INTO agent_events(session_id, kind) VALUES ($1,$2)", &[&session, &kind]).await?;
    Ok(())
}

/// Deal `uid` is there and names no account in `hidden`: one agents read, so one they may change.
/// A deal they can't read is unavailable to them, as one that isn't there.
async fn seen(tx: &Transaction<'_>, uid: &str, hidden: &[String]) -> Result<(), Error> {
    let rows = tx.query(concat!("SELECT 1 FROM agent_hub_deals d WHERE d.uid=$2 AND ", names_none_hidden!()), &[&hidden, &uid]).await?;
    if rows.is_empty() { Err(unavailable()) } else { Ok(()) }
}

/// An agent's deal, saved once the person allowed it: deal `uid` changed (one there is, naming no
/// account in `hidden`, those kept from agents), or a new one (`None`). Its uid.
pub async fn agent_save(db: &PGlite, session: i64, credential: &str, uid: Option<&str>, fields: &Fields, hidden: &[String]) -> Result<String, Error> {
    check(fields)?;
    if fields.contact.as_ref().is_some_and(|(account, _)| hidden.contains(account)) {
        return Err(unavailable());
    }
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx).await?;
    as_session(&tx, session, &owner, "deal.saved").await?;
    let uid = match uid {
        Some(uid) => {
            seen(&tx, uid, hidden).await?;
            uid.to_owned()
        }
        None => {
            let rows = tx.query("SELECT 'deal-' || gen_random_uuid()::text", &[]).await?;
            rows.first().ok_or_else(unavailable)?.get::<String>(0)?
        }
    };
    save(&tx, &uid, fields, Some(session)).await?;
    tx.commit().await?;
    Ok(uid)
}

/// An agent's link of deal `uid` to `l`, made once the person allowed it; whether it's new. Neither
/// the deal nor the link names an account in `hidden`, those kept from agents. A Message-ID the
/// agent sent is dropped: the person was asked about the message's key alone, and the window
/// learns its Message-ID from the message itself (one an agent chose would have the link follow
/// another message when this one moves).
pub async fn agent_link(db: &PGlite, session: i64, credential: &str, uid: &str, l: &Link, hidden: &[String]) -> Result<bool, Error> {
    let l = &Link { message_id: None, ..l.clone() };
    check_link(l)?;
    if hidden.contains(&l.account) {
        return Err(unavailable());
    }
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx).await?;
    as_session(&tx, session, &owner, "deal.linked").await?;
    seen(&tx, uid, hidden).await?;
    let added = link(&tx, uid, l, Some(session)).await?;
    tx.commit().await?;
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_amounts_are_checked_as_the_store_checks_them() {
        assert!(day_ok("2026-02-28") && day_ok("2024-02-29") && !day_ok("2026-02-29") && !day_ok("2026-13-01") && !day_ok("26-01-01"));
        assert!(amount_ok("1200") && amount_ok("1200.5") && amount_ok("0.0001") && !amount_ok("1.") && !amount_ok("-1") && !amount_ok("1,200"));
        let fields = |stage: &str| Fields { title: "Rebrand".into(), stage: stage.into(), ..Fields::default() };
        assert!(check(&fields("lead")).is_ok() && check(&fields("maybe")).is_err());
        let message = |item: &str| Link { kind: "message".into(), account: "sample".into(), item: item.into(), message_id: None };
        assert!(check_link(&message("sample:1:2:INBOX")).is_ok());
        let known = |id: &str| Link { message_id: Some(id.into()), ..message("sample:1:2:INBOX") };
        assert!(check_link(&known("<a@studio.example>")).is_ok() && check_link(&known("a b")).is_err() && check_link(&known("")).is_err());
        let task = Link { kind: "task".into(), account: "sample".into(), item: "t".into(), message_id: Some("<a@studio.example>".into()) };
        assert!(check_link(&task).is_err(), "a Message-ID is a message's");
        assert!(check_link(&message("work:1:2:INBOX")).is_err(), "a message's key names its account");
    }
}
