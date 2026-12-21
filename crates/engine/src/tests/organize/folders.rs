//! How an account presents and orders its folders, and the folder pane keeps them: collapsed, and
//! in Favorites.

use super::*;

mod folder_order;
mod root_folder;

/// Collapsing in the folder pane is kept with the settings (as Outlook keeps it).
#[test]
fn collapsing_in_the_folder_pane_is_kept() {
    let mut s = sample_session("collapse");
    s.run("view.collapse", &json!({"key": "favorites"})).unwrap();
    s.run("view.collapse", &json!({"key": "account:sample", "collapsed": true})).unwrap();
    s.run("view.collapse", &json!({"key": "folder:sample/Projects"})).unwrap();
    s.run("view.collapse", &json!({"key": "folder:sample/Projects"})).unwrap();
    let kept: Vec<&str> = s.prefs.collapsed.iter().map(String::as_str).collect();
    assert_eq!(kept, ["account:sample", "favorites"]);
    // Saved with the rest of the settings and read back.
    let back: crate::Prefs = serde_json::from_value(serde_json::to_value(&s.prefs).unwrap()).unwrap();
    assert_eq!(back.collapsed, s.prefs.collapsed);
    assert!(s.run("view.collapse", &json!({"key": ""})).is_err());
}

/// Issue #408: what's taken off Favorites comes back with Undo, a folder in its place; put back
/// by hand, there's nothing left to undo.
#[test]
fn undo_puts_back_what_left_favorites() {
    let mut s = sample_session("favorites-undo");
    let before = s.favorites();
    let second = json!({"account": before[1].account, "folder": before[1].folder, "on": false});
    assert_eq!(s.run("folder.favorite", &second).unwrap()["removed"], json!(true));
    assert_eq!(s.run("folder.favorite", &second).unwrap()["removed"], json!(false), "off already");
    assert_eq!(s.undo.len(), 1);
    s.run("view.allSent", &json!({"on": false})).unwrap();
    s.run("view.allInboxes", &json!({})).unwrap();
    assert!(!s.prefs.all_sent && !s.prefs.all_inboxes);
    s.run("edit.undo", &json!({})).unwrap();
    assert!(!s.prefs.all_sent && s.prefs.all_inboxes, "the last first");
    s.run("view.allSent", &json!({"on": true})).unwrap();
    assert_eq!(s.undo.len(), 1, "All Sent is back already");
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(s.favorites(), before, "in its place");
    assert!(s.undo.is_empty());
    // A folder gone since isn't put back.
    s.run("folder.create", &json!({"name": "Clients"})).unwrap();
    s.run("folder.favorite", &json!({"folder": "Clients", "on": true})).unwrap();
    s.run("folder.favorite", &json!({"folder": "Clients", "on": false})).unwrap();
    s.run("folder.rename", &json!({"folder": "Clients", "name": "Customers"})).unwrap();
    assert!(s.run("edit.undo", &json!({})).is_err());
    assert_eq!(s.favorites(), before);
}

/// Issue #408: Favorites shown (View › Favorites) is open, with what's in it. Collapsed when it
/// was hidden, only its heading came back, and the button seemed to do nothing.
#[test]
fn favorites_shown_again_is_open() {
    let mut s = sample_session("favorites-open");
    s.run("view.collapse", &json!({"key": "favorites"})).unwrap();
    s.run("view.collapse", &json!({"key": "account:sample"})).unwrap();
    s.run("view.favorites", &json!({})).unwrap();
    assert!(!s.prefs.show_favorites && s.prefs.collapsed.contains("favorites"), "hidden");
    s.run("view.favorites", &json!({})).unwrap();
    assert!(s.prefs.show_favorites && !s.prefs.collapsed.contains("favorites"), "shown, open");
    assert!(s.prefs.collapsed.contains("account:sample"), "the rest as it was");
}
