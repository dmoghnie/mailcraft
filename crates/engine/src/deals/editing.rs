//! A deal made, changed or closed by hand (`hub.save`, the form in Tasks › Deals): the same
//! changes MailCraft's AI and agents make, on their way to the store in the same batches. A change
//! to a deal there is can be undone (its fields put back, its links as they were); a deal made
//! can't, as no deal is deleted: one is closed as won or lost.

use mailcraft_model::{FolderRole, MessageKey};
use serde_json::{Value, json};

use crate::hub::{Contact, Deal, HubWrite, LINKS_MOST, Link, LinkKind, Stage};
use crate::session::Undo;
use crate::{CmdError, CmdResult, Session, p};

/// The newest messages of each Inbox and Sent Items a form offers to link to.
const OFFERED_EACH: usize = 200;

/// A text param: `None` not given, `Some("")` given as null or empty (none), trimmed.
fn text<'a>(v: &'a Value, k: &str) -> Result<Option<&'a str>, CmdError> {
    match v.get(k) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some("")),
        Some(Value::String(s)) => Ok(Some(s.trim())),
        Some(_) => Err(CmdError::Params(format!("`{k}` is a string"))),
    }
}

/// An amount as typed, as the store keeps it: spaces taken out, and commas when they only group
/// thousands before a decimal point (`4,800.50`). Any other comma is refused, not taken out: in
/// a language that writes decimals after a comma (`4800,50`, `1.234,56`, `4,8`) the amount would
/// be kept many times over.
fn amount_typed(value: &str) -> Result<String, CmdError> {
    let bare = value.replace(' ', "");
    if !bare.contains(',') {
        return Ok(bare);
    }
    let grouped = bare.split_once('.').filter(|(whole, _)| {
        let mut groups = whole.split(',');
        let first = groups.next().unwrap_or_default();
        let digits = |g: &str| g.bytes().all(|b| b.is_ascii_digit());
        (1..=3).contains(&first.len()) && digits(first) && groups.all(|g| g.len() == 3 && digits(g))
    });
    match grouped {
        Some((whole, part)) => Ok(format!("{}.{part}", whole.replace(',', ""))),
        None => Err(CmdError::Params("write the amount with a point before its decimals, such as 4800.50".into())),
    }
}

/// A link as `hub.save`'s `links` name it.
fn link_param(v: &Value) -> Result<Link, CmdError> {
    let bad = || CmdError::Params("each of `links` is {\"kind\": \"task\" | \"message\", \"account\": string, \"item\": string}".into());
    let kind = match p::str(v, "kind") {
        Some("task") => LinkKind::Task,
        Some("message") => LinkKind::Message,
        _ => return Err(bad()),
    };
    let (account, item) = (p::str(v, "account").ok_or_else(bad)?, p::str(v, "item").ok_or_else(bad)?);
    Ok(Link { kind, account: account.to_string(), item: item.to_string(), message_id: None })
}

