//! Search by meaning: each account's mail embedded by the model the person chose for it (File ›
//! Options › AI), so the assistant's search finds what a message is about as well as its words.
//! Off until they choose one; only the mail of an account whose mail may go to that model. The
//! engine says when each account's pass runs and when it stops ([`AiWork::Meaning`]) and keeps
//! how far it got; `net` lists the mail, embeds what has no vector, keeps the vectors and
//! searches them when asked ([`AiWork::MeaningNearest`]). What it sends counts against the
//! model's budgets (estimated from its size), and a pass that sends anything has a line in the
//! record of what went where.

use std::collections::BTreeMap;

use mailcraft_model::{AiAnswer, AiDone, AiWork, Job};
use serde::Serialize;

use super::{AiLogEntry, AiProfile, AiTask};
use crate::Session;

mod hits;
mod searching;

pub(crate) use hits::{Hits, MeaningHits, Nearest, NearestQuery};
pub(crate) use searching::{FUSION_K, LEAST, MeaningSearch, NEAREST_MOST, NearestFound, QueryVector, fused};

/// How long after a pass ends the next looks for mail that came since (the word index has its
/// text by then).
const PASS_EVERY: i64 = 10 * 60;
/// How long after a pass failed it's tried again.
const RETRY_AFTER: i64 = 30 * 60;
pub(super) const PURPOSE: &str = "search by meaning";

/// How far an account's mail is embedded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeaningProgress {
    /// Messages with a vector, of `total`.
    pub embedded: u64,
    pub total: u64,
    /// A pass is on its way.
    pub running: bool,
    /// Why the last pass stopped short.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// An account's passes.
#[derive(Debug, Default)]
struct Pass {
    /// The pass on its way.
    id: Option<u64>,
    /// Its model ([`model_name`]) and profile.
    model: String,
    profile: String,
    /// Its line in the record, once it sent something.
    line: Option<u64>,
    /// It was asked to stop: how it ends is no failure.
    stopping: bool,
    /// When the last ended, and whether it failed.
    ended: Option<i64>,
    failed: bool,
    progress: MeaningProgress,
}

/// Search by meaning as it runs.
#[derive(Default)]
pub(crate) struct MeaningState {
    passes: BTreeMap<String, Pass>,
    /// When the passes were last looked at (once a second at most).
    checked: i64,
    pub(super) search: MeaningSearch,
    pub(super) hits: MeaningHits,
    /// Searches find by their words alone meanwhile ([`Session::by_words_alone`]).
    words_only: bool,
}

/// What names a profile's model in the vectors it made: its kind of server, its address and the
/// model. Any of them changed, the vectors are made again.
pub(crate) fn model_name(p: &AiProfile) -> String {
    format!("{:?} {} {}", p.endpoint.api, p.endpoint.url.trim().trim_end_matches('/'), p.endpoint.model.trim())
}

impl Session {
    /// How far `account`'s mail is embedded for search by meaning: none before a pass reported.
    pub fn meaning_progress(&self, account: &str) -> Option<&MeaningProgress> {
        self.ai.meaning.passes.get(account).map(|p| &p.progress).filter(|p| p.running || p.total > 0 || p.error.is_some())
    }

    /// Start the passes due, and stop those whose account went, or whose mail may no longer go
    /// to the model, or whose model changed or used its budget. Each frame: cheap when nothing's
    /// to do.
    pub(crate) fn meaning_due(&mut self) {
        let now = self.clock.now;
        let running = self.ai.meaning.passes.values().any(|p| p.id.is_some());
        if now == self.ai.meaning.checked || (!running && !self.prefs.ai.uses.contains_key(&AiTask::Meaning)) {
            return;
        }
        self.ai.meaning.checked = now;
        let ids: Vec<String> = self.accounts.iter().map(|a| a.config.id.clone()).collect();
        let gone: Vec<String> = self.ai.meaning.passes.keys().filter(|a| !ids.contains(a)).cloned().collect();
        for account in gone {
            self.meaning_stop(&account);
            self.ai.meaning.passes.remove(&account);
        }
        for account in ids {
            let profile = self.ai_route(AiTask::Meaning, Some(&account)).ok().cloned();
            let pass = self.ai.meaning.passes.entry(account.clone()).or_default();
            match (profile, pass.id) {
                (None, Some(_)) => self.meaning_stop(&account),
                (Some(p), Some(_)) if model_name(&p) != pass.model => self.meaning_stop(&account),
                (Some(p), None) => {
                    let wait = if pass.failed { RETRY_AFTER } else { PASS_EVERY };
                    // On low power ([`Session::set_low_power`]) the next pass waits.
                    if pass.ended.is_none_or(|e| now >= e.saturating_add(wait)) && !self.importing.held(&account) && !self.low_power {
                        self.meaning_start(&account, &p);
                    }
                }
                (None, None) | (Some(_), Some(_)) => {}
            }
        }
    }

