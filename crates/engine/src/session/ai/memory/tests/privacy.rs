//! Who may read a fact: the accounts it came from decide, as they decide for their mail.

use std::collections::BTreeSet;

use mailcraft_model::{AiApi, AiEndpoint};

use super::super::{Fact, Link, Review, sources_for, visible};
use crate::session::{AiPrefs, AiProfile, AiReach};

fn profile(url: &str) -> AiProfile {
    AiProfile { id: url.into(), endpoint: AiEndpoint { api: AiApi::OpenAi, url: url.into(), model: "m".into() }, ..AiProfile::default() }
}

fn local() -> AiProfile {
    profile("http://localhost:11434/v1")
}

fn cloud() -> AiProfile {
    profile("https://api.example.com/v1")
}

/// `home` lets its mail go to local models alone, `work` to any.
fn prefs() -> AiPrefs {
    AiPrefs { accounts: [("home".to_string(), AiReach::Local), ("work".to_string(), AiReach::Any)].into(), ..AiPrefs::default() }
}

fn from(sources: &[&str]) -> Fact {
    Fact { id: "k0000000001".into(), text: "x".into(), sources: sources.iter().map(|s| s.to_string()).collect(), ..Fact::default() }
}

#[test]
fn a_local_only_accounts_fact_never_reaches_a_cloud_model() {
    let prefs = prefs();
    assert!(visible(&from(&["home"]), &local(), &prefs));
    assert!(!visible(&from(&["home"]), &cloud(), &prefs));
    assert!(!visible(&from(&["home", "work"]), &cloud(), &prefs), "every source must allow it");
    assert!(visible(&from(&["work"]), &cloud(), &prefs));
}

#[test]
fn an_account_whose_mail_goes_to_no_model_lends_none_of_its_facts() {
    let prefs = prefs();
    assert!(!visible(&from(&["other"]), &local(), &prefs));
    assert!(!visible(&from(&["other"]), &cloud(), &prefs));
}

#[test]
fn the_persons_own_words_follow_the_local_only_switch() {
    let mut prefs = prefs();
    assert!(visible(&from(&[]), &cloud(), &prefs));
    prefs.local_only = true;
    assert!(!visible(&from(&[]), &cloud(), &prefs));
    assert!(!visible(&from(&["work"]), &cloud(), &prefs));
    assert!(visible(&from(&["work"]), &local(), &prefs));
}

#[test]
fn a_plugins_model_reads_only_its_accounts_facts() {
    let prefs = prefs();
    let plugin = AiProfile { plugin_accounts: Some(BTreeSet::from(["work".to_string()])), ..cloud() };
    assert!(visible(&from(&["work"]), &plugin, &prefs));
    assert!(!visible(&from(&[]), &plugin, &prefs));
    assert!(!visible(&from(&["home"]), &plugin, &prefs));
}

#[test]
fn a_suggestion_reaches_no_model_till_kept() {
    let suggested = Fact { review: Review::Suggested, ..from(&[]) };
    assert!(!visible(&suggested, &local(), &prefs()));
    let to_review = Fact { review: Review::ToReview, ..from(&[]) };
    assert!(visible(&to_review, &local(), &prefs()), "recalled, labelled unconfirmed");
    assert!(!to_review.in_summary());
}

#[test]
fn sources_are_the_chats_accounts_and_the_links() {
    let links =
        [Link::Message { id: "home:1:9:Sent Items".into() }, Link::Task { account: "work".into(), uid: "t1".into() }, Link::Deal { uid: "d".into() }];
    assert_eq!(sources_for(&["work".into(), "work".into()], &links), Some(vec!["home".into(), "work".into()]));
    let nine: Vec<String> = (0..9).map(|n| format!("a{n}")).collect();
    assert_eq!(sources_for(&nine, &[]), None, "none dropped to fit");
    assert_eq!(sources_for(&["bad\u{0}id".into()], &[]), None);
}

#[test]
fn an_outside_agent_is_given_no_fact() {
    let prefs = prefs();
    let agent = AiProfile { agent: true, ..cloud() };
    assert!(prefs.allows_all(&agent, &["home".to_string()]), "it reads every account's mail");
    for sources in [&[][..], &["home"], &["work"]] {
        assert!(!visible(&from(sources), &agent, &prefs), "{sources:?}");
    }
}
