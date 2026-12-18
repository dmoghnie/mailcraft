//! The business hub's deals to the assistant: found (`find_deals`), and made, changed or linked
//! to tasks and conversations only once the person approves each (`add_deal`, `change_deal`,
//! `link_deal`; `add_task` with a `deal` links the task it adds, a task as the window's). A deal
//! is the person's data, kept in the agents' store, and offered only where that store is. What
//! a deal names follows the per-account AI setting: one naming an account whose mail the chat's
//! model may not read is left out of what the model sees, whole, and can't be changed by it.

use mailcraft_model::{AiTool, MessageKey, dates};
use serde_json::json;

use super::super::tools::Outcome;
use super::*;
use crate::hub::{Contact, Deal, HubWrite, Link, LinkKind, Stage};

/// The tool that finds deals.
pub(in crate::session::ai::assistant) const FIND_DEALS: &str = "find_deals";
/// The tools that change them.
pub(in crate::session::ai::assistant) const DEAL_CHANGES: [&str; 3] = ["add_deal", "change_deal", "link_deal"];
/// The most a link names at once.
const LINK_MOST: usize = 20;
/// The most deals one answer lists.
const DEALS_LISTED: usize = 50;

/// The name a chat's tools give deal `uid`.
fn deal_name(uid: &str) -> String {
    super::super::links::name('d', &format!("deal:{uid}"))
}

/// The tools a chat has while the hub is there.
pub(in crate::session::ai::assistant) fn tools() -> Vec<AiTool> {
    let stage = json!({"type": "string", "enum": ["lead", "proposal", "won", "lost"]});
    let fields = json!({
        "title": {"type": "string", "description": "What the deal is"},
        "organisation": {"type": "string", "description": "The organisation it's with"},
        "contact": {"type": "string", "description": "The person it's with: their id, as find_people gave it"},
        "stage": stage,
        "value": {"type": "string", "description": "What it's worth: an amount, such as 12500.00"},
        "currency": {"type": "string", "description": "The value's currency: its three-letter code (EUR, USD)"},
        "next_step": {"type": "string", "description": "The day of its next step: YYYY-MM-DD (\"\" for none)"}
    });
    let mut add = fields.clone();
    add["conversation"] = json!({"type": "string", "description": "The id of a message of the conversation it came from"});
    let mut change = fields;
    change["deal"] = json!({"type": "string", "description": "The deal's id, as find_deals gave it"});
    let tool = |name: &str, description: &str, schema: Value| AiTool { name: name.into(), description: description.into(), schema };
    vec![
        tool(
            FIND_DEALS,
            "Find the person's deals in the business hub, by words of their title or organisation. Gives each one's id, stage, value, next step, the person it's with, and the tasks and conversations linked to it (their ids).",
            json!({"type": "object", "properties": {
                "query": {"type": "string"},
                "stage": {"type": "string", "enum": ["open", "lead", "proposal", "won", "lost", "all"], "description": "Which: open (leads and proposals, when not said), one stage, or all"}}}),
        ),
        tool(
            "add_deal",
            "Propose adding a deal to the person's business hub, from the conversation it came from. The person approves it or not; nothing is added until they do. To add a task for it, propose add_task with its deal's id once it's added.",
            json!({"type": "object", "properties": add, "required": ["title"]}),
        ),
        tool(
            "change_deal",
            "Propose changing a deal: what's given changes, the rest stays. Won or lost closes it.",
            json!({"type": "object", "properties": change, "required": ["deal"]}),
        ),
        tool(
            "link_deal",
            "Propose linking a deal to tasks (their ids, from find_tasks) and conversations (a message's id).",
            json!({"type": "object", "properties": {
                "deal": {"type": "string", "description": "The deal's id, as find_deals gave it"},
                "ids": {"type": "array", "items": {"type": "string"}, "maxItems": LINK_MOST, "description": "Tasks' and messages' ids"}}, "required": ["deal", "ids"]}),
        ),
    ]
}