    fn meaning_start(&mut self, account: &str, p: &AiProfile) {
        let id = self.ai.next_id();
        let pass = self.ai.meaning.passes.entry(account.to_string()).or_default();
        *pass = Pass {
            id: Some(id),
            model: model_name(p),
            profile: p.id.clone(),
            progress: MeaningProgress { running: true, error: None, ..pass.progress.clone() },
            ..Pass::default()
        };
        let work = AiWork::Meaning {
            id,
            account: account.to_string(),
            endpoint: p.endpoint.clone(),
            key: p.has_key.then(|| p.id.clone()),
            model: model_name(p),
        };
        self.jobs.push(Job::Ai { work });
    }

    /// `account`'s pass stopped: it ends as it can, and the next may start at once.
    fn meaning_stop(&mut self, account: &str) {
        if let Some(p) = self.ai.meaning.passes.get_mut(account)
            && let Some(id) = p.id
            && !p.stopping
        {
            p.stopping = true;
            self.jobs.push(Job::Ai { work: AiWork::Cancel { id } });
        }
    }

    /// How far a pass got ([`AiDone::Meaning`]): what it sent counted and recorded, and the
    /// vectors searched read again; once it ends, when, and why it failed.
    pub(super) fn meaning_came(&mut self, done: AiDone) {
        let AiDone::Meaning { id, account, embedded, total, sent, finished, error } = done else { return };
        let account = account.as_str();
        let now = self.clock.now;
        let Some(pass) = self.ai.meaning.passes.get_mut(account).filter(|p| p.id == Some(id)) else { return };
        // Vectors taken from the old files, or of mail gone let go, change what a search finds
        // though nothing was sent to the model.
        let moved = (total > 0 || finished) && (pass.progress.embedded, pass.progress.total) != (embedded, total);
        if total > 0 || finished {
            pass.progress.embedded = embedded;
            pass.progress.total = total;
        }
        let (profile, line, model) = (pass.profile.clone(), pass.line, pass.model.clone());
        // Counted once its mail is listed (a pass that failed before says none).
        if total > 0 {
            self.ai.meaning.hits.counted(account, &model, embedded);
        }
        if moved {
            self.ai.meaning.hits.changed(account);
        }
        if sent > 0 {
            match line {
                Some(line) => self.ai_log_sent(line, sent),
                None => {
                    let entry = self.meaning_entry(account, &profile, sent);
                    let line = self.ai_record(entry);
                    if let Some(p) = self.ai.meaning.passes.get_mut(account) {
                        p.line = Some(line);
                    }
                }
            }
            self.ai_count(&profile, PURPOSE, usize::try_from(sent).unwrap_or(usize::MAX), &AiAnswer::default());
            self.ai.meaning.hits.changed(account);
            // Its budget used: it stops.
            if self.prefs.ai.profile(&profile).is_some_and(|p| self.ai_over_budget(p)) {
                self.meaning_stop(account);
            }
        }
        if !finished {
            return;
        }
        let Some(pass) = self.ai.meaning.passes.get_mut(account) else { return };
        let stopped = pass.stopping;
        let failed = error.is_some() && !stopped;
        let line = pass.line.take();
        *pass = Pass {
            ended: (!stopped).then_some(now),
            failed,
            progress: MeaningProgress { running: false, error: error.filter(|_| failed), ..pass.progress.clone() },
            ..Pass::default()
        };
        if let Some(line) = line {
            self.ai_settle(line, if failed { "failed" } else { "answered" }, 0);
        }
    }

    /// A pass's line in the record: the profile it went to, by its name then.
    fn meaning_entry(&self, account: &str, profile: &str, sent: u64) -> AiLogEntry {
        let p = self.prefs.ai.profile(profile);
        AiLogEntry {
            at: self.clock.now,
            purpose: PURPOSE.into(),
            profile: p.map(|p| p.name.clone()).unwrap_or_default(),
            server: p.map(|p| super::ai_server(&p.endpoint.url)).unwrap_or_default(),
            model: p.map(|p| p.endpoint.model.clone()).unwrap_or_default(),
            account: Some(account.to_string()),
            sent,
            received: 0,
            outcome: "waiting".into(),
        }
    }
}
