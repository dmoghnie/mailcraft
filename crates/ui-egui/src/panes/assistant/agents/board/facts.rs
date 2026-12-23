//! What a box on the board says of its agent beyond its name and state, from what the window
//! already holds (design 6.1): what it's for, the decisions waiting for the person, its
//! instances counted, what it's doing in words while it works (else its next run and how its
//! last went), the model it asks with where that runs and what its replies cost today, and what
//! it's granted, in short. An outside client's says its sessions, when it was last active and
//! its channels. Nothing here asks anything.

use mailcraft_engine::model::dates;
use mailcraft_engine::model::job::BrowserTarget;
use mailcraft_engine::{AgentBox, AgentRun, AiProfile, RunSaid, Session};

use super::super::{Key, Row, State, What};
use crate::UiState;
use crate::panes::assistant::turns;

/// A box's facts.
pub(in crate::panes::assistant::agents) struct Facts {
    /// What it's for, in a line (empty: not said).
    pub purpose: String,
    /// The decisions waiting for the person.
    pub decisions: usize,
    /// Its instances, counted.
    pub counts: String,
    /// What it's doing now, what it asks or why it failed (empty: nothing to say).
    pub doing: String,
    /// The rest, each a quiet line: its next run, how its last went, its model and cost, what
    /// it's granted, its channels.
    pub quiet: Vec<String>,
}

pub(in crate::panes::assistant::agents) fn of(s: &Session, st: &UiState, r: &Row) -> Facts {
    match &r.what {
        What::Agent(b) => {
            let doing = if r.doing.is_empty() && r.state == State::Working { working_step(s, b).unwrap_or_default() } else { r.doing.clone() };
            let mut quiet = Vec::new();
            // While it works, what it's doing says where it is; its schedule after.
            if r.state != State::Working {
                quiet.extend(next_said(s, b));
                quiet.extend(b.last.as_ref().and_then(|run| last_said(s, run)));
            }
            quiet.extend(model_said(s, b));
            quiet.push(grants_said(s, b).join(" · "));
            Facts { purpose: purpose_said(b), decisions: decisions(st, r), counts: r.counts(), doing, quiet }
        }
        What::Client(sessions) => {
            let mut quiet = vec![tf!("Last active {when}", when = crate::i18n::date(&dates::when_text(r.when, &s.clock)))];
            let mut channels: Vec<String> =
                sessions.iter().filter_map(|x| st.assistant.agents.board.channels.get(&x.id)).flatten().cloned().collect();
            channels.sort();
            channels.dedup();
            if !channels.is_empty() {
                quiet.push(tf!("Channels: {names}", names = channels.join(", ")));
            }
            Facts { purpose: tl!("Connected agent").to_string(), decisions: decisions(st, r), counts: r.counts(), doing: r.doing.clone(), quiet }
        }
    }
}

/// What agent `b` is for: the Assistant's, the chats the person begins themselves.
pub(in crate::panes::assistant::agents) fn purpose_said(b: &AgentBox) -> String {
    if b.agent.built_in() && b.purpose.is_empty() { tl!("Your own chats").to_string() } else { b.purpose.clone() }
}

/// The step the conversation of `b` at work took last, in the chat's own words.
fn working_step(s: &Session, b: &AgentBox) -> Option<String> {
    let chat = b.counted().find(|i| i.standing == mailcraft_engine::InstanceStanding::Running)?;
    last_step(s, &chat.chat)
}

/// The last step of chat `chat`'s trail: its last tool's line, read or as its record says it,
/// in words either way, never a tool's own name (`turns::step_said`).
fn last_step(s: &Session, chat: &str) -> Option<String> {
    if let Some(run) = s.ai.assistant.chat(chat).and_then(|c| c.runs.last()) {
        return Some(turns::step_line(run));
    }
    s.latest_chat_trace(chat)?.tools.last().map(|t| turns::step_said(&t.tool))
}

/// The decisions waiting for the person: the changes the review inbox lists from an agent's
/// conversations (at least as many as the engine counted, where the inbox isn't read yet), or
/// the commands of a client's sessions waiting in the asking window.
fn decisions(st: &UiState, r: &Row) -> usize {
    match (&r.key, &r.what) {
        (Key::Agent(id), What::Agent(b)) => st.assistant.review.items.iter().filter(|i| &i.agent == id).count().max(b.decisions),
        (_, What::Client(sessions)) => {
            st.agents.asks.iter().filter(|a| a.params["session"].as_i64().is_some_and(|id| sessions.iter().any(|x| x.id == id))).count()
        }
        _ => 0,
    }
}

