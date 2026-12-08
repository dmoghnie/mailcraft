//! A script outside agents wrote and reviewed, kept once the person approves it in the window:
//! in the plugin library, with its author and reviewers recorded beside it.

use super::*;

fn proposed(name: &str, base: Option<&str>) -> Value {
    json!({
        "id": 7, "name": name, "about": "Mail waiting on me", "params": [{"name":"days","about":"How old"}],
        "source": "let days = params.days; days", "baseScript": base, "baseDraft": null, "state": "proposed", "fromMail": false,
        "author": {"session": 3, "agent": "Writer", "run": "Draft a script"},
        "reviews": [{"id": 1, "reviewer": {"session": 4, "agent": "Reviewer", "run": "Check it"}, "verdict": "keep", "notes": "Fine"}],
    })
}

#[test]
fn an_approved_agent_draft_is_kept_with_its_author_and_reviewers() {
    let mut s = ready("agent-drafts");
    assert_eq!(s.keep_agent_draft(&proposed("waiting_long", None)).unwrap(), "waiting_long");
    let mut reopened = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    let kept = named(&mut reopened, "waiting_long").expect("kept");
    assert_eq!(kept["creator"], "agent");
    assert_eq!(kept["code"], "let days = params.days; days");
    assert_eq!(kept["authorship"]["draft"], 7);
    assert_eq!(kept["authorship"]["author"]["agent"], "Writer");
    assert_eq!(kept["authorship"]["reviews"][0]["reviewer"]["agent"], "Reviewer");
    assert_eq!(kept["authorship"]["reviews"][0]["verdict"], "keep");

    // The person's own edit keeps who the agents were.
    reopened.run("script.save", &json!({"name":"waiting_long","was":"waiting_long","about":"Edited","code":"1"})).unwrap();
    assert_eq!(named(&mut reopened, "waiting_long").unwrap()["authorship"]["author"]["agent"], "Writer");
}

#[test]
fn an_agent_draft_is_kept_only_as_proposed_and_checked_as_any_script() {
    let mut s = ready("agent-drafts-checked");
    let before = listed(&mut s).len();
    let mut draft = proposed("waiting_long", None);
    draft["state"] = json!("reviewed");
    assert!(s.keep_agent_draft(&draft).is_err());
    assert!(s.keep_agent_draft(&json!({"name": "waiting_long"})).is_err());
    let mut broken = proposed("broken", None);
    broken["source"] = json!("let x = ;");
    assert!(s.keep_agent_draft(&broken).is_err());
    // A draft that changes a kept script replaces it; one naming a script not kept fails.
    assert!(s.keep_agent_draft(&proposed("tidy_more", Some("not_kept"))).is_err());
    assert_eq!(listed(&mut s).len(), before);
    let mut tidy = proposed("tidy", Some("tidy"));
    tidy["baseRevision"] = json!(s.kept_script_revision("tidy").unwrap());
    s.keep_agent_draft(&tidy).unwrap();
    let tidy = named(&mut s, "tidy").unwrap();
    assert_eq!((tidy["creator"].clone(), tidy["authorship"]["draft"].clone()), (json!("mailCraft"), json!(7)));
    assert_eq!(listed(&mut s).len(), before);
}

#[test]
fn an_agent_draft_never_replaces_a_kept_script_it_doesnt_name_or_that_changed_since() {
    let mut s = ready("agent-drafts-replace");
    save(&mut s, "waiting_on_me", "1").unwrap();
    let mine = named(&mut s, "waiting_on_me").unwrap();
    // A new draft by the name of a kept script: refused, the person's script as it was.
    let e = s.keep_agent_draft(&proposed("waiting_on_me", None)).unwrap_err();
    assert!(e.to_string().contains("kept already"), "{e}");
    assert_eq!(named(&mut s, "waiting_on_me").unwrap(), mine);

    // Written against the script as it was, then the person edits it: the draft isn't kept.
    let mut changes = proposed("waiting_on_me", Some("waiting_on_me"));
    changes["baseRevision"] = json!(s.kept_script_revision("waiting_on_me").unwrap());
    s.run("script.save", &json!({"name":"waiting_on_me","was":"waiting_on_me","about":"Edited","code":"2"})).unwrap();
    let edited = named(&mut s, "waiting_on_me").unwrap();
    let e = s.keep_agent_draft(&changes).unwrap_err();
    assert!(e.to_string().contains("changed after"), "{e}");
    assert_eq!(named(&mut s, "waiting_on_me").unwrap(), edited);
    // Without the revision it was written against, it isn't either.
    changes["baseRevision"] = json!(null);
    assert!(s.keep_agent_draft(&changes).is_err());
    // Against the script as it is now, it replaces it.
    changes["baseRevision"] = json!(s.kept_script_revision("waiting_on_me").unwrap());
    s.keep_agent_draft(&changes).unwrap();
    assert_eq!(named(&mut s, "waiting_on_me").unwrap()["code"], "let days = params.days; days");
}