/// `add_task`'s schema, with the deal a task may be for.
pub(in crate::session::ai::assistant) fn task_for_deal(schema: &mut Value) {
    if let Some(props) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        props.insert("deal".into(), json!({"type": "string", "description": "The deal it's for: its id, as find_deals gave it"}));
    }
}

/// `day`, `YYYY-MM-DD`, as the window writes days.
fn day_said(day: &str, clock: &dates::Clock) -> String {
    crate::hub::day_of(day).map_or_else(|| day.to_string(), |n| dates::day_text(n, clock))
}

impl Session {
    /// Whether the chat's model may see `deal`: every account it names is one whose mail may go
    /// to it.
    fn deal_seen_by(&self, deal: &Deal, profile: &AiProfile) -> bool {
        deal.accounts().all(|a| self.prefs.ai.allows(profile, Some(a)))
    }

    /// The deal `input`'s `deal` names, one the chat's model may see.
    fn deal_of(&self, chat: &Chat, input: &Value) -> Result<Deal, String> {
        if !self.hub.available() {
            return Err("there are no deals here: the business hub is MailCraft's on a computer".into());
        }
        let id = text(input, "deal").ok_or("`deal` is required: its id, as find_deals gave it")?;
        let id = id.strip_prefix(super::super::links::LINK).unwrap_or(id);
        let profile = self.assistant_profile(chat).map_err(|e| said(&e))?;
        self.hub
            .deals()
            .iter()
            .find(|d| (deal_name(&d.uid) == id || d.uid == id) && self.deal_seen_by(d, &profile))
            .cloned()
            .ok_or_else(|| format!("`{}` isn't a deal's id find_deals gave", id.chars().take(80).collect::<String>()))
    }

    /// `find_deals`: the deals by words of their title or organisation, in the order made.
    pub(in crate::session::ai::assistant) fn tool_find_deals(&mut self, chat: &mut Chat, profile: &AiProfile, input: &Value) -> Outcome {
        if !self.hub.available() {
            return Outcome::failed(Phrase::plain(FIND_DEALS), "there are no deals here: the business hub is MailCraft's on a computer".into());
        }
        let query = text(input, "query").unwrap_or_default().to_lowercase();
        let stage = text(input, "stage").unwrap_or("open");
        let what = if query.is_empty() {
            phrase!("List the deals")
        } else {
            phrase!("Find deals “{query}”", query = query.chars().take(80).collect::<String>())
        };
        let all: Vec<Deal> = self.hub.deals().to_vec();
        let wanted = |d: &Deal| match stage {
            "all" => true,
            "open" => d.stage.open(),
            s => d.stage.code() == s,
        };
        let matching: Vec<&Deal> = all
            .iter()
            .filter(|d| wanted(d) && (query.is_empty() || format!("{} {}", d.title, d.organisation).to_lowercase().contains(&query)))
            .collect();
        let (seen, unseen): (Vec<&Deal>, Vec<&Deal>) = matching.into_iter().partition(|d| self.deal_seen_by(d, profile));
        let hidden = unseen.len();
        let (mut out, mut data, mut found, mut messages) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for d in seen.into_iter().take(DEALS_LISTED) {
            let (row, item) = self.deal_row(chat, d, &mut found, &mut messages);
            out.push(row);
            data.push(item);
        }
        out.push(match (data.len(), hidden) {
            (0, 0) => "No deals found.".to_string(),
            (n, 0) => format!("{n} found."),
            (n, h) => format!("{n} found; {h} more name an account whose mail may not go to this model, so they're left out."),
        });
        Outcome::Ran { what, messages, found, result: out.join("\n"), data: json!({"deals": data}) }
    }