impl Session {
    /// `hub.save`: deal `deal` changed as `v` says (what's given changes, the rest stays), or a
    /// new one made; its links made those `links` names, when given.
    pub(crate) fn save_deal(&mut self, v: &Value) -> CmdResult {
        if !self.hub.available() {
            return Err(CmdError::Disabled("there are no deals here: the business hub is MailCraft's on a computer".into()));
        }
        if !self.hub.loaded() {
            return Err(CmdError::Disabled("the deals are still being read".into()));
        }
        let was = match p::str(v, "deal") {
            Some(uid) => {
                Some(self.hub.deal(uid).cloned().ok_or_else(|| CmdError::Params(format!("no deal `{}`", uid.chars().take(80).collect::<String>())))?)
            }
            None => None,
        };
        let base = match &was {
            Some(d) => d.clone(),
            None => {
                p::req_str(v, "title")?;
                Deal { uid: format!("deal-{:016x}", self.random()), ..Deal::default() }
            }
        };
        let deal = self.deal_fields(v, base)?;
        let links = match v.get("links") {
            None => None,
            // A message named by a key it had before it moved (the form was opened then) is
            // named by its key now.
            Some(Value::Array(list)) if list.len() <= LINKS_MOST => Some(
                list.iter()
                    .map(|l| link_param(l).map(|l| if l.kind == LinkKind::Message { Link { item: self.hub.followed(&l.item), ..l } } else { l }))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            Some(_) => return Err(CmdError::Params(format!("`links` is a list of at most {LINKS_MOST}"))),
        };
        let had = was.as_ref().map(|d| d.links.clone()).unwrap_or_default();
        let bare = |d: &Deal| Deal { links: Vec::new(), by: None, ..d.clone() };
        let fields_changed = was.as_ref().is_none_or(|w| bare(w) != bare(&deal));
        let (mut writes, mut back) = (Vec::new(), Vec::new());
        if fields_changed {
            writes.push(HubWrite::Save { deal: bare(&deal) });
            if let Some(w) = &was {
                back.push(HubWrite::Save { deal: bare(w) });
            }
        }
        if let Some(links) = links {
            for gone in had.iter().filter(|l| !links.iter().any(|x| x.same(l))) {
                writes.push(HubWrite::Unlink { deal: deal.uid.clone(), link: gone.clone() });
                back.push(HubWrite::Link { deal: deal.uid.clone(), link: gone.clone() });
            }
            for new in links.iter().filter(|l| !had.iter().any(|x| x.same(l))) {
                let link = self.link_checked(new)?;
                if writes.iter().any(|w| matches!(w, HubWrite::Link { link: l, .. } if l.same(&link))) {
                    continue;
                }
                back.push(HubWrite::Unlink { deal: deal.uid.clone(), link: link.clone() });
                writes.push(HubWrite::Link { deal: deal.uid.clone(), link });
            }
        }
        let changed = !writes.is_empty();
        self.hub.write_all(writes).map_err(CmdError::Params)?;
        let undo = was.is_some() && !back.is_empty();
        if undo {
            back.reverse();
            self.remember(Undo::Deal { writes: back, restores: self.hub.restores() });
        }
        let closed = was.as_ref().is_some_and(|w| w.stage.open()) && !deal.stage.open();
        Ok(json!({"deal": deal.uid, "made": was.is_none(), "changed": changed, "undo": undo, "closed": closed, "stage": deal.stage.code()}))
    }

    /// `base` with the fields `v` gives, checked as the store checks them.
    fn deal_fields(&self, v: &Value, base: Deal) -> Result<Deal, CmdError> {
        let mut d = base;
        if let Some(t) = text(v, "title")? {
            d.title = t.to_string();
        }
        if let Some(o) = text(v, "organisation")? {
            d.organisation = o.to_string();
        }
        if let Some(s) = text(v, "stage")? {
            d.stage = Stage::from_code(s).ok_or_else(|| CmdError::Params("`stage` is lead, proposal, won or lost".into()))?;
        }
        match v.get("contact") {
            None => {}
            Some(Value::Null) => d.contact = None,
            Some(c) => {
                let (account, uid) = (p::req_str(c, "account")?, p::req_str(c, "uid")?);
                let contact = Contact { account: account.to_string(), uid: uid.to_string() };
                // One no longer in the contacts is kept as it was, not given anew.
                if d.contact.as_ref() != Some(&contact) && self.find_person_in(Some(account), uid).is_none() {
                    return Err(CmdError::Params("that person isn't in your contacts".into()));
                }
                d.contact = Some(contact);
            }
        }
        match (text(v, "value")?, text(v, "currency")?) {
            (Some(""), _) => (d.value, d.currency) = (None, None),
            (Some(value), currency) => {
                let currency = currency.filter(|c| !c.is_empty()).map(str::to_ascii_uppercase).or(d.currency.clone());
                let currency = currency.ok_or_else(|| CmdError::Params("a value comes with its currency's code (EUR, USD)".into()))?;
                (d.value, d.currency) = (Some(amount_typed(value)?), Some(currency));
            }
            (None, Some(c)) if !c.is_empty() && d.value.is_some() => d.currency = Some(c.to_ascii_uppercase()),
            (None, Some("")) => {}
            (None, Some(_)) => return Err(CmdError::Params("a currency comes with a value".into())),
            (None, None) => {}
        }
        match text(v, "nextStep")? {
            Some("") => d.next_step = None,
            Some(day) => d.next_step = Some(day.to_string()),
            None => {}
        }
        crate::hub::check(&d).map_err(CmdError::Params)?;
        Ok(d)
    }

    /// `link` as it's kept: a task that's in the tasks, or a message that's where its key says,
    /// with its Message-ID, so the link follows it when it moves.
    fn link_checked(&mut self, link: &Link) -> Result<Link, CmdError> {
        match link.kind {
            LinkKind::Task => {
                let task = self.find_task_in(Some(&link.account), &link.item);
                task.map(|t| Link::task(&t.account, &t.task.uid)).ok_or_else(|| CmdError::Params("that task isn't in the tasks".into()))
            }
            LinkKind::Message => {
                let key = MessageKey::from_id(&link.item)
                    .filter(|k| k.account == link.account)
                    .ok_or_else(|| CmdError::Params("a message is named by its key".into()))?;
                let m = self.shared_of(&key).ok_or_else(|| CmdError::Params("that message isn't there (any more)".into()))?;
                Ok(Link::message(&key, &m.message_id))
            }
        }
    }

    /// The messages a deal's form offers to link to: the newest of each account's Inbox and Sent
    /// Items, newest first.
    pub fn deal_messages_offered(&mut self) -> Vec<mailcraft_model::SharedSummary> {
        let folders: Vec<(String, String)> = self
            .accounts
            .iter()
            .flat_map(|a| {
                let id = a.config.id.clone();
                a.folders
                    .iter()
                    .filter(|f| f.selectable && f.mailbox.is_none() && matches!(f.role, FolderRole::Inbox | FolderRole::Sent))
                    .map(move |f| (id.clone(), f.path.clone()))
            })
            .collect();
        let mut out = Vec::new();
        for (account, folder) in folders {
            out.extend(self.folder_state(&account, &folder).messages.iter().filter(|m| !m.flags.deleted).take(OFFERED_EACH).cloned());
        }
        out.sort_by_key(|m| std::cmp::Reverse(m.date));
        out
    }
}
