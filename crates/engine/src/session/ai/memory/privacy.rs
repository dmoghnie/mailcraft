//! Who may read a fact, and what a fact may never hold. A fact keeps the privacy of the accounts
//! whose mail it came from (owner decision 3): a model is given it only where it may be given
//! mail of each of them, so a local-only account's facts never reach a cloud model. And memory
//! keeps no passwords, keys or card numbers, whoever asks.

use super::book::{Fact, Link, SOURCES_MOST, sorted_ids};
use crate::session::{AiPrefs, AiProfile};

/// The shortest run of key-like characters taken for a key or token.
const KEY_RUN_LEAST: usize = 24;
/// The least entropy, in bits a character, a run must have to be taken for a key.
const KEY_BITS_LEAST: f64 = 3.5;
/// The words a password follows.
const PASSWORD_WORDS: [&str; 7] = ["password", "passwd", "passcode", "passphrase", "pwd", "pin", "otp"];
/// What a key or token is often written with.
const KEY_STARTS: [&str; 6] = ["sk-", "sk_live_", "ghp_", "github_pat_", "xoxb-", "akia"];

/// Whether `profile` may be given `fact`: allowed mail of every account it came from (with none,
/// what any question with no mail may be given), and it isn't a suggestion the person hasn't
/// kept. Reach per account, the local-only switch and a plugin's accounts all apply. An outside
/// agent, which `allows_all` lets read every account's mail, is given none: outside agents don't
/// read MailCraft's own memory (the owner's choice, for now).
pub fn visible(fact: &Fact, profile: &AiProfile, prefs: &AiPrefs) -> bool {
    !profile.agent && fact.for_model() && prefs.allows_all(profile, &fact.sources)
}

/// The accounts a fact written now comes from: those whose mail the chat holds, and those of
/// the items it links, sorted, once each. None when one isn't an account id, or when they're
/// more than [`SOURCES_MOST`]: a fact never drops one, which would widen who may read it.
pub fn sources_for(held: &[String], links: &[Link]) -> Option<Vec<String>> {
    let all: Vec<String> = held.iter().cloned().chain(links.iter().filter_map(Link::account)).collect();
    sorted_ids(&all).filter(|s| s.len() <= SOURCES_MOST)
}

/// Whether `text` looks like it holds a secret: a password written after its word, a key or
/// token (a long run of key-like characters, varied enough), or a card number (13 to 19 digits
/// that pass the Luhn check).
pub fn looks_secret(text: &str) -> bool {
    has_password(text) || has_key(text) || has_card(text)
}

/// A password word followed by `:` or `=` and something, by `is:` and something, or by `is`
/// and something with a digit or a sign in it (`my password is hunter2`, not `the password is
/// expiring`).
fn has_password(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    words.iter().enumerate().any(|(i, w)| {
        let start = w.trim_start_matches(|c: char| !c.is_alphanumeric());
        let Some(word) = PASSWORD_WORDS.iter().find(|p| start.starts_with(*p)) else { return false };
        let rest = start.get(word.len()..).unwrap_or_default();
        if rest.starts_with(char::is_alphanumeric) {
            return false;
        }
        let next = words.get(i + 1).copied().unwrap_or_default();
        if let Some(after) = rest.trim_start_matches(['(', ')', '\'', '"']).strip_prefix([':', '=']) {
            return !after.is_empty() || !next.is_empty();
        }
        if !rest.is_empty() {
            return false;
        }
        let said = |after: &str| !after.is_empty() || words.get(i + 2).is_some();
        match next.strip_prefix([':', '=']) {
            Some(after) => said(after),
            None => match next.strip_prefix("is") {
                Some("") => words.get(i + 2).is_some_and(|a| a.chars().any(|c| !c.is_alphabetic())),
                // `password is: …`
                Some(rest) => rest.strip_prefix([':', '=']).is_some_and(said),
                None => false,
            },
        }
    })
}

/// A run of letters, digits, `-`, `_`, `+`, `/` and `=` that reads as a key: one of the usual
/// starts, or long, with letters and digits both, and varied enough.
fn has_key(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || "-_+/=".contains(c))).any(|run| {
        let lower = run.to_ascii_lowercase();
        if run.len() >= 16 && KEY_STARTS.iter().any(|s| lower.starts_with(s)) {
            return true;
        }
        run.len() >= KEY_RUN_LEAST
            && run.bytes().any(|b| b.is_ascii_digit())
            && run.bytes().any(|b| b.is_ascii_alphabetic())
            && entropy(run) >= KEY_BITS_LEAST
    })
}

/// Shannon entropy of `run`'s bytes, in bits a byte.
fn entropy(run: &str) -> f64 {
    let mut counts = [0u32; 256];
    for b in run.bytes() {
        if let Some(c) = counts.get_mut(usize::from(b)) {
            *c = c.saturating_add(1);
        }
    }
    let len = run.len() as f64;
    counts.iter().filter(|&&c| c > 0).map(|&c| f64::from(c) / len).map(|p| -p * p.log2()).sum()
}

/// 13 to 19 digits, each group apart by one space or `-`, starting as cards do (2 to 6), that
/// pass the Luhn check.
fn has_card(text: &str) -> bool {
    let mut digits: Vec<u8> = Vec::with_capacity(20);
    let mut long = false;
    let mut gap = false;
    // A last byte that ends the run.
    for b in text.bytes().chain(*b".") {
        if b.is_ascii_digit() {
            if digits.len() < 20 {
                digits.push(b - b'0')
            } else {
                long = true
            }
            gap = false;
        } else if (b == b' ' || b == b'-') && !gap && !digits.is_empty() {
            gap = true;
        } else {
            if !long && (13..=19).contains(&digits.len()) && digits.first().is_some_and(|d| (2..=6).contains(d)) && luhn(&digits) {
                return true;
            }
            digits.clear();
            long = false;
            gap = false;
        }
    }
    false
}

/// Whether `digits` pass the Luhn check.
fn luhn(digits: &[u8]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| {
            let d = u32::from(d);
            if i % 2 == 1 { if d * 2 > 9 { d * 2 - 9 } else { d * 2 } } else { d }
        })
        .sum();
    sum.is_multiple_of(10)
}
