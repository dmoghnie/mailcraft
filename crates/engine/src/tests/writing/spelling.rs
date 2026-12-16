//! Engine tests: spelling as you type (issue #174): on unless turned off, and the words added to
//! the dictionary, kept with the preferences; checking before sending, off unless turned on; and
//! the Spelling window's Change and Change all (`compose.spelling`).

use super::*;

#[test]
fn the_spelling_settings_and_dictionary_are_kept() {
    let mut s = sample_session("spelling");
    assert!(s.prefs.spelling, "on unless turned off");
    assert_eq!(s.run("options.spelling", &json!({"on": false})).unwrap()["on"], false);
    assert!(!s.prefs.spelling);
    s.run("options.spelling", &json!({})).unwrap();
    assert!(s.prefs.spelling, "toggled back");

    // Added, trimmed; again, kept once; taken out.
    assert_eq!(s.run("spelling.addWord", &json!({"word": " MailCraft "})).unwrap()["added"], true);
    assert_eq!(s.run("spelling.addWord", &json!({"word": "MailCraft"})).unwrap()["added"], false);
    assert_eq!(s.prefs.dictionary.iter().collect::<Vec<_>>(), ["MailCraft"]);
    assert_eq!(s.run("spelling.addWord", &json!({"word": "MailCraft", "remove": true})).unwrap()["removed"], true);
    assert!(s.prefs.dictionary.is_empty());
    // Not words: refused.
    for bad in [json!({"word": ""}), json!({"word": "two words"}), json!({"word": "x".repeat(101)}), json!({"word": "a\u{7}b"}), json!({})] {
        assert!(s.run("spelling.addWord", &bad).is_err(), "{bad}");
    }

    // Kept with the preferences, and read back from disk only as words.
    s.run("spelling.addWord", &json!({"word": "Riley's"})).unwrap();
    let saved = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(saved["dictionary"], json!(["Riley's"]));
    let mut read = saved.clone();
    read["dictionary"] = json!(["ok", "", "two words", "x".repeat(500), "ok"]);
    let p: crate::Prefs = serde_json::from_value(read).unwrap();
    assert_eq!(p.dictionary.iter().collect::<Vec<_>>(), ["ok"]);
    let mut off = saved;
    off["spelling"] = json!(false);
    assert!(!serde_json::from_value::<crate::Prefs>(off).unwrap().spelling);
}

#[test]
fn checking_spelling_before_sending_is_off_unless_turned_on() {
    let mut s = sample_session("spelling-send");
    assert!(!s.prefs.spelling_before_send, "off at first, as Outlook's");
    assert_eq!(s.run("options.spellingBeforeSend", &json!({"on": true})).unwrap()["on"], true);
    let saved = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(saved["spellingBeforeSend"], true);
    assert!(serde_json::from_value::<crate::Prefs>(saved).unwrap().spelling_before_send, "kept");
    s.run("options.spellingBeforeSend", &json!({})).unwrap();
    assert!(!s.prefs.spelling_before_send, "toggled back");
}

/// The Spelling window's Change and Change all: the word put in at each place it found, in the
/// subject and the text, the text's look kept; a place the word isn't at changes nothing.
#[test]
fn a_misspelled_word_is_changed_where_it_was_found() {
    let mut s = sample_session("spelling-change");
    assert!(s.run("compose.spelling", &json!({"word": "teh", "to": "the", "body": [0]})).is_err(), "nothing being written");
    s.run("mail.new", &json!({})).unwrap();
    {
        let c = s.compose.as_mut().unwrap();
        c.subject = "Abuot teh plan".into();
        c.body = "See teh plan, and teh notes.\nteh end".into();
        c.styles = mailcraft_mime::rich::Styles::plain(&c.body);
        // "teh notes" in bold: the word put there is bold too.
        c.styles.restyle(&c.body, 18..27, |st| mailcraft_mime::rich::Style { bold: true, ..st.clone() });
    }
    // Change: one place, in the subject.
    assert_eq!(s.run("compose.spelling", &json!({"word": "Abuot", "to": "About", "subject": [0]})).unwrap()["changed"], 1);
    assert_eq!(s.compose.as_ref().unwrap().subject, "About teh plan");
    // Change all: every place given, in both, any order, given twice.
    let r = s.run("compose.spelling", &json!({"word": "teh", "to": "the", "subject": [6], "body": [18, 4, 29, 4]})).unwrap();
    assert_eq!(r["changed"], 4);
    let c = s.compose.as_ref().unwrap();
    assert_eq!(c.subject, "About the plan");
    assert_eq!(c.body, "See the plan, and the notes.\nthe end");
    assert_eq!(c.styles.chars.len(), c.body.chars().count());
    assert!(c.styles.style(18).bold && c.styles.style(20).bold && c.styles.style(22).bold, "the bold word's look kept");
    assert!(!c.styles.style(4).bold && !c.styles.style(17).bold, "the rest as it was");

    // Longer or shorter in its place: what's after it moves with it.
    s.run("compose.spelling", &json!({"word": "plan", "to": "planning", "body": [8]})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().body, "See the planning, and the notes.\nthe end");

    // A place the word isn't at (the text changed since): nothing changes, and it says so.
    let before = s.compose.clone();
    for bad in [
        json!({"word": "teh", "to": "the", "body": [0]}),
        json!({"word": "teh", "to": "the", "subject": [6], "body": [500]}),
        json!({"word": "See", "to": "Saw", "body": [0, 2]}),
        json!({"word": "two words", "to": "x", "body": [0]}),
        json!({"word": "See", "to": "", "body": [0]}),
        json!({"word": "See", "to": "a\nb", "body": [0]}),
        json!({"word": "See", "to": "x".repeat(101), "body": [0]}),
        json!({"word": "See", "to": "Saw"}),
        json!({"word": "See", "to": "Saw", "body": "0"}),
        json!({"word": "See", "to": "Saw", "body": [-1]}),
        json!({"word": "See", "to": "Saw", "body": vec![0; crate::session::CHANGE_PLACES_MAX + 1]}),
    ] {
        assert!(s.run("compose.spelling", &bad).is_err(), "{bad}");
        assert_eq!(s.compose, before, "nothing changed by {bad}");
    }
}