    /// Deal `d` as `find_deals` gives it: a line for the model, and its data; what it links to
    /// put in `found` and `messages`, so the chat may name them.
    fn deal_row(&mut self, chat: &mut Chat, d: &Deal, found: &mut Vec<Found>, messages: &mut Vec<String>) -> (String, Value) {
        let mut row = format!("[{}] {}", deal_name(&d.uid), d.title);
        if !d.organisation.is_empty() {
            row.push_str(&format!(" | {}", d.organisation));
        }
        row.push_str(&format!(" | {}", d.stage.code()));
        if let (Some(v), Some(c)) = (&d.value, &d.currency) {
            row.push_str(&format!(" | {v} {c}"));
        }
        if let Some(day) = &d.next_step {
            row.push_str(&format!(" | Next step: {}", day_said(day, &self.clock)));
        }
        let mut item = json!({"id": deal_name(&d.uid), "title": d.title, "organisation": d.organisation, "stage": d.stage.code(),
            "value": d.value, "currency": d.currency, "nextStep": d.next_step});
        if let Some(c) = &d.contact {
            chat.holds(&c.account);
            let person = Found::Person { account: c.account.clone(), uid: c.uid.clone() };
            let name =
                self.find_person_in(Some(&c.account), &c.uid).map(|p| p.card.display()).unwrap_or_else(|| "someone no longer in the contacts".into());
            row.push_str(&format!(" | With: {name} [{}]", person.name()));
            item["contact"] = json!({"id": person.name(), "name": name});
            found.push(person);
        }
        let mut tasks = Vec::new();
        for l in d.linked(LinkKind::Task) {
            chat.holds(&l.account);
            let task = Found::Task { account: l.account.clone(), uid: l.item.clone() };
            let title = self.find_task_in(Some(&l.account), &l.item).map(|t| (t.task.title.trim().to_string(), t.task.is_done()));
            tasks.push(match &title {
                Some((title, done)) => format!("“{}”{} [{}]", quoted(title), if *done { " (done)" } else { "" }, task.name()),
                None => format!("a task no longer there [{}]", task.name()),
            });
            found.push(task);
        }
        let mut talks = Vec::new();
        for l in d.linked(LinkKind::Message) {
            let Some(key) = MessageKey::from_id(&l.item) else { continue };
            chat.holds(&l.account);
            let name = super::super::links::message_name(&l.item);
            talks.push(match self.shared_of(&key) {
                Some(m) => format!("“{}” [{name}]", quoted(&m.subject)),
                None if self.hub.gone(&l.item) => format!("a message no longer in its account [{name}]"),
                None => format!("a message not found where it was yet [{name}]"),
            });
            messages.push(l.item.clone());
        }
        if !tasks.is_empty() {
            row.push_str(&format!(" | Tasks: {}", tasks.join("; ")));
        }
        if !talks.is_empty() {
            row.push_str(&format!(" | Conversations: {}", talks.join("; ")));
        }
        item["tasks"] = json!(tasks);
        item["conversations"] = json!(talks);
        (row, item)
    }