/// When it runs next, as far as its triggers say: its next time, that it runs as mail arrives,
/// or why it doesn't run. Nothing for one that has no trigger (the Assistant).
pub(in crate::panes::assistant::agents) fn next_said(s: &Session, b: &AgentBox) -> Option<String> {
    if b.triggers.is_empty() {
        return None;
    }
    if b.plugin_off {
        return Some(tl!("Its plugin is turned off").to_string());
    }
    if let Some(at) = b.next_run {
        return Some(tf!("Next run {when}", when = crate::i18n::date(&dates::when_text(at, &s.clock))));
    }
    let arriving = b.triggers.iter().find(|t| !t.off && matches!(t.when, mailcraft_engine::AutomationWhen::Arrives { .. }));
    Some(match arriving.filter(|_| b.on_arrival) {
        Some(t) => crate::backstage::when_said(s, &t.when),
        None => tl!("No trigger on").to_string(),
    })
}

/// How run `run` went, and when: nothing for one still at work.
pub(in crate::panes::assistant::agents) fn last_said(s: &Session, run: &AgentRun) -> Option<String> {
    let when = crate::i18n::date(&dates::when_text(run.at, &s.clock));
    Some(match run.said {
        RunSaid::Running => return None,
        RunSaid::Answered => tf!("Last: answered · {when}", when = when),
        RunSaid::Proposed(n) => {
            tf!("Last: changes proposed ({n}) · {when}", n = crate::i18n::number(u64::try_from(n).unwrap_or(u64::MAX)), when = when)
        }
        RunSaid::Failed => tf!("Last: failed · {when}", when = when),
        RunSaid::Gone => tf!("Last ran {when}", when = when),
        RunSaid::Skipped(_) => tf!("Last: skipped · {when}", when = when),
    })
}

/// Where a model runs, in a word or its provider's server: said once, after its profile's name.
pub(in crate::panes::assistant::agents) fn where_said(p: &AiProfile) -> String {
    if p.local() { tl!("local").to_string() } else { mailcraft_engine::ai_server(&p.endpoint.url) }
}

/// The model it asks and where that runs, and what its replies cost today where its model has
/// prices: one line. Nothing where no model is set up for it.
pub(in crate::panes::assistant::agents) fn model_said(s: &Session, b: &AgentBox) -> Option<String> {
    let profile = b.profile.as_deref().and_then(|id| s.prefs.ai.profile(id));
    let mut parts: Vec<String> = profile.map(|p| format!("{} · {}", p.name, where_said(p))).into_iter().collect();
    if let Some(cost) = b.cost_today {
        parts.push(tf!("Cost today: {cost}", cost = crate::i18n::money(cost)));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// What each account is called where the others are named beside it: its name, or its address
/// where it has none or another account is called the same.
pub(in crate::panes::assistant::agents) fn account_said(s: &Session, id: &str) -> String {
    let Some(a) = s.account(id) else { return id.to_string() };
    let name = a.config.name.trim();
    let twice = s.accounts.iter().filter(|o| o.config.name.trim().eq_ignore_ascii_case(name)).count() > 1;
    if name.is_empty() || twice { a.config.email.clone() } else { name.to_string() }
}

/// What agent `b` is granted, in short, each a part of one line: the accounts whose mail it may
/// read (those its grant and the settings both allow its model), then Chrome, the web, and how
/// many folders and secrets, where the settings have any to grant.
pub(in crate::panes::assistant::agents) fn grants_said(s: &Session, b: &AgentBox) -> Vec<String> {
    let (ai, agent) = (&s.prefs.ai, &b.agent);
    let profile = b.profile.as_deref().and_then(|id| ai.profile(id));
    let reads = |id: &str| agent.accounts.has(&id.to_string()) && profile.is_none_or(|p| ai.allows(p, Some(id)));
    let read: Vec<&str> = s.accounts.iter().map(|a| a.config.id.as_str()).filter(|id| reads(id)).collect();
    let mail = if read.is_empty() {
        tl!("Mail: none").to_string()
    } else if read.len() == s.accounts.len() && read.len() > 1 {
        tl!("Mail: all accounts").to_string()
    } else {
        tf!("Mail: {names}", names = read.iter().map(|id| account_said(s, id)).collect::<Vec<_>>().join(", "))
    };
    let mut parts = vec![mail];
    let chrome_set_up =
        ai.script_browser_on && [Some(ai.browser_endpoint()), ai.script_browser_alternate.clone()].contains(&Some(BrowserTarget::ChromeTab));
    if agent.grants.chrome.may_use && chrome_set_up {
        parts.push(tl!("Chrome").to_string());
    }
    if agent.grants.web && (ai.web_search.is_some() || ai.web_fetch) {
        parts.push(tl!("Web").to_string());
    }
    let n = |n: usize| crate::i18n::number(u64::try_from(n).unwrap_or(u64::MAX));
    let folders = ai.save_folders.iter().filter(|f| agent.grants.folders.has(&f.id)).count();
    if folders > 0 {
        parts.push(tf!("Folders: {n}", n = n(folders)));
    }
    let secrets = ai.secrets.iter().filter(|x| agent.grants.secrets.has(&x.name)).count();
    if secrets > 0 {
        parts.push(tf!("Secrets: {n}", n = n(secrets)));
    }
    parts
}