/// A word longer than a hundred characters is changed too: the spelling checker marks one (a run
/// of letters pasted with no spaces), and the Spelling window offered it with Change, which was
/// refused with the engine's own message over the message, the word left as it was.
#[test]
fn a_long_misspelled_word_is_changed() {
    let mut s = sample_session("spelling-change-long");
    s.run("mail.new", &json!({})).unwrap();
    let long = "qwzx".repeat(40);
    {
        let c = s.compose.as_mut().unwrap();
        c.body = format!("See {long} here");
        c.styles = mailcraft_mime::rich::Styles::plain(&c.body);
    }
    assert_eq!(s.run("compose.spelling", &json!({"word": long, "to": "it", "body": [4]})).unwrap()["changed"], 1);
    assert_eq!(s.compose.as_ref().unwrap().body, "See it here");
    // Still a word as long as a line, at most.
    let too_long = "q".repeat(20_001);
    assert!(s.run("compose.spelling", &json!({"word": too_long, "to": "it", "body": [4]})).is_err());
}

/// Ignore all (gap 6): the word kept with the preferences, so it's ignored after MailCraft
/// restarts too; cleared all at once, Undo putting them back; read from disk only as words.
#[test]
fn words_ignored_are_kept_until_cleared() {
    let mut s = sample_session("spelling-ignored");
    assert_eq!(s.run("spelling.ignoreAll", &json!({"word": " Qwzorbix "})).unwrap()["ignored"], true);
    assert_eq!(s.run("spelling.ignoreAll", &json!({"word": "Qwzorbix"})).unwrap()["ignored"], false);
    s.run("spelling.ignoreAll", &json!({"word": "Zxqvintor"})).unwrap();
    assert!(s.prefs.dictionary.is_empty(), "not the dictionary's");
    for bad in [json!({"word": ""}), json!({"word": "two words"}), json!({"word": "x".repeat(101)}), json!({}), json!({"clear": "yes"})] {
        assert!(s.run("spelling.ignoreAll", &bad).is_err(), "{bad}");
    }

    // Kept with the preferences, and read back from disk only as words.
    let saved = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(saved["spellingIgnored"], json!(["Qwzorbix", "Zxqvintor"]));
    let mut read = saved.clone();
    read["spellingIgnored"] = json!(["ok", "", "two words", "x".repeat(500)]);
    assert_eq!(serde_json::from_value::<crate::Prefs>(read).unwrap().spelling_ignored.iter().collect::<Vec<_>>(), ["ok"]);
    let restarted: crate::Prefs = serde_json::from_value(saved).unwrap();
    assert_eq!(restarted.spelling_ignored, s.prefs.spelling_ignored);

    // Cleared: none left, and Undo puts them back.
    assert_eq!(s.run("spelling.ignoreAll", &json!({"clear": true})).unwrap()["cleared"], 2);
    assert!(s.prefs.spelling_ignored.is_empty());
    assert!(serde_json::to_value(&s.prefs).unwrap().get("spellingIgnored").is_none());
    assert_eq!(s.run("spelling.ignoreAll", &json!({"clear": true})).unwrap()["cleared"], 0, "none to clear");
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(s.prefs.spelling_ignored.iter().collect::<Vec<_>>(), ["Qwzorbix", "Zxqvintor"]);
}