    /// `base` with what `input` says of a deal, checked.
    fn deal_from(&self, chat: &Chat, input: &Value, base: Deal) -> Result<Deal, String> {
        let given = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim);
        let mut d = base;
        if let Some(t) = given("title") {
            d.title = t.to_string();
        }
        if let Some(o) = given("organisation") {
            d.organisation = o.to_string();
        }
        if let Some(s) = given("stage") {
            d.stage = Stage::from_code(s).ok_or("`stage` is lead, proposal, won or lost")?;
        }
        match given("contact") {
            Some("") => d.contact = None,
            Some(id) => {
                let found = self.found_named(chat, id)?;
                let Found::Person { account, uid } = found else { return Err(format!("{id} isn't a person: find_people gives people's ids")) };
                d.contact = Some(Contact { account, uid });
            }
            None => {}
        }
        match (given("value"), given("currency")) {
            (Some(""), _) => (d.value, d.currency) = (None, None),
            (Some(v), c) => {
                let c = c.map(str::to_ascii_uppercase).or(d.currency.clone()).ok_or("a value comes with its currency's code (EUR, USD)")?;
                (d.value, d.currency) = (Some(v.replace([',', ' '], "")), Some(c));
            }
            (None, Some(c)) if d.value.is_some() => d.currency = Some(c.to_ascii_uppercase()),
            (None, Some(_)) => return Err("a currency comes with a value".into()),
            (None, None) => {}
        }
        match given("next_step") {
            Some("") => d.next_step = None,
            Some(day) => d.next_step = Some(day.get(..10).unwrap_or(day).to_string()),
            None => {}
        }
        crate::hub::check(&d)?;
        Ok(d)
    }

    /// How a card says what `d` has that `was` hadn't: after a colon, or none.
    fn deal_said(&self, was: &Deal, d: &Deal) -> String {
        let mut how = Vec::new();
        if d.organisation != was.organisation && !d.organisation.is_empty() {
            how.push(format!("with {}", quoted(&d.organisation)));
        }
        if d.stage != was.stage || was.uid.is_empty() {
            how.push(d.stage.code().to_string());
        }
        if (&d.value, &d.currency) != (&was.value, &was.currency) {
            how.push(match (&d.value, &d.currency) {
                (Some(v), Some(c)) => format!("{v} {c}"),
                _ => "no value".into(),
            });
        }
        if d.next_step != was.next_step {
            how.push(match &d.next_step {
                Some(day) => format!("next step {}", day_said(day, &self.clock)),
                None => "no next step".into(),
            });
        }
        if d.contact != was.contact {
            how.push(match d.contact.as_ref().and_then(|c| self.find_person_in(Some(&c.account), &c.uid)) {
                Some(p) => format!("the person {}", quoted(&p.card.display())),
                None => "no one".into(),
            });
        }
        if how.is_empty() { String::new() } else { format!(": {}", how.join("; ")) }
    }

    /// The message `id` names, of an account the chat's model may read, still there: a link to
    /// it (with its Message-ID, which it's found by once it moves), and its subject.
    fn deal_message(&mut self, chat: &Chat, id: &str) -> Result<(Link, String), String> {
        let key =
            chat.message_named(id).ok_or_else(|| format!("`{}` isn't a message's id the tools gave", id.chars().take(80).collect::<String>()))?;
        self.readable_by(chat, &key.account)?;
        let m = self.shared_of(&key).ok_or_else(|| format!("there's no message {id} (any more)"))?;
        Ok((Link::message(&key, &m.message_id), m.subject.clone()))
    }

    /// The deal `add_deal` asks for with `input`, checked, and its card's line.
    pub(in crate::session::ai::assistant) fn deal_to_add(&mut self, chat: &Chat, input: &Value) -> Result<(String, PimChange), String> {
        if !self.hub.available() {
            return Err("there are no deals here: the business hub is MailCraft's on a computer".into());
        }
        text(input, "title").ok_or("`title` is required")?;
        let n = self.fresh_id();
        let uid = format!("deal-{:016x}-{n}", self.seed);
        let deal = self.deal_from(chat, input, Deal { uid: uid.clone(), ..Deal::default() })?;
        let mut what = format!("Add the deal “{}”{}", quoted(&deal.title), self.deal_said(&Deal::default(), &deal));
        let mut writes = vec![HubWrite::Save { deal }];
        if let Some(id) = text(input, "conversation") {
            let (link, subject) = self.deal_message(chat, id)?;
            what.push_str(&format!("; from “{}”", quoted(&subject)));
            writes.push(HubWrite::Link { deal: uid.clone(), link });
        }
        let done = format!("Done: added to the deals, as {}.", deal_name(&uid));
        Ok((what, PimChange::Hub { writes, done }))
    }

    /// The change `change_deal` asks for with `input`, checked, and its card's line.
    pub(in crate::session::ai::assistant) fn deal_to_change(&self, chat: &Chat, input: &Value) -> Result<(String, PimChange), String> {
        let was = self.deal_of(chat, input)?;
        let deal = self.deal_from(chat, input, was.clone())?;
        let bare = |d: &Deal| Deal { links: Vec::new(), by: None, ..d.clone() };
        if bare(&deal) == bare(&was) {
            return Err("that's how it is already: nothing would change".into());
        }
        let mut how = self.deal_said(&was, &deal);
        if deal.title != was.title {
            how = format!(": its title to “{}”{}", quoted(&deal.title), how.replacen(':', ";", 1));
        }
        Ok((
            format!("Change the deal “{}”{how}", quoted(&was.title)),
            PimChange::Hub { writes: vec![HubWrite::Save { deal }], done: "Done: changed.".into() },
        ))
    }

    /// The links `link_deal` asks for with `input`, checked, and its card's line.
    pub(in crate::session::ai::assistant) fn deal_to_link(&mut self, chat: &Chat, input: &Value) -> Result<(String, PimChange), String> {
        let deal = self.deal_of(chat, input)?;
        let ids = input.get("ids").and_then(Value::as_array).ok_or("`ids` (tasks' and messages' ids) is required")?;
        if ids.is_empty() || ids.len() > LINK_MOST {
            return Err(format!("name between 1 and {LINK_MOST}"));
        }
        let (mut writes, mut named) = (Vec::new(), Vec::new());
        for id in ids {
            let id = id.as_str().ok_or("each id is a string")?;
            let (link, said) = match chat.found_named(id) {
                Some(Found::Task { account, uid }) => {
                    let (account, uid) = (account.clone(), uid.clone());
                    self.readable_by(chat, &account)?;
                    let task = self.find_task_in(Some(&account), &uid).ok_or("that task isn't in the tasks any more")?;
                    (Link::task(&account, &uid), format!("the task “{}”", quoted(&task.task.title)))
                }
                Some(other) => return Err(format!("{id} is {}: a deal links to tasks and messages", a(other.kind()))),
                None => {
                    let (link, subject) = self.deal_message(chat, id)?;
                    (link, format!("“{}”", quoted(&subject)))
                }
            };
            if deal.links.iter().any(|l| l.same(&link)) || writes.iter().any(|w| matches!(w, HubWrite::Link { link: l, .. } if l.same(&link))) {
                continue;
            }
            named.push(said);
            writes.push(HubWrite::Link { deal: deal.uid.clone(), link });
        }
        if writes.is_empty() {
            return Err("the deal links to those already: nothing would change".into());
        }
        let more = named.len().saturating_sub(NAMED_MOST);
        named.truncate(NAMED_MOST);
        let more = if more > 0 { format!("; and {more} more") } else { String::new() };
        Ok((
            format!("Link the deal “{}” to {}{more}", quoted(&deal.title), named.join("; ")),
            PimChange::Hub { writes, done: "Done: linked.".into() },
        ))
    }

    /// The deal a task `add_task` adds is for, if `input` names one: its uid and title.
    pub(in crate::session::ai::assistant) fn task_deal(&self, chat: &Chat, input: &Value) -> Result<Option<(String, String)>, String> {
        if text(input, "deal").is_none() {
            return Ok(None);
        }
        self.deal_of(chat, input).map(|d| Some((d.uid, d.title)))
    }

    /// Changes to the deals, approved: made in the window's copy, and on their way to the store.
    pub(in crate::session::ai::assistant) fn apply_hub(&mut self, writes: Vec<HubWrite>, done: String) -> Result<(String, Vec<Found>), String> {
        for write in writes {
            self.hub.write(write)?;
        }
        Ok((done, Vec::new()))
    }

    /// Task `uid` of `account`, just added, linked to deal `deal`: said after what was done.
    pub(in crate::session::ai::assistant) fn link_new_task(&mut self, deal: &str, account: &str, uid: &str) -> String {
        let link = Link::task(account, uid);
        match self.hub.write(HubWrite::Link { deal: deal.to_string(), link }) {
            Ok(()) => format!(" It's linked to the deal {}.", deal_name(deal)),
            Err(why) => format!(" It couldn't be linked to the deal: {why}."),
        }
    }
}
