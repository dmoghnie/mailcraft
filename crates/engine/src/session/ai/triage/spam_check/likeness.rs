//! Likeness to Junk: with search by meaning on for an account, a check asks first about its
//! messages likest what's already in its Junk. Search by meaning's pass leaves Junk out, so the
//! newest of it ([`JUNK_SAMPLE`] messages) is embedded once a check, by that pass's model and
//! worded as the pass words a message (less its files' names); the mean of their vectors stands
//! for the Junk, and the account's vectors are searched for the [`LIKEST_MOST`] likest it. The
//! check waits for them; where there's no Junk, no vectors or no model the mail may go to, or the
//! model couldn't make them, it goes newest first. Not kept: asked again after a restart.

use std::collections::HashMap;

use mailcraft_model::search::meaning::{prefixes, quantized};
use mailcraft_model::{AiAnswer, AiWork, FolderRole, Job};
use mailcraft_store::search::meaning_identity;

use super::super::super::meaning::MEANING_LEAST;
use super::super::super::{AiLogEntry, AiTask, ai_server};
use super::{SpamCheckState, who};
use crate::Session;

/// Junk's newest messages embedded to stand for it.
const JUNK_SAMPLE: usize = 24;
/// An account's messages put first, at most.
const LIKEST_MOST: usize = 500;
/// What of a Junk message is embedded, in characters: its text, and its subject and sender, as
/// search by meaning's pass embeds a message.
const TEXT_CHARS: usize = 2_000;
const HEAD_CHARS: usize = 500;
const PURPOSE: &str = "spam check: likeness to Junk";

/// An account's likeness to its Junk, as far as it's known.
enum Likest {
    /// Its Junk's vectors asked for: question `id`, its line in the record, its model's profile
    /// and what was sent, in bytes.
    Asked { id: u64, line: u64, profile: String, sent: usize },
    /// Known, or not to be had.
    Settled,
}

/// What the check begun last knows of likeness to Junk.
#[derive(Default)]
pub(crate) struct Likeness {
    accounts: HashMap<String, Likest>,
    /// The messages put first (as [`who`] names them), with how like their Junk each is.
    pub(super) likest: HashMap<String, i32>,
}

impl Session {
    /// Whether the check may ask about its messages: likeness to Junk asked for each account of
    /// its folders, the first time, and none of it on its way.
    pub(super) fn spam_likeness_ready(&mut self) -> bool {
        let mut accounts: Vec<String> = self.ai.spam.kept.folders.iter().map(|f| f.account.clone()).collect();
        accounts.sort();
        accounts.dedup();
        for account in accounts {
            if !self.ai.spam.likeness.accounts.contains_key(&account) {
                let l = self.spam_likeness_ask(&account);
                self.ai.spam.likeness.accounts.insert(account, l);
            }
        }
        !self.ai.spam.likeness.accounts.values().any(|l| matches!(l, Likest::Asked { .. }))
    }

    /// `account`'s Junk's newest messages asked to be embedded by search by meaning's model:
    /// settled at once where it has no Junk or no vectors, or its mail may go to no such model.
    fn spam_likeness_ask(&mut self, account: &str) -> Likest {
        let Ok(p) = self.ai_route(AiTask::Meaning, Some(account)).cloned() else { return Likest::Settled };
        if self.meanings_held(account).is_none_or(|m| m.is_empty()) {
            return Likest::Settled;
        }
        let junk = self.account(account).and_then(|a| a.folders.iter().find(|f| f.role == FolderRole::Junk)).map(|f| f.path.clone());
        let Some(junk) = junk else { return Likest::Settled };
        let mut messages = self.folder_state(account, &junk).messages.clone();
        messages.sort_by_key(|m| std::cmp::Reverse(m.date));
        let before = prefixes(&p.endpoint.model).1;
        let mut texts = Vec::new();
        for m in messages.iter().take(JUNK_SAMPLE) {
            let head: String = format!("Subject: {}\nFrom: {}", m.subject, m.from).chars().take(HEAD_CHARS).collect();
            let text: String = self.message_text(&m.key).unwrap_or_else(|| m.preview.clone()).chars().take(TEXT_CHARS).collect();
            texts.push(format!("{before}{head}\n\n{text}"));
        }
        if texts.is_empty() {
            return Likest::Settled;
        }
        let sent: usize = texts.iter().map(String::len).sum();
        let line = self.ai_record(AiLogEntry {
            at: self.clock.now,
            purpose: PURPOSE.into(),
            profile: p.name.clone(),
            server: ai_server(&p.endpoint.url),
            model: p.endpoint.model.clone(),
            account: Some(account.to_string()),
            sent: u64::try_from(sent).unwrap_or(u64::MAX),
            received: 0,
            outcome: "waiting".into(),
        });
        let id = self.ai.next_id();
        self.jobs.push(Job::Ai { work: AiWork::Embed { id, endpoint: p.endpoint.clone(), key: p.has_key.then(|| p.id.clone()), texts } });
        Likest::Asked { id, line, profile: p.id, sent }
    }

    /// Question `id`'s vectors came, or why they didn't, if it was a check's: the account's
    /// messages likest its Junk put first, and the check goes on. Whether it was.
    pub(in crate::session::ai) fn spam_likeness_came(&mut self, id: u64, vectors: &[Vec<i8>], error: Option<&str>) -> bool {
        let likeness = &mut self.ai.spam.likeness;
        let Some(account) = likeness.accounts.iter().find(|(_, l)| matches!(l, Likest::Asked { id: i, .. } if *i == id)).map(|(a, _)| a.clone())
        else {
            return false;
        };
        let Some(Likest::Asked { line, profile, sent, .. }) = likeness.accounts.insert(account.clone(), Likest::Settled) else { return false };
        self.ai_settle(line, if error.is_none() { "answered" } else { "failed" }, 0);
        if error.is_some() {
            log::info!("the spam check goes newest first: Junk's vectors couldn't be made");
        } else {
            self.ai_count(&profile, sent, &AiAnswer::default());
            if let Some(junk) = mean(vectors) {
                self.spam_likest(&account, &junk);
                self.ai.spam.todo = None;
            }
        }
        if self.ai.spam.kept.state == SpamCheckState::Running {
            self.spam_check_next();
        }
        true
    }

    /// `account`'s messages in the check's folders whose vectors are likest `junk`, put first.
    fn spam_likest(&mut self, account: &str, junk: &[i8]) {
        let Some(meanings) = self.meanings_held(account) else { return };
        let near: HashMap<u64, i32> = meanings.nearest(junk, LIKEST_MOST, MEANING_LEAST).into_iter().collect();
        if near.is_empty() {
            return;
        }
        let folders: Vec<String> = self.ai.spam.kept.folders.iter().filter(|f| f.account == account).map(|f| f.folder.clone()).collect();
        for folder in folders {
            let messages = self.folder_state(account, &folder).messages.clone();
            for m in messages {
                if let Some(l) = near.get(&meaning_identity(&m.key, &m.message_id, m.size)) {
                    self.ai.spam.likeness.likest.insert(who(&m), *l);
                }
            }
        }
    }
}

/// What `vectors` share: their mean, as long as one of them. None when there are none, or they
/// aren't all of one length.
fn mean(vectors: &[Vec<i8>]) -> Option<Vec<i8>> {
    let dims = vectors.first()?.len();
    if vectors.iter().any(|v| v.len() != dims) {
        return None;
    }
    let mut sum = vec![0.0_f32; dims];
    for v in vectors {
        for (s, x) in sum.iter_mut().zip(v) {
            *s += f32::from(*x);
        }
    }
    quantized(&sum)
}
